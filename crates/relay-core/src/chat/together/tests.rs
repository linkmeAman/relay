use super::*;
use crate::{
    NetworkChatApi,
    chat::local_drafts::tests::{App, conversation},
    chat_runtime::support::{Fake, stored},
};
use relay_domain::{EventSeq, SequenceNumber};
use relay_storage::{ConfirmedMessage, ContactState, ConversationRow, ReportedCursors};
use std::{path::Path, sync::Arc};

type Service = Arc<ChatService<NetworkChatApi, Fake>>;

async fn app(dir: &Path) -> (App, Service) {
    let app = App::offline(dir, &stored("first")).await;
    let service = app.open().await;
    set_chat(&service, None).await;
    (app, service)
}

async fn set_chat(service: &Service, contact_state: Option<ContactState>) {
    let chat = ConversationRow {
        peer_deleted: false,
        id: conversation(),
        peer_user_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
        peer_handle: "bob".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "2026-12-26T00:00:00Z".into(),
        reported: ReportedCursors::default(),
        created_at: None,
        contact_state,
    };
    let stored = service.store.run(move |s| s.upsert_conversation(&chat));
    stored.await.unwrap();
}

/// A message of the other person arrives.
async fn arrives(service: &Service, body: String) {
    let own = stored("").user_id;
    let arrived = service.store.run(move |s| {
        let n = s.cursor()?.0 + 1;
        let message = ConfirmedMessage {
            id: format!("00000000-0000-0000-0001-{n:012}").parse().unwrap(),
            conversation_id: conversation(),
            sender_id: "00000000-0000-0000-0000-000000000011".parse().unwrap(),
            client_message_id: format!("00000000-0000-0000-0002-{n:012}").parse().unwrap(),
            sequence_number: SequenceNumber(n),
            body: body.into_bytes(),
            created_at: "2026-12-26T00:00:00Z".into(),
            parked: false,
        };
        s.apply_batch(&[message], EventSeq(n), own).map(|_| ())
    });
    arrived.await.unwrap();
}

async fn queued(service: &Service) -> Vec<Card> {
    let pending = service.pending().await.unwrap();
    pending
        .iter()
        .map(|row| cards::parse(std::str::from_utf8(&row.body).unwrap()).unwrap())
        .collect()
}

fn later() -> i64 {
    unix_seconds().unwrap() + 3600
}

fn new(text: &str, shared: bool) -> NewReminder {
    NewReminder {
        text: text.into(),
        due_at: later(),
        offset_minutes: 330,
        conversation_id: shared.then(conversation),
        shared,
    }
}

async fn row(service: &Service, id: &str) -> Option<Reminder> {
    let rows = service.reminders().await.unwrap();
    rows.into_iter()
        .map(|row| row.reminder)
        .find(|reminder| reminder.id == id)
}

#[test]
fn new_ids_are_accepted_by_cards_and_differ() {
    let ids: std::collections::BTreeSet<_> = (0..500).map(|_| new_reminder_id()).collect();
    assert_eq!(ids.len(), 500);
    for id in ids {
        let card = Card::ReminderDone {
            id,
            text: "x".into(),
        };
        assert!(card.body().is_ok());
    }
}

#[tokio::test]
async fn a_shared_reminder_sends_one_card_and_one_done_card() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, service) = app(dir.path()).await;
    let private = service.add_reminder(new("only me", false)).await.unwrap();
    assert!(!private.unwrap().shared);
    assert!(queued(&service).await.is_empty());

    let added = service.add_reminder(new("  buy   milk ", true)).await;
    let added = added.unwrap().unwrap();
    assert_eq!(added.text, "buy milk");
    let card = Card::Reminder {
        id: added.id.clone(),
        text: added.text.clone(),
        due_at: added.due_at,
        offset_minutes: 330,
    };
    assert_eq!(queued(&service).await, std::slice::from_ref(&card));
    let rows = service.reminders().await.unwrap();
    let shared = rows.iter().find(|row| row.reminder.shared).unwrap();
    assert_eq!(shared.peer_handle.as_deref(), Some("bob"));

    for _ in 0..2 {
        service.finish_reminder(added.id.clone()).await.unwrap();
    }
    assert!(row(&service, &added.id).await.unwrap().done_at.is_some());
    let done = Card::ReminderDone {
        id: added.id.clone(),
        text: "buy milk".into(),
    };
    assert_eq!(queued(&service).await, [card, done]);
    let moved = service.move_reminder(added.id, later(), 0).await.unwrap();
    assert_eq!(moved, Err(ReminderRefused::Gone));
}

#[tokio::test]
async fn a_done_message_from_the_other_person_finishes_the_reminder_here() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, service) = app(dir.path()).await;
    let offer = new("call home", true);
    let id = "23456789ab".to_owned();
    for _ in 0..2 {
        let accepted = service.accept_reminder(id.clone(), offer.clone()).await;
        assert_eq!(accepted.unwrap(), Ok(()));
    }
    // Text that only looks like the card changes nothing.
    arrives(&service, format!("see [relay reminder-done 1 {id}]")).await;
    let other = Some("00000000-0000-0000-0000-000000000099".parse().unwrap());
    assert!(!service.refresh_reminders(None).await.unwrap());
    let done = Card::ReminderDone {
        id: id.clone(),
        text: "call home".into(),
    };
    arrives(&service, done.body().unwrap()).await;
    assert!(!service.refresh_reminders(other).await.unwrap());
    let here = Some(conversation());
    assert!(service.refresh_reminders(here).await.unwrap());
    assert!(!service.refresh_reminders(here).await.unwrap());
    assert!(row(&service, &id).await.unwrap().done_at.is_some());
    assert!(queued(&service).await.is_empty());

    // Finished here before the message was noticed: nobody is told twice.
    let mut added = new("water plants", true);
    let shared = service.add_reminder(added.clone()).await.unwrap().unwrap();
    let done = Card::ReminderDone {
        id: shared.id.clone(),
        text: shared.text,
    };
    arrives(&service, done.body().unwrap()).await;
    service.finish_reminder(shared.id.clone()).await.unwrap();
    assert!(row(&service, &shared.id).await.unwrap().done_at.is_some());
    assert_eq!(queued(&service).await.len(), 1);

    // Stored as the card shows it.
    added.text = " two \u{202e}  words ".into();
    let kept = service.accept_reminder("3456789abc".into(), added).await;
    assert_eq!(kept.unwrap(), Ok(()));
    assert_eq!(row(&service, "3456789abc").await.unwrap().text, "two words");

    // Added again after it was removed: the message is still there.
    service.delete_reminder(id.clone()).await.unwrap();
    assert!(row(&service, &id).await.is_none());
    let again = service.accept_reminder(id.clone(), offer).await.unwrap();
    assert_eq!(again, Ok(()));
    assert!(row(&service, &id).await.unwrap().done_at.is_some());
}

#[tokio::test]
async fn refused_reminders_leave_nothing_behind() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, service) = app(dir.path()).await;
    let past = NewReminder {
        due_at: 1,
        ..new("late", false)
    };
    let refused = service.add_reminder(past.clone()).await.unwrap();
    assert_eq!(refused, Err(ReminderRefused::TimePast));
    let refused = service.add_reminder(new("a\u{7}b", false)).await.unwrap();
    assert_eq!(refused, Err(ReminderRefused::Text));
    let empty = NewReminder {
        text: " ".into(),
        ..new("both", true)
    };
    let refused = service.accept_reminder("23456789ab".into(), empty).await;
    assert_eq!(refused.unwrap(), Err(ReminderRefused::Text));
    let late = NewReminder {
        conversation_id: Some(conversation()),
        ..past
    };
    let refused = service.accept_reminder("23456789ab".into(), late).await;
    assert_eq!(refused.unwrap(), Err(ReminderRefused::TimePast));

    let shared = service.add_reminder(new("both", true)).await.unwrap();
    let shared = shared.unwrap().id;
    for (due_at, offset) in [(7_258_118_400, 0), (later(), 1081), (later(), -1081)] {
        let moved = service.move_reminder(shared.clone(), due_at, offset).await;
        assert_eq!(moved, Err(CoreError::InvalidInput));
    }
    set_chat(
        &service,
        Some(ContactState {
            blocked_by_me: true,
            ended_by_me: false,
            can_block: true,
            can_report: true,
        }),
    )
    .await;
    let refused = service.add_reminder(new("blocked", true)).await.unwrap();
    assert_eq!(refused, Err(ReminderRefused::CannotShare));
    // Done stays possible, only nobody is told.
    service.finish_reminder(shared.clone()).await.unwrap();
    assert!(row(&service, &shared).await.unwrap().done_at.is_some());
    assert_eq!(queued(&service).await.len(), 1);

    for n in 0..100 {
        let added = service.add_reminder(new(&format!("{n}"), false)).await;
        assert!(added.unwrap().is_ok());
    }
    let refused = service.add_reminder(new("one more", false)).await.unwrap();
    assert_eq!(refused, Err(ReminderRefused::Full));
    assert_eq!(service.reminders().await.unwrap().len(), 101);
}
