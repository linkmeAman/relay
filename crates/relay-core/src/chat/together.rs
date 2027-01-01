//! Campfire games (ADR-076) and reminders (ADR-077) of this store's user.
use super::{ChatService, pending_send, store::StoreHandle};
use crate::{
    AccountApi, CoreError,
    campfire::{self, Hint, Puzzle, PuzzleId},
    cards::{self, Card, Choice},
    chat::ports::ChatApi,
    questions::{self, Day},
};
use relay_domain::{ClientMessageId, ConversationId, IdGenerator, UuidV7Generator};
use relay_storage::{
    BodyMatch, ConversationOverview, Game, PickQueued, Reminder, ReminderAdded, StorageError, Store,
};
use std::{
    sync::{Arc, Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};

/// Done reminders are kept this long, in seconds.
const DONE_KEPT: i64 = 30 * 24 * 60 * 60;
/// The longest time a card can show, in milliseconds.
const LONGEST_GAME: i64 = 359_999_000;

/// One puzzle and how far the user is with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameState {
    /// The puzzle with its areas.
    pub puzzle: Arc<Puzzle>,
    /// One character per cell, row by row: `.` empty, `x` mark, `f` fire.
    pub cells: String,
    /// Time spent, in milliseconds.
    pub active_ms: i64,
    /// Number of hints used.
    pub hints: u8,
    /// When it was solved, in unix seconds.
    pub solved_at: Option<i64>,
    /// Cells with a fire that breaks a rule.
    pub conflicts: Vec<u8>,
    /// Whether a rule of the night is broken right now.
    pub night_broken: bool,
}

/// A reminder with the handle of the other person of its chat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReminderRow {
    /// The stored reminder.
    pub reminder: Reminder,
    /// Handle of the other person, when the chat is known and the person still exists.
    pub peer_handle: Option<String>,
}

/// A reminder to be added.
#[derive(Clone)]
pub struct NewReminder {
    /// What to be reminded of.
    pub text: String,
    /// When it is due, in unix seconds.
    pub due_at: i64,
    /// Offset from UTC, in minutes, that the time was chosen in.
    pub offset_minutes: i32,
    /// The chat it belongs to.
    pub conversation_id: Option<ConversationId>,
    /// Whether the other person of the chat gets a card for it.
    pub shared: bool,
}

/// Why a reminder was not added or moved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReminderRefused {
    /// Too many are open.
    Full,
    /// The time is over.
    TimePast,
    /// The text is empty, too long or has characters that are not allowed.
    Text,
    /// The chat takes no message.
    CannotShare,
    /// There is no open reminder with this id.
    Gone,
}

/// Why a fireside answer was not sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickRefused {
    /// This user already answered this day's question in this chat.
    AlreadyAnswered,
    /// The chat takes no message.
    CannotShare,
}

/// The two choices of `day`'s fireside question.
pub fn question_today(day: Day) -> (&'static str, &'static str) {
    questions::pair(day)
}

fn unix_seconds() -> Result<i64, CoreError> {
    let elapsed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CoreError::Internal)?;
    i64::try_from(elapsed.as_secs()).map_err(|_| CoreError::Internal)
}

/// Ten characters that cards accept, from the random part of a new UUID.
fn new_reminder_id() -> String {
    const LETTERS: &[u8; 31] = b"23456789abcdefghjkmnpqrstuvwxyz";
    let mut random = UuidV7Generator.new_id().as_u128() & ((1 << 62) - 1);
    (0..10)
        .map(|_| {
            let letter = LETTERS[usize::try_from(random % 31).unwrap_or_default()];
            random /= 31;
            char::from(letter)
        })
        .collect()
}

/// The puzzle of `id`. The last one is kept: a board is saved after every few taps.
async fn puzzle(id: PuzzleId) -> Result<Arc<Puzzle>, CoreError> {
    static LAST: Mutex<Option<Arc<Puzzle>>> = Mutex::new(None);
    let last = || LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(known) = last().as_ref().filter(|puzzle| puzzle.id == id) {
        return Ok(known.clone());
    }
    let made = tokio::task::spawn_blocking(move || campfire::puzzle(id).map(Arc::new))
        .await
        .map_err(|_| CoreError::Internal)??;
    *last() = Some(made.clone());
    Ok(made)
}

fn fires(cells: &str) -> Vec<u8> {
    (0..=u8::MAX)
        .zip(cells.bytes())
        .filter_map(|(cell, kind)| (kind == b'f').then_some(cell))
        .collect()
}

fn fits(puzzle: &Puzzle, cells: &str) -> bool {
    cells.len() == puzzle.areas.len() && cells.bytes().all(|c| matches!(c, b'.' | b'x' | b'f'))
}

fn stored_game(s: &Store, puzzle: &Puzzle) -> Result<Game, StorageError> {
    let id = puzzle.id.to_string();
    let known = s.game(&id)?.filter(|game| fits(puzzle, &game.cells));
    Ok(known.unwrap_or_else(|| Game {
        puzzle_id: id,
        cells: ".".repeat(puzzle.areas.len()),
        active_ms: 0,
        hints: 0,
        solved_at: None,
        updated_at: 0,
    }))
}

fn state(puzzle: Arc<Puzzle>, game: Game) -> GameState {
    let checked = campfire::check(&puzzle, &fires(&game.cells));
    GameState {
        conflicts: checked.conflicts,
        night_broken: checked.night_broken,
        puzzle,
        cells: game.cells,
        active_ms: game.active_ms,
        hints: game.hints,
        solved_at: game.solved_at,
    }
}

/// Whether the user can send a message in this chat.
fn takes_messages(chat: &ConversationOverview) -> bool {
    let row = &chat.conversation;
    !row.peer_deleted
        && !row
            .contact_state
            .is_some_and(|state| state.blocked_by_me || state.ended_by_me)
}

/// Whether the chat has the message that says this shared reminder is done. Both people have
/// the same text, so the message is known exactly and nothing else in the chat can hide it.
fn told_done(s: &Store, chat: ConversationId, reminder: &Reminder) -> Result<bool, StorageError> {
    let card = Card::ReminderDone {
        id: reminder.id.clone(),
        text: reminder.text.clone(),
    };
    card.body()
        .map_or(Ok(false), |body| s.has_message(chat, &body))
}

/// Local Campfire games in one store, independent of a chat session.
pub struct CampfireGames {
    store: StoreHandle,
    clock: fn() -> Result<i64, CoreError>,
}

/// Guest progress and whether the account would gain anything by copying it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestCopySummary {
    /// Solved puzzles.
    pub solved: usize,
    /// Unsolved puzzles with marks or hints.
    pub started: usize,
    /// Whether the account would gain progress.
    pub gains: bool,
}

/// Solved puzzles, and unsolved ones with marks or hints.
fn solved_and_started(games: &[Game]) -> (usize, usize) {
    let solved = games.iter().filter(|g| g.solved_at.is_some()).count();
    let begun = |g: &&Game| g.hints > 0 || g.cells.bytes().any(|c| c != b'.');
    let open = games.iter().filter(|g| g.solved_at.is_none());
    (solved, open.filter(begun).count())
}

/// Guest-only games. Callers must keep one instance for this directory.
pub struct GuestGames {
    path: std::path::PathBuf,
    games: Arc<tokio::sync::Mutex<Option<CampfireGames>>>,
    recovered: std::sync::atomic::AtomicBool,
}

impl GuestGames {
    /// Open the separate guest database with its own secure-storage key.
    pub async fn open(directory: std::path::PathBuf, key: [u8; 32]) -> Result<Self, CoreError> {
        let path = directory.join("campfire-guest.db");
        let open_path = path.clone();
        let (store, outcome) = tokio::task::spawn_blocking(move || {
            std::fs::create_dir_all(directory).map_err(|_| CoreError::Storage)?;
            relay_storage::open_or_recover(&open_path, &key).map_err(CoreError::from)
        })
        .await
        .map_err(|_| CoreError::Internal)??;
        Ok(Self::from_opened(path, store, outcome))
    }

    fn from_opened(
        path: std::path::PathBuf,
        store: Store,
        outcome: relay_storage::OpenOutcome,
    ) -> Self {
        let recovered = !matches!(outcome, relay_storage::OpenOutcome::Opened);
        Self {
            path,
            games: Arc::new(tokio::sync::Mutex::new(Some(CampfireGames::new(
                StoreHandle::from_opened(store, outcome),
                unix_seconds,
            )))),
            recovered: std::sync::atomic::AtomicBool::new(recovered),
        }
    }

    /// Take the one-time notice that recovery may have lost earlier progress.
    pub fn take_recovery_notice(&self) -> bool {
        self.recovered
            .swap(false, std::sync::atomic::Ordering::SeqCst)
    }

    // The spawned task owns the lock until all blocking jobs finish, even if its caller leaves.
    async fn run<T, F, Fut>(&self, op: F) -> Result<T, CoreError>
    where
        T: Send + 'static,
        F: FnOnce(tokio::sync::OwnedMutexGuard<Option<CampfireGames>>) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = Result<T, CoreError>> + Send + 'static,
    {
        let games = self.games.clone();
        tokio::spawn(async move { op(games.lock_owned().await).await })
            .await
            .map_err(|_| CoreError::Internal)?
    }

    /// Read a guest puzzle.
    pub async fn game(&self, id: PuzzleId) -> Result<GameState, CoreError> {
        self.run(move |games| async move {
            games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .game(id)
                .await
        })
        .await
    }

    /// Save a guest board.
    pub async fn save_game(
        &self,
        id: PuzzleId,
        cells: String,
        active_ms: i64,
    ) -> Result<GameState, CoreError> {
        self.run(move |games| async move {
            games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .save_game(id, cells, active_ms)
                .await
        })
        .await
    }

    /// Apply a guest hint.
    pub async fn hint_game(&self, id: PuzzleId, active_ms: i64) -> Result<GameState, CoreError> {
        self.run(move |games| async move {
            games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .hint_game(id, active_ms)
                .await
        })
        .await
    }

    /// List solved guest days.
    pub async fn solved_days(
        &self,
        from: PuzzleId,
        to: PuzzleId,
    ) -> Result<Vec<PuzzleId>, CoreError> {
        self.run(move |games| async move {
            games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .solved_days(from, to)
                .await
        })
        .await
    }

    /// List solved guest puzzles among the supplied IDs.
    pub async fn solved_games(&self, ids: Vec<PuzzleId>) -> Result<Vec<PuzzleId>, CoreError> {
        self.run(move |games| async move {
            games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .solved_games(ids)
                .await
        })
        .await
    }

    /// Count progress without an account.
    pub async fn progress(&self) -> Result<GuestCopySummary, CoreError> {
        self.run(move |games| async move {
            let snapshot = games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .store
                .run(|s| s.game_snapshot())
                .await?;
            let (solved, started) = solved_and_started(&snapshot);
            Ok(GuestCopySummary {
                solved,
                started,
                gains: false,
            })
        })
        .await
    }

    /// Count guest progress and check whether the agreed session would gain anything.
    pub async fn copy_summary<A: ChatApi, B: AccountApi>(
        &self,
        account: &Arc<ChatService<A, B>>,
        session: crate::account::session::SessionStamp,
    ) -> Result<GuestCopySummary, CoreError> {
        let account = Arc::downgrade(account);
        self.run(move |games| async move {
            let snapshot = games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .store
                .run(|s| s.game_snapshot())
                .await?;
            let (solved, started) = solved_and_started(&snapshot);
            let service = account.upgrade().ok_or(CoreError::NotSignedIn)?;
            let owner = service.account.clone();
            if session.identity.user_id != service.self_user_id {
                return Err(CoreError::NotSignedIn);
            }
            let gains = service
                .store
                .run_if(
                    move || owner.may_begin(session),
                    move |s| s.games_would_change(&snapshot),
                )
                .await?
                .ok_or(CoreError::NotSignedIn)?;
            Ok(GuestCopySummary {
                solved,
                started,
                gains,
            })
        })
        .await
    }

    /// Copy a consistent snapshot to the agreed session after caller consent.
    pub async fn copy_to<A: ChatApi, B: AccountApi>(
        &self,
        account: &Arc<ChatService<A, B>>,
        session: crate::account::session::SessionStamp,
    ) -> Result<(), CoreError> {
        let account = Arc::downgrade(account);
        self.run(move |games| async move {
            let snapshot = games
                .as_ref()
                .ok_or(CoreError::InvalidState)?
                .store
                .run(|s| s.game_snapshot())
                .await?;
            let service = account.upgrade().ok_or(CoreError::NotSignedIn)?;
            let owner = service.account.clone();
            if session.identity.user_id != service.self_user_id {
                return Err(CoreError::NotSignedIn);
            }
            service
                .store
                .run_if(
                    move || owner.may_begin(session),
                    move |s| s.merge_games(&snapshot),
                )
                .await?
                .ok_or(CoreError::NotSignedIn)
        })
        .await
    }

    /// Clear a closed or unopenable guest store. The caller removes its key after success.
    pub async fn clear_closed(directory: std::path::PathBuf) -> Result<(), CoreError> {
        tokio::task::spawn_blocking(move || {
            relay_storage::clear_store(&directory.join("campfire-guest.db"))
        })
        .await
        .map_err(|_| CoreError::Internal)?
        .map_err(CoreError::from)
    }

    /// Close and delete the guest database. After success or failure this object stays closed;
    /// the caller must open a new object with a new key and remove the old key after success.
    pub async fn clear(&self) -> Result<(), CoreError> {
        let directory = self.path.parent().ok_or(CoreError::Internal)?.to_path_buf();
        self.run(move |mut games| async move {
            let closed = games.take().ok_or(CoreError::InvalidState)?;
            tokio::task::spawn_blocking(move || {
                drop(closed);
                relay_storage::clear_store(&directory.join("campfire-guest.db"))
            })
            .await
            .map_err(|_| CoreError::Internal)?
            .map_err(CoreError::from)
        })
        .await
    }
}

impl CampfireGames {
    /// Uses the given store and a clock returning Unix seconds.
    pub fn new(store: StoreHandle, clock: fn() -> Result<i64, CoreError>) -> Self {
        Self { store, clock }
    }

    /// One puzzle with what was done before.
    pub async fn game(&self, id: PuzzleId) -> Result<GameState, CoreError> {
        self.on_game(id, |_, _| false).await
    }

    /// Keeps the board. A solved game never changes any more.
    pub async fn save_game(
        &self,
        id: PuzzleId,
        cells: String,
        active_ms: i64,
    ) -> Result<GameState, CoreError> {
        if !fits(&*puzzle(id).await?, &cells) {
            return Err(CoreError::InvalidInput);
        }
        self.on_game(id, move |_, game| {
            game.cells = cells;
            game.active_ms = active_ms.max(game.active_ms).min(LONGEST_GAME);
            true
        })
        .await
    }

    /// Places the next fire or takes a wrong one away, and counts it as a hint.
    pub async fn hint_game(&self, id: PuzzleId, active_ms: i64) -> Result<GameState, CoreError> {
        self.on_game(id, move |puzzle, game| {
            let (cell, kind) = match campfire::hint(puzzle, &fires(&game.cells)) {
                Some(Hint::Place(cell)) => (cell, "f"),
                Some(Hint::Remove(cell)) => (cell, "."),
                None => return false,
            };
            let cell = usize::from(cell);
            game.cells.replace_range(cell..=cell, kind);
            game.hints = game.hints.saturating_add(1);
            game.active_ms = active_ms.max(game.active_ms).min(LONGEST_GAME);
            true
        })
        .await
    }

    /// Runs `change` on the stored board and keeps it when the answer is true.
    async fn on_game(
        &self,
        id: PuzzleId,
        change: impl FnOnce(&Puzzle, &mut Game) -> bool + Send + 'static,
    ) -> Result<GameState, CoreError> {
        let puzzle = puzzle(id).await?;
        let now = (self.clock)()?;
        self.store
            .run(move |s| {
                let mut game = stored_game(s, &puzzle)?;
                if game.solved_at.is_none() && change(&puzzle, &mut game) {
                    let solved = campfire::check(&puzzle, &fires(&game.cells)).solved;
                    game.solved_at = solved.then_some(now);
                    game.updated_at = now.max(game.updated_at);
                    s.save_game(&game)?;
                }
                Ok(state(puzzle, game))
            })
            .await
    }

    /// The days from `from` to `to`, both included, whose daily puzzle is solved.
    pub async fn solved_days(
        &self,
        from: PuzzleId,
        to: PuzzleId,
    ) -> Result<Vec<PuzzleId>, CoreError> {
        let days = self
            .store
            .run(move |s| s.solved_days(&from.to_string(), &to.to_string()))
            .await?;
        Ok(days.iter().filter_map(|id| id.parse().ok()).collect())
    }

    /// Which of these puzzles are solved. At most 200 are looked up.
    pub async fn solved_games(&self, ids: Vec<PuzzleId>) -> Result<Vec<PuzzleId>, CoreError> {
        let ids: Vec<String> = ids.iter().take(200).map(PuzzleId::to_string).collect();
        let solved = self.store.run(move |s| s.solved_games(&ids)).await?;
        Ok(solved
            .iter()
            .filter_map(|game| game.puzzle_id.parse().ok())
            .collect())
    }
}

impl<A: ChatApi, B: AccountApi> ChatService<A, B> {
    fn campfire_games(&self) -> CampfireGames {
        CampfireGames::new(self.store.clone(), unix_seconds)
    }

    /// One puzzle with what was done before.
    pub async fn game(&self, id: PuzzleId) -> Result<GameState, CoreError> {
        self.campfire_games().game(id).await
    }

    /// Keeps the board. A solved game never changes any more.
    pub async fn save_game(
        &self,
        id: PuzzleId,
        cells: String,
        active_ms: i64,
    ) -> Result<GameState, CoreError> {
        self.campfire_games().save_game(id, cells, active_ms).await
    }

    /// Places the next fire or takes a wrong one away, and counts it as a hint.
    pub async fn hint_game(&self, id: PuzzleId, active_ms: i64) -> Result<GameState, CoreError> {
        self.campfire_games().hint_game(id, active_ms).await
    }

    /// The days from `from` to `to`, both included, whose daily puzzle is solved.
    pub async fn solved_days(
        &self,
        from: PuzzleId,
        to: PuzzleId,
    ) -> Result<Vec<PuzzleId>, CoreError> {
        self.campfire_games().solved_days(from, to).await
    }

    /// Which of these puzzles are solved. At most 200 are looked up.
    pub async fn solved_games(&self, ids: Vec<PuzzleId>) -> Result<Vec<PuzzleId>, CoreError> {
        self.campfire_games().solved_games(ids).await
    }

    /// The message that shares a solved puzzle.
    pub async fn game_card(&self, id: PuzzleId) -> Result<String, CoreError> {
        let game = self.store.run(move |s| s.game(&id.to_string())).await?;
        let game = game
            .filter(|game| game.solved_at.is_some())
            .ok_or(CoreError::InvalidInput)?;
        let seconds = u32::try_from(game.active_ms.clamp(1000, LONGEST_GAME) / 1000)
            .map_err(|_| CoreError::Internal)?;
        Card::Campfire {
            puzzle: id,
            seconds,
            hints: game.hints,
        }
        .body()
    }

    /// All reminders, open ones first, each group by due time.
    pub async fn reminders(&self) -> Result<Vec<ReminderRow>, CoreError> {
        let kept_from = unix_seconds()? - DONE_KEPT;
        self.store
            .run(move |s| {
                s.prune_reminders(kept_from)?;
                let chats = s.conversations()?;
                let rows = s.reminders()?.into_iter().map(|reminder| ReminderRow {
                    peer_handle: chats
                        .iter()
                        .find(|chat| Some(chat.id) == reminder.conversation_id)
                        .filter(|chat| !chat.peer_deleted)
                        .map(|chat| chat.peer_handle.clone()),
                    reminder,
                });
                Ok(rows.collect())
            })
            .await
    }

    /// Adds a reminder and, for a shared one, queues its card in the chat.
    pub async fn add_reminder(
        &self,
        new: NewReminder,
    ) -> Result<Result<Reminder, ReminderRefused>, CoreError> {
        let now = unix_seconds()?;
        let Ok(text) = cards::clean_text(&new.text) else {
            return Ok(Err(ReminderRefused::Text));
        };
        if new.due_at <= now {
            return Ok(Err(ReminderRefused::TimePast));
        }
        let reminder = Reminder {
            id: new_reminder_id(),
            text: text.clone(),
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
            conversation_id: new.conversation_id,
            shared: new.shared,
            done_at: None,
            created_at: now,
        };
        // Also checks the time and the offset, for a reminder that is not shared.
        let body = Card::Reminder {
            id: reminder.id.clone(),
            text,
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
        }
        .body()?;
        let card = match (new.shared, new.conversation_id) {
            (true, Some(chat)) => Some(pending_send(
                ClientMessageId(UuidV7Generator.new_id()),
                chat,
                body,
            )?),
            (true, None) => return Err(CoreError::InvalidInput),
            (false, _) => None,
        };
        let own = self.self_user_id;
        let shared_in = card.as_ref().map(|card| card.conversation_id);
        let added = self
            .store
            .run(move |s| {
                if let Some(chat) = shared_in
                    && !s
                        .overview(own, None, chat)?
                        .as_ref()
                        .is_some_and(takes_messages)
                {
                    return Ok(Err(ReminderRefused::CannotShare));
                }
                match s.add_reminder(&reminder, card.as_ref())? {
                    ReminderAdded::Stored => {}
                    ReminderAdded::Existing => return Err(StorageError::Database),
                    ReminderAdded::Full => return Ok(Err(ReminderRefused::Full)),
                }
                Ok(Ok(reminder))
            })
            .await?;
        if let (Ok(_), Some(chat)) = (&added, shared_in) {
            self.announce_queued(chat);
        }
        Ok(added)
    }

    /// Adds the reminder of a card in a chat to the user's own list. Harmless when it is
    /// there already.
    pub async fn accept_reminder(
        &self,
        id: String,
        new: NewReminder,
    ) -> Result<Result<(), ReminderRefused>, CoreError> {
        let now = unix_seconds()?;
        let chat = new.conversation_id.ok_or(CoreError::InvalidInput)?;
        let Ok(text) = cards::clean_text(&new.text) else {
            return Ok(Err(ReminderRefused::Text));
        };
        Card::Reminder {
            id: id.clone(),
            text: text.clone(),
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
        }
        .body()?;
        if new.due_at <= now {
            return Ok(Err(ReminderRefused::TimePast));
        }
        let reminder = Reminder {
            id,
            text,
            due_at: new.due_at,
            offset_minutes: new.offset_minutes,
            conversation_id: Some(chat),
            shared: true,
            done_at: None,
            created_at: now,
        };
        self.store
            .run(move |s| match s.add_reminder(&reminder, None)? {
                ReminderAdded::Full => Ok(Err(ReminderRefused::Full)),
                ReminderAdded::Existing => Ok(Ok(())),
                ReminderAdded::Stored => {
                    // The other person may have finished it before it was added here.
                    if told_done(s, chat, &reminder)? {
                        s.finish_reminder(&reminder.id, now, None)?;
                    }
                    Ok(Ok(()))
                }
            })
            .await
    }

    /// Gives an open reminder another time, only on the user's own list.
    pub async fn move_reminder(
        &self,
        id: String,
        due_at: i64,
        offset_minutes: i32,
    ) -> Result<Result<(), ReminderRefused>, CoreError> {
        if due_at <= unix_seconds()? {
            return Ok(Err(ReminderRefused::TimePast));
        }
        if !cards::valid_time(due_at, offset_minutes) {
            return Err(CoreError::InvalidInput);
        }
        let moved = self
            .store
            .run(move |s| s.move_reminder(&id, due_at, offset_minutes))
            .await?;
        Ok(if moved {
            Ok(())
        } else {
            Err(ReminderRefused::Gone)
        })
    }

    /// Marks a reminder as done. The first time for a shared one also tells the other person,
    /// if the chat takes messages and doesn't say so already.
    pub async fn finish_reminder(&self, id: String) -> Result<(), CoreError> {
        let now = unix_seconds()?;
        let own = self.self_user_id;
        let told = self
            .store
            .run(move |s| {
                let Some(reminder) = s.reminder(&id)? else {
                    return Ok(None);
                };
                let chat = match reminder.conversation_id {
                    Some(chat) if reminder.shared && !told_done(s, chat, &reminder)? => s
                        .overview(own, None, chat)?
                        .as_ref()
                        .is_some_and(takes_messages)
                        .then_some(chat),
                    _ => None,
                };
                // The text was checked when it was stored, so there is always a message.
                let message = chat.and_then(|chat| {
                    let card = Card::ReminderDone {
                        id: id.clone(),
                        text: reminder.text,
                    };
                    let id = ClientMessageId(UuidV7Generator.new_id());
                    card.body()
                        .and_then(|body| pending_send(id, chat, body))
                        .ok()
                });
                let first = s.finish_reminder(&id, now, message.as_ref())?;
                Ok(message.filter(|_| first).map(|m| m.conversation_id))
            })
            .await?;
        if let Some(chat) = told {
            self.announce_queued(chat);
        }
        Ok(())
    }

    /// Removes a reminder from the user's own list.
    pub async fn delete_reminder(&self, id: String) -> Result<(), CoreError> {
        self.store
            .run(move |s| s.delete_reminder(&id))
            .await
            .map(|_| ())
    }

    /// Marks the open shared reminders of a chat, or of all chats, as done when a message
    /// says so. True when one changed.
    pub async fn refresh_reminders(&self, only: Option<ConversationId>) -> Result<bool, CoreError> {
        let now = unix_seconds()?;
        self.store
            .run(move |s| {
                let mut changed = false;
                for reminder in s.open_shared_reminders()? {
                    let Some(chat) = reminder.conversation_id else {
                        continue;
                    };
                    if only.is_none_or(|only| only == chat) && told_done(s, chat, &reminder)? {
                        changed |= s.finish_reminder(&reminder.id, now, None)?;
                    }
                }
                Ok(changed)
            })
            .await
    }

    /// Queues this user's answer to `day`'s fireside question in `conversation_id`. Refuses a
    /// second own answer for the same day and chat, or a blocked, ended, or deleted-peer
    /// chat.
    pub async fn pick_send(
        &self,
        conversation_id: ConversationId,
        day: Day,
        choice: Choice,
    ) -> Result<Result<ClientMessageId, PickRefused>, CoreError> {
        let first = Card::Pick {
            day,
            choice: Choice::First,
        }
        .body()?;
        let second = Card::Pick {
            day,
            choice: Choice::Second,
        }
        .body()?;
        let body = match choice {
            Choice::First => first.clone(),
            Choice::Second => second.clone(),
        };
        let id = ClientMessageId(UuidV7Generator.new_id());
        let pending = pending_send(id, conversation_id, body)?;
        let own = self.self_user_id;
        let outcome = self
            .store
            .run(move |s| s.queue_pick(own, &first, &second, &pending))
            .await?;
        match outcome {
            PickQueued::Queued => {
                self.announce_queued(conversation_id);
                Ok(Ok(id))
            }
            PickQueued::AlreadyAnswered => Ok(Err(PickRefused::AlreadyAnswered)),
            PickQueued::CannotShare => Ok(Err(PickRefused::CannotShare)),
        }
    }

    /// The first answer of each person in `conversation_id` for `day`: mine (confirmed or
    /// waiting) and the other person's (confirmed).
    pub async fn picks(
        &self,
        conversation_id: ConversationId,
        day: Day,
    ) -> Result<(Option<Choice>, Option<Choice>), CoreError> {
        let first = Card::Pick {
            day,
            choice: Choice::First,
        }
        .body()?;
        let second = Card::Pick {
            day,
            choice: Choice::Second,
        }
        .body()?;
        let own = self.self_user_id;
        let (mine, theirs) = self
            .store
            .run(move |s| s.first_messages(conversation_id, own, &first, &second))
            .await?;
        let to_choice = |matched| match matched {
            Some(BodyMatch::First) => Some(Choice::First),
            Some(BodyMatch::Second) => Some(Choice::Second),
            None => None,
        };
        Ok((to_choice(mine), to_choice(theirs)))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::panic)]
mod tests;
