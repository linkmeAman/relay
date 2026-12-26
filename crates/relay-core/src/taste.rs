//! Session-bound Memes operations and the encrypted offline answer queue.

use crate::{
    AccountApi, AccountService, CoreError, StoreHandle,
    account::{run_cancellable, session::SessionStamp},
    chat::supervisor::Forwarder,
};
use relay_network::{ApiClient, ws::Reconnector};
use relay_protocol::http::{HttpErrorCode, MatchingStatusResponse};

pub use relay_network::Uuid;
pub use relay_protocol::taste::*;
use std::{
    collections::BTreeMap,
    future::Future,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tokio::sync::{Notify, watch};
use tokio_util::sync::CancellationToken;

/// Availability and, when available, the server's membership state.
pub struct TasteAccess {
    /// What the server said. `None` when it gave no status: it refused the account or is too
    /// old. The area is then not available.
    pub status: Option<MatchingStatusResponse>,
    /// Membership state, absent while unavailable.
    pub membership: Option<MembershipResponse>,
}

/// One session's local-first Memes service.
pub struct TasteService<A: AccountApi> {
    api: ApiClient,
    account: Arc<AccountService<A>>,
    store: StoreHandle,
    stamp: SessionStamp,
    /// Cancelled when the engine stops or this service is closed.
    cancel: CancellationToken,
    wake: Arc<Notify>,
    unsent: watch::Sender<bool>,
    /// Odd while the server refuses this account. Every "available" goes on to the next even
    /// number, so a refusal that belongs to an older request is recognised.
    admission: AtomicU64,
    status_checked: AtomicBool,
    #[cfg(test)]
    retry_started: watch::Sender<bool>,
    /// How many downloads have asked for a place.
    #[cfg(test)]
    places_asked: watch::Sender<usize>,
}

/// Whether the server keeps this account out of the area for now.
fn kept_out(error: CoreError) -> bool {
    matches!(
        error,
        CoreError::Forbidden | CoreError::Api(HttpErrorCode::MatchingUnavailable)
    )
}

impl<A: AccountApi> TasteService<A> {
    /// Starts the queue for the current session and encrypted store. `track` spawns the
    /// sending loop as a task of the engine, whose `cancel` ends it (`CE-007`).
    pub async fn new(
        api: ApiClient,
        account: Arc<AccountService<A>>,
        store: StoreHandle,
        user_id: relay_domain::UserId,
        cancel: CancellationToken,
        track: impl FnOnce(Forwarder) + Send,
    ) -> Result<Arc<Self>, CoreError> {
        let stamp = account.active_stamp().await?;
        if stamp.identity.user_id != user_id {
            return Err(CoreError::NotSignedIn);
        }
        let (unsent, _) = watch::channel(false);
        let service = Arc::new(Self {
            api,
            account,
            store,
            stamp,
            cancel,
            wake: Arc::new(Notify::new()),
            unsent,
            admission: AtomicU64::new(0),
            status_checked: AtomicBool::new(false),
            #[cfg(test)]
            retry_started: watch::channel(false).0,
            #[cfg(test)]
            places_asked: watch::channel(0).0,
        });
        // The chats open even if this failed for them, so make sure that nothing of an
        // earlier session is left.
        service
            .write(move |s| s.begin_session(stamp.identity.session_id))
            .await?;
        service.update_unsent().await?;
        track(Box::pin(Self::send_loop(Arc::downgrade(&service))));
        Ok(service)
    }

    /// Sends what waits until the session, the engine or the service ends.
    async fn send_loop(weak: Weak<Self>) {
        let Some((stamp, cancel, wake, mut identity)) = weak.upgrade().map(|service| {
            (
                service.stamp,
                service.cancel.clone(),
                service.wake.clone(),
                service.account.identity_stream(),
            )
        }) else {
            return;
        };
        let mut reconnect = Reconnector::default();
        loop {
            let Some(service) = weak.upgrade() else {
                return;
            };
            let retry = match service.flush().await {
                Err(CoreError::NotSignedIn) => return,
                Err(
                    CoreError::Network
                    | CoreError::Internal
                    | CoreError::Api(HttpErrorCode::Internal | HttpErrorCode::RateLimited),
                ) => Some(tokio::time::sleep(reconnect.next_delay(|max| max))),
                _ => {
                    reconnect.reset();
                    None
                }
            };
            #[cfg(test)]
            if retry.is_some() {
                service.retry_started.send_replace(true);
            }
            drop(service);
            let next = async {
                match retry {
                    Some(delay) => delay.await,
                    None => wake.notified().await,
                }
            };
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return,
                changed = identity.changed() => {
                    if changed.is_err() || identity.borrow().active() != Some(stamp) {
                        return;
                    }
                }
                _ = next => {}
            }
        }
    }

    /// Ends the sender and cuts off what is on its way; the account or its store has gone.
    pub(crate) fn close(&self) {
        self.cancel.cancel();
    }

    #[cfg(test)]
    pub(crate) fn is_closed(&self) -> bool {
        self.cancel.is_cancelled()
    }

    /// Runs one request. It doesn't start, and its answer doesn't count, once the sign-out
    /// has begun; it ends when the engine stops.
    async fn exchange<T>(
        &self,
        request: impl Future<Output = Result<T, CoreError>>,
    ) -> Result<T, CoreError> {
        if !self.account.may_begin(self.stamp) {
            return Err(CoreError::NotSignedIn);
        }
        let result = run_cancellable(Some(&self.cancel), request)
            .await
            .ok_or(CoreError::InvalidState)?;
        if !self.account.may_begin(self.stamp) {
            return Err(CoreError::NotSignedIn);
        }
        result
    }

    async fn request<T, F: Future<Output = Result<T, CoreError>>>(
        &self,
        sign_out_on_refusal: bool,
        operation: impl Fn(String) -> F,
    ) -> Result<T, CoreError> {
        let access = self.exchange(self.account.access_token(self.stamp)).await?;
        let mut result = if access.is_empty() {
            Err(CoreError::Api(HttpErrorCode::Unauthorized))
        } else {
            self.exchange(operation(access.clone())).await
        };
        if matches!(
            result,
            Err(CoreError::Api(
                HttpErrorCode::Unauthorized | HttpErrorCode::InvalidToken
            ))
        ) {
            // A refresh that has begun is finished, never dropped (`CE-042`).
            let next = self
                .account
                .refresh_if_access_unchanged(self.stamp, Some(&access), &self.cancel)
                .await?
                .ok_or(CoreError::InvalidState)?;
            result = self.exchange(operation(next)).await;
        }
        if matches!(result, Err(CoreError::Api(HttpErrorCode::TokenReused)))
            || (sign_out_on_refusal
                && matches!(result, Err(CoreError::Api(HttpErrorCode::Unauthorized))))
        {
            self.account.clear_if(self.stamp).await;
        }
        result
    }

    async fn write<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut relay_storage::Store) -> Result<T, relay_storage::StorageError>
        + Send
        + 'static,
    ) -> Result<T, CoreError> {
        self.account
            .taste_store(self.stamp, &self.store, operation)
            .await
    }

    async fn current(&self) -> Result<Uuid, CoreError> {
        self.write(|s| s.taste_membership())
            .await?
            .ok_or(CoreError::InvalidState)?
            .parse()
            .map_err(|_| CoreError::StorageCorrupt)
    }

    async fn require(&self, membership: Uuid) -> Result<(), CoreError> {
        if self.current().await? != membership {
            return Err(CoreError::InvalidState);
        }
        Ok(())
    }

    /// Stops sending, unless the account was admitted since `admission` was read.
    fn refuse(&self, admission: u64) {
        // A failure means that it was admitted, or that somebody else has refused already.
        let _ = self.admission.compare_exchange(
            admission,
            admission | 1,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
    }

    /// Ends a refusal and sends what waits.
    fn admit(&self) {
        self.admission
            .update(Ordering::SeqCst, Ordering::SeqCst, |n| (n | 1) + 1);
        self.wake.notify_one();
    }

    /// Makes `membership` the current one. What was read at an older `epoch` loses against a
    /// join, a leave or another change since; a join names none and always wins.
    async fn select_membership(
        &self,
        membership: Option<Uuid>,
        epoch: Option<u64>,
    ) -> Result<(), CoreError> {
        let _guard = self.store.taste_gate.lock().await;
        if epoch.is_some_and(|epoch| epoch != self.store.taste_epoch.load(Ordering::SeqCst)) {
            return Err(CoreError::InvalidState);
        }
        let id = membership.map(|id| id.to_string());
        if epoch.is_none() || self.write(|s| s.taste_membership()).await? != id {
            self.store.taste_epoch.fetch_add(1, Ordering::SeqCst);
        }
        let session = self.stamp.identity.session_id;
        self.write(move |s| match id {
            Some(id) => s.set_taste_membership(session, &id),
            None => s.clear_taste(),
        })
        .await?;
        self.update_unsent().await?;
        self.wake.notify_one();
        Ok(())
    }

    /// Deletes the local data of `membership`, which has ended.
    async fn clear(&self, membership: Uuid) -> Result<(), CoreError> {
        let _guard = self.store.taste_gate.lock().await;
        self.store.taste_epoch.fetch_add(1, Ordering::SeqCst);
        let id = membership.to_string();
        self.write(move |s| {
            if s.taste_membership()?.as_deref() == Some(id.as_str()) {
                s.clear_taste()?;
            }
            Ok(())
        })
        .await?;
        self.update_unsent().await
    }

    async fn clear_if_missing(&self, membership: Uuid, error: CoreError) -> CoreError {
        if error == CoreError::Api(HttpErrorCode::NotFound)
            && let Err(failure) = self.clear(membership).await
        {
            return failure;
        }
        error
    }

    /// Reads server availability and membership. Only an answer of the server that says
    /// there is no membership deletes local data.
    pub async fn access(&self) -> Result<TasteAccess, CoreError> {
        let epoch = Some(self.store.taste_epoch.load(Ordering::SeqCst));
        let admission = self.admission.load(Ordering::SeqCst);
        let unavailable = |status| {
            self.refuse(admission);
            Ok(TasteAccess {
                status,
                membership: None,
            })
        };
        let status = self
            .request(
                true,
                |t| async move { Ok(self.api.taste_status(&t).await?) },
            )
            .await;
        let mut status = match status {
            Ok(Some(status)) => status,
            Ok(None) => return unavailable(None),
            Err(error) if kept_out(error) => return unavailable(None),
            // A failure is never "not available": the app then keeps what it can still
            // offer, such as leaving.
            Err(error) => return Err(error),
        };
        if !status.available {
            // Before the selection, which wakes the sending loop.
            self.refuse(admission);
            self.select_membership(status.membership_id, epoch).await?;
            return unavailable(Some(status));
        }
        let membership = self
            .request(
                true,
                |t| async move { Ok(self.api.taste_membership(&t).await?) },
            )
            .await;
        if membership.as_ref().is_err_and(|error| kept_out(*error)) {
            status.available = false;
            return unavailable(Some(status));
        }
        self.admit();
        let membership = membership?;
        self.select_membership(membership.membership.as_ref().map(|m| m.id), epoch)
            .await?;
        Ok(TasteAccess {
            status: Some(status),
            membership: Some(membership),
        })
    }

    /// Joins or records an adult refusal.
    pub async fn join(&self, body: JoinRequest) -> Result<JoinResponse, CoreError> {
        let result = self
            .request(true, |t| {
                let body = body.clone();
                async move { Ok(self.api.taste_join(&t, &body).await?) }
            })
            .await?;
        if result.outcome == JoinOutcome::Joined {
            let joined = result.membership.as_ref().ok_or(CoreError::Internal)?.id;
            self.select_membership(Some(joined), None).await?;
            // The server lets only an admitted account join.
            self.admit();
        }
        Ok(result)
    }

    /// Changes `id` on the server; an answer that comes after leaving it is refused.
    async fn change<F: Future<Output = Result<Membership, CoreError>>>(
        &self,
        id: Uuid,
        operation: impl Fn(String) -> F,
    ) -> Result<Membership, CoreError> {
        self.require(id).await?;
        match self.request(true, operation).await {
            Ok(membership) => {
                self.require(id).await?;
                Ok(membership)
            }
            Err(error) => Err(self.clear_if_missing(id, error).await),
        }
    }

    /// Changes the profile for the given generation.
    pub async fn profile(&self, id: Uuid, body: ProfileRequest) -> Result<Membership, CoreError> {
        let body = &body;
        self.change(id, |t| async move {
            Ok(self.api.taste_profile(&t, id, body).await?)
        })
        .await
    }
    /// Changes the paused state for the given generation.
    pub async fn paused(&self, id: Uuid, body: PausedRequest) -> Result<Membership, CoreError> {
        let body = &body;
        self.change(id, |t| async move {
            Ok(self.api.taste_paused(&t, id, body).await?)
        })
        .await
    }
    /// Changes the introductions choice for the given generation.
    pub async fn introductions(
        &self,
        id: Uuid,
        body: IntroductionsRequest,
    ) -> Result<Membership, CoreError> {
        let body = &body;
        self.change(id, |t| async move {
            Ok(self.api.taste_introductions(&t, id, body).await?)
        })
        .await
    }

    /// Leaves on the server before deleting the local period. One that is already gone there
    /// counts as left.
    pub async fn leave(&self, id: Uuid) -> Result<(), CoreError> {
        let left = self
            .request(
                true,
                |t| async move { Ok(self.api.taste_leave(&t, id).await?) },
            )
            .await;
        match left {
            Ok(()) | Err(CoreError::Api(HttpErrorCode::NotFound)) => self.clear(id).await,
            Err(error) => Err(error),
        }
    }

    /// Reads all deck pages, falling back to the saved deck only when offline.
    pub async fn deck(&self, id: Uuid) -> Result<Vec<Card>, CoreError> {
        self.require(id).await?;
        let mut cards = Vec::new();
        let mut after = None;
        loop {
            let page = self
                .request(true, |t| async move {
                    Ok(self.api.taste_cards(&t, id, after).await?)
                })
                .await;
            let page = match page {
                Ok(page) => page,
                Err(CoreError::Network) => {
                    let _guard = self.store.taste_gate.lock().await;
                    self.require(id).await?;
                    let id = id.to_string();
                    let rows = self.write(move |s| s.taste_cards(&id)).await?;
                    return rows
                        .into_iter()
                        .map(|r| serde_json::from_str(&r).map_err(|_| CoreError::StorageCorrupt))
                        .collect();
                }
                Err(error) => return Err(self.clear_if_missing(id, error).await),
            };
            cards.extend(page.cards);
            match page.next_after {
                Some(next) if after.is_none_or(|old| next > old) => after = Some(next),
                Some(_) => return Err(CoreError::Internal),
                None => break,
            }
        }
        let rows = cards
            .iter()
            .map(|c| {
                Ok((
                    c.id.to_string(),
                    i64::from(c.position),
                    serde_json::to_string(c).map_err(|_| CoreError::Internal)?,
                ))
            })
            .collect::<Result<Vec<_>, CoreError>>()?;
        let _guard = self.store.taste_gate.lock().await;
        self.require(id).await?;
        self.write(move |s| s.save_taste_cards(&id.to_string(), &rows))
            .await?;
        Ok(cards)
    }

    /// Fetches and verifies a picture without holding the account lock during download.
    pub async fn picture(&self, hash: String) -> Result<Vec<u8>, CoreError> {
        let id = self.current().await?;
        let lookup = hash.clone();
        {
            let _guard = self.store.taste_gate.lock().await;
            self.require(id).await?;
            if let Some(bytes) = self
                .write(move |s| s.taste_picture(&id.to_string(), &lookup))
                .await?
            {
                return Ok(bytes);
            }
        }
        #[cfg(test)]
        self.places_asked.send_modify(|asked| *asked += 1);
        let place = run_cancellable(Some(&self.cancel), self.api.picture_place())
            .await
            .ok_or(CoreError::InvalidState)??;
        let (name, held) = (&hash, &place);
        let bytes = self
            .request(false, |t| async move {
                Ok(self.api.taste_picture(held, &t, name).await?)
            })
            .await?;
        drop(place);
        let actual = relay_network::taste::picture_hash(&bytes);
        if actual != hash {
            return Err(CoreError::InvalidInput);
        }
        let _guard = self.store.taste_gate.lock().await;
        self.require(id).await?;
        let saved = bytes.clone();
        self.write(move |s| s.save_taste_picture(&id.to_string(), &hash, &saved))
            .await?;
        Ok(bytes)
    }

    /// Returns server answers overlaid by those of this device that the server may not have
    /// counted yet: the unsent ones and those sent while this reads.
    pub async fn answers(&self, id: Uuid) -> Result<Vec<SavedAnswer>, CoreError> {
        self.require(id).await?;
        let sent_before = self
            .write(move |s| s.taste_answers(&id.to_string(), false))
            .await?
            .into_iter()
            .map(|row| (row.card_id, row.sent_revision))
            .collect::<BTreeMap<_, _>>();
        let mut answers = BTreeMap::new();
        let mut offline = false;
        let mut after = None;
        loop {
            let page = self
                .request(true, |t| async move {
                    Ok(self.api.taste_answers(&t, id, after).await?)
                })
                .await;
            let page = match page {
                Ok(p) => p,
                Err(CoreError::Network) => {
                    offline = true;
                    answers.clear();
                    break;
                }
                Err(e) => return Err(self.clear_if_missing(id, e).await),
            };
            for answer in page.answers {
                answers.insert(answer.card_id, answer);
            }
            match page.next_after {
                Some(next) if after.is_none_or(|old| next > old) => after = Some(next),
                Some(_) => return Err(CoreError::Internal),
                None => break,
            }
        }
        let _guard = self.store.taste_gate.lock().await;
        self.require(id).await?;
        let rows = self
            .write(move |s| s.taste_answers(&id.to_string(), false))
            .await?;
        for row in rows {
            let sent_before = sent_before.get(&row.card_id).copied().unwrap_or(0);
            if offline || row.revision > row.sent_revision || row.sent_revision > sent_before {
                let card_id = row.card_id.parse().map_err(|_| CoreError::StorageCorrupt)?;
                let answer = CardAnswer::from_wire(&row.answer).ok_or(CoreError::StorageCorrupt)?;
                let tone = row
                    .tone
                    .map(|t| Tone::from_wire(&t).ok_or(CoreError::StorageCorrupt))
                    .transpose()?;
                answers.insert(
                    card_id,
                    SavedAnswer {
                        card_id,
                        answer,
                        tone,
                    },
                );
            }
        }
        Ok(answers.into_values().collect())
    }

    /// Stores an answer before waking the sender.
    pub async fn answer(
        &self,
        id: Uuid,
        card_id: Uuid,
        answer: CardAnswer,
        tone: Option<Tone>,
    ) -> Result<(), CoreError> {
        if answer == CardAnswer::Unknown
            || tone == Some(Tone::Unknown)
            || (tone.is_some() && answer != CardAnswer::Like)
        {
            return Err(CoreError::InvalidInput);
        }
        let _guard = self.store.taste_gate.lock().await;
        self.require(id).await?;
        self.write(move |s| {
            s.save_taste_answer(
                &id.to_string(),
                &card_id.to_string(),
                answer.as_str(),
                tone.map(Tone::as_str),
            )
        })
        .await?;
        self.unsent.send_replace(true);
        self.wake.notify_one();
        Ok(())
    }

    /// Watches whether the current membership has pending answers.
    pub fn watch_unsent(&self) -> watch::Receiver<bool> {
        self.unsent.subscribe()
    }

    async fn update_unsent(&self) -> Result<(), CoreError> {
        let pending = self
            .write(|s| match s.taste_membership()? {
                Some(id) => Ok(!s.taste_answers(&id, true)?.is_empty()),
                None => Ok(false),
            })
            .await?;
        self.unsent.send_replace(pending);
        Ok(())
    }

    /// Sends pending answers serially in card order and batches of at most 50.
    pub async fn flush(&self) -> Result<(), CoreError> {
        let _sender = self.store.taste_send.lock().await;
        let admission = self.admission.load(Ordering::SeqCst);
        if admission % 2 == 1 {
            return Err(CoreError::Api(HttpErrorCode::MatchingUnavailable));
        }
        let result = self.send_unsent().await;
        if result.is_err_and(kept_out) {
            self.refuse(admission);
        }
        result
    }

    /// The part of [`Self::flush`] that holds the place of the only sender.
    async fn send_unsent(&self) -> Result<(), CoreError> {
        loop {
            let id = match self.current().await {
                Ok(id) => id,
                Err(CoreError::InvalidState) => return Ok(()),
                Err(e) => return Err(e),
            };
            let rows = self
                .write(move |s| s.taste_answers(&id.to_string(), true))
                .await?;
            if rows.is_empty() {
                let _guard = self.store.taste_gate.lock().await;
                self.update_unsent().await?;
                return Ok(());
            }
            if !self.status_checked.load(Ordering::SeqCst) {
                let status = self
                    .request(
                        true,
                        |t| async move { Ok(self.api.taste_status(&t).await?) },
                    )
                    .await?;
                let Some(status) = status else {
                    return Err(CoreError::Api(HttpErrorCode::MatchingUnavailable));
                };
                if status.membership_id != Some(id) {
                    return Err(self
                        .clear_if_missing(id, CoreError::Api(HttpErrorCode::NotFound))
                        .await);
                }
                if !status.available {
                    return Err(CoreError::Api(HttpErrorCode::MatchingUnavailable));
                }
                self.status_checked.store(true, Ordering::SeqCst);
            }
            let rows = rows.into_iter().take(MAX_ITEMS).collect::<Vec<_>>();
            let items = rows
                .iter()
                .map(|r| {
                    Ok(AnswerItem {
                        card_id: r.card_id.parse().map_err(|_| CoreError::StorageCorrupt)?,
                        answer: CardAnswer::from_wire(&r.answer)
                            .ok_or(CoreError::StorageCorrupt)?,
                        tone: r
                            .tone
                            .as_deref()
                            .map(|t| Tone::from_wire(t).ok_or(CoreError::StorageCorrupt))
                            .transpose()?,
                        revision: r.revision,
                    })
                })
                .collect::<Result<Vec<_>, CoreError>>()?;
            let body = AnswersRequest { answers: items };
            let result = self
                .request(true, |t| {
                    let body = body.clone();
                    async move { Ok(self.api.taste_save_answers(&t, id, &body).await?) }
                })
                .await;
            let result = match result {
                Ok(r) => r,
                Err(e) => return Err(self.clear_if_missing(id, e).await),
            };
            if result.results.len() != rows.len()
                || result.results.iter().zip(&rows).any(|(r, sent)| {
                    r.card_id.to_string() != sent.card_id
                        || !matches!(
                            r.status,
                            AnswerStatus::Saved | AnswerStatus::Unchanged | AnswerStatus::Gone
                        )
                })
            {
                return Err(CoreError::Internal);
            }
            let _guard = self.store.taste_gate.lock().await;
            self.require(id).await?;
            self.write(move |s| {
                for row in rows {
                    s.confirm_taste_answer(&id.to_string(), &row.card_id, row.revision)?;
                }
                Ok(())
            })
            .await?;
            self.update_unsent().await?;
        }
    }

    /// Reads the current introduction.
    pub async fn introduction(&self) -> Result<IntroductionResponse, CoreError> {
        self.request(true, |t| async move {
            Ok(self.api.taste_introduction(&t).await?)
        })
        .await
    }
    /// Replies to an introduction.
    pub async fn reply(&self, id: Uuid, body: ReplyRequest) -> Result<ReplyResponse, CoreError> {
        self.request(true, |t| {
            let body = body.clone();
            async move { Ok(self.api.taste_reply(&t, id, &body).await?) }
        })
        .await
    }
    /// Reports an introduction; the server also records the block.
    pub async fn report(&self, id: Uuid, body: ReportRequest) -> Result<(), CoreError> {
        self.request(true, |t| {
            let body = body.clone();
            async move { Ok(self.api.taste_report(&t, id, &body).await?) }
        })
        .await
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;
