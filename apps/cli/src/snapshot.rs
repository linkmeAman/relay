//! `sync.reset_required` snapshot for `relay listen` (`ADR-029`, `PRO-038`).
//!
//! The CLI keeps no local message store, so "applying" the snapshot means fetching the
//! conversation list and the latest page of each conversation's history and printing it.
//! The listener prints the lines only after every request succeeded and then stores exactly
//! the server-captured head as its cursor; events after that head replay through catch-up.

use relay_domain::EventSeq;
use relay_network::ApiClient;
use relay_protocol::http::{ConversationListQuery, HISTORY_DEFAULT_LIMIT, HistoryQuery};

use crate::{commands::render_message_sender_and_body, listen::FetchError, session::State};

/// Fetches the full snapshot and returns the lines to print, or the first failure.
pub(crate) async fn fetch(
    api: &ApiClient,
    state: &State,
    head: EventSeq,
) -> Result<Vec<String>, FetchError> {
    let Some(session) = state.session.as_ref() else {
        return Err(FetchError::Unauthorized);
    };
    let token = session.access_token.as_str();
    let mut conversations = Vec::new();
    let mut cursor = None;
    loop {
        let page = api
            .list_conversations(
                token,
                &ConversationListQuery {
                    limit: None,
                    cursor: cursor.take(),
                },
            )
            .await?;
        conversations.extend(page.conversations);
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }

    let mut lines = vec![format!(
        "History reset required: showing a snapshot up to event {}.",
        head.0
    )];
    for conversation in &conversations {
        lines.push(format!(
            "chat\t{}\t{}\t{}",
            conversation.id,
            conversation.peer.handle.escape_default(),
            conversation.last_sequence.0
        ));
        let page = api
            .history(
                token,
                conversation.id,
                &HistoryQuery {
                    before: None,
                    limit: Some(HISTORY_DEFAULT_LIMIT),
                },
            )
            .await?;
        let mut messages = page.messages;
        messages.sort_by_key(|message| message.sequence_number);
        for message in &messages {
            let (sender, text) = render_message_sender_and_body(message, session.user_id);
            lines.push(format!(
                "  #{}\t{}\t{}\t{}",
                message.sequence_number.0, message.created_at, sender, text
            ));
        }
    }
    Ok(lines)
}
