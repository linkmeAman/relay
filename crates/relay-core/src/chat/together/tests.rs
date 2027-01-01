use super::*;
use crate::{
    NetworkChatApi,
    chat::local_drafts::tests::{App, conversation},
    chat_runtime::support::{Fake, stored},
};
use relay_domain::{EventSeq, SequenceNumber, UserId};
use relay_storage::{ConfirmedMessage, ContactState, ConversationRow, ReportedCursors};
use std::path::Path;

type Service = Arc<ChatService<NetworkChatApi, Fake>>;

#[tokio::test]
async fn guest_copies_to_two_accounts_and_clear_keeps_their_games() {
    let dir = tempfile::tempdir().unwrap();
    let guest = GuestGames::open(dir.path().to_path_buf(), [4; 32])
        .await
        .unwrap();
    assert!(!guest.take_recovery_notice());
    let row = Game {
        puzzle_id: "p-1-6".into(),
        cells: ".".repeat(36),
        active_ms: 10,
        hints: 1,
        solved_at: None,
        updated_at: 20,
    };
    let saved = row.clone();
    guest
        .games
        .lock()
        .await
        .as_ref()
        .unwrap()
        .store
        .run(move |s| s.save_game(&saved))
        .await
        .unwrap();
    let (_first_app, first) = app(dir.path()).await;
    let mut other = stored("second");
    other.user_id = "00000000-0000-0000-0000-000000000012".parse().unwrap();
    let second_app = App::offline(dir.path(), &other).await;
    let second = second_app.open().await;
    assert_eq!(
        guest
            .copy_to(&first, second_app.account.active_stamp().await.unwrap())
            .await,
        Err(CoreError::NotSignedIn)
    );
    assert_eq!(first.store.run(|s| s.game("p-1-6")).await.unwrap(), None);
    assert_eq!(
        guest
            .copy_summary(&first, _first_app.account.active_stamp().await.unwrap())
            .await
            .unwrap(),
        GuestCopySummary {
            solved: 0,
            started: 1,
            gains: true
        }
    );
    guest
        .copy_to(&first, _first_app.account.active_stamp().await.unwrap())
        .await
        .unwrap();
    assert!(
        !guest
            .copy_summary(&first, _first_app.account.active_stamp().await.unwrap())
            .await
            .unwrap()
            .gains
    );
    guest
        .copy_to(&first, _first_app.account.active_stamp().await.unwrap())
        .await
        .unwrap();
    assert_eq!(
        first.store.run(|s| s.game("p-1-6")).await.unwrap(),
        Some(row.clone())
    );
    assert_eq!(second.store.run(|s| s.game("p-1-6")).await.unwrap(), None);
    assert!(
        guest
            .copy_summary(&second, second_app.account.active_stamp().await.unwrap())
            .await
            .unwrap()
            .gains
    );
    guest
        .copy_to(&second, second_app.account.active_stamp().await.unwrap())
        .await
        .unwrap();
    guest.clear().await.unwrap();
    assert!(!dir.path().join("campfire-guest.db").exists());
    for account in [first, second] {
        assert_eq!(
            account.store.run(|s| s.game("p-1-6")).await.unwrap(),
            Some(row.clone())
        );
    }
}

#[tokio::test]
async fn guest_wrong_key_does_not_replace_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("campfire-guest.db");
    drop(
        GuestGames::open(dir.path().to_path_buf(), [4; 32])
            .await
            .unwrap(),
    );
    let before = std::fs::read(&path).unwrap();
    assert!(matches!(
        GuestGames::open(dir.path().to_path_buf(), [5; 32]).await,
        Err(CoreError::StorageUnreadable)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

/// That a damaged file ends in `Recovered` is tested in relay-storage (`tests/recovery.rs`).
#[tokio::test]
async fn guest_recovery_is_told_once_and_not_after_a_normal_opening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("campfire-guest.db");
    let (store, opened) = relay_storage::open_or_recover(&path, &[4; 32]).unwrap();
    assert_eq!(opened, relay_storage::OpenOutcome::Opened);
    let outcome = relay_storage::OpenOutcome::Recovered {
        pending_restored: 0,
        pending_lost: 0,
    };
    let guest = GuestGames::from_opened(path, store, outcome);
    assert!(guest.take_recovery_notice());
    assert!(!guest.take_recovery_notice());
    drop(guest);
    let reopened = GuestGames::open(dir.path().to_path_buf(), [4; 32])
        .await
        .unwrap();
    assert!(!reopened.take_recovery_notice());
}

#[tokio::test]
async fn dropped_operation_finishes_before_clear() {
    let dir = tempfile::tempdir().unwrap();
    let guest = Arc::new(
        GuestGames::open(dir.path().to_path_buf(), [4; 32])
            .await
            .unwrap(),
    );
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let task_guest = guest.clone();
    let task = tokio::spawn(async move {
        task_guest
            .run(move |games| async move {
                games
                    .as_ref()
                    .unwrap()
                    .store
                    .run(move |s| {
                        let _ = started_tx.send(());
                        release_rx.recv().unwrap();
                        s.save_game(&Game {
                            puzzle_id: "p-1-6".into(),
                            cells: ".".repeat(36),
                            active_ms: 0,
                            hints: 0,
                            solved_at: None,
                            updated_at: 1,
                        })
                    })
                    .await
            })
            .await
    });
    started_rx.await.unwrap();
    task.abort();
    let mut clearing = {
        let guest = guest.clone();
        tokio::spawn(async move { guest.clear().await })
    };
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut clearing)
            .await
            .is_err()
    );
    release_tx.send(()).unwrap();
    clearing.await.unwrap().unwrap();
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none());
    assert!(matches!(
        guest.solved_games(vec![]).await,
        Err(CoreError::InvalidState)
    ));
}

#[tokio::test]
async fn clear_closed_works_without_open_and_with_a_marker() {
    let dir = tempfile::tempdir().unwrap();
    GuestGames::clear_closed(dir.path().join("missing"))
        .await
        .unwrap();
    drop(
        GuestGames::open(dir.path().to_path_buf(), [4; 32])
            .await
            .unwrap(),
    );
    assert!(
        GuestGames::open(dir.path().to_path_buf(), [5; 32])
            .await
            .is_err()
    );
    std::fs::write(dir.path().join("campfire-guest.db.reset"), b"").unwrap();
    GuestGames::clear_closed(dir.path().to_path_buf())
        .await
        .unwrap();
    assert!(!dir.path().join("campfire-guest.db").exists());
    GuestGames::clear_closed(dir.path().to_path_buf())
        .await
        .unwrap();
}

#[tokio::test]
async fn copy_waiting_for_guest_stops_when_session_ends() {
    let dir = tempfile::tempdir().unwrap();
    let guest = Arc::new(
        GuestGames::open(dir.path().to_path_buf(), [4; 32])
            .await
            .unwrap(),
    );
    let (app, account) = app(dir.path()).await;
    let stamp = app.account.active_stamp().await.unwrap();
    let guard = guest.games.lock().await;
    guard
        .as_ref()
        .unwrap()
        .store
        .run(|s| {
            s.save_game(&Game {
                puzzle_id: "p-1-6".into(),
                cells: "x".repeat(36),
                active_ms: 1,
                hints: 0,
                solved_at: None,
                updated_at: 1,
            })
        })
        .await
        .unwrap();
    let task = {
        let guest = guest.clone();
        let account = account.clone();
        tokio::spawn(async move { guest.copy_to(&account, stamp).await })
    };
    tokio::task::yield_now().await;
    app.account.logout().await.unwrap();
    drop(guard);
    assert_eq!(task.await.unwrap(), Err(CoreError::NotSignedIn));
    assert!(
        account
            .store
            .run(|s| s.game_snapshot())
            .await
            .unwrap()
            .is_empty()
    );
    drop(account);
    drop(app);
    let path = dir
        .path()
        .join(format!("relay-{}.db", stored("first").user_id));
    let reopened = StoreHandle::open(path, [7; 32]).await.unwrap();
    assert!(
        reopened
            .run(|s| s.game_snapshot())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn dropped_copy_waiting_for_guest_does_not_hold_old_account_open() {
    let dir = tempfile::tempdir().unwrap();
    let guest = Arc::new(
        GuestGames::open(dir.path().to_path_buf(), [4; 32])
            .await
            .unwrap(),
    );
    let (app, account) = app(dir.path()).await;
    let stamp = app.account.active_stamp().await.unwrap();
    let guard = guest.games.lock().await;
    guard
        .as_ref()
        .unwrap()
        .store
        .run(|s| {
            s.save_game(&Game {
                puzzle_id: "p-1-6".into(),
                cells: "x".repeat(36),
                active_ms: 1,
                hints: 0,
                solved_at: None,
                updated_at: 1,
            })
        })
        .await
        .unwrap();
    {
        let copy = guest.copy_to(&account, stamp);
        tokio::pin!(copy);
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(50), &mut copy)
                .await
                .is_err()
        );
        app.account.logout().await.unwrap();
    }
    let old_service = Arc::downgrade(&account);
    app.chat.lock().await.clear();
    drop(account);
    assert!(old_service.upgrade().is_none());
    let path = dir
        .path()
        .join(format!("relay-{}.db", stored("first").user_id));
    let reopened = StoreHandle::open(path, [7; 32]).await.unwrap();
    drop(guard);
    guest.solved_games(vec![]).await.unwrap();
    assert!(
        reopened
            .run(|s| s.game_snapshot())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn failed_clear_closes_object() {
    let dir = tempfile::tempdir().unwrap();
    let guest = GuestGames::open(dir.path().to_path_buf(), [4; 32])
        .await
        .unwrap();
    std::fs::create_dir(dir.path().join("campfire-guest.db.reset")).unwrap();
    assert!(guest.clear().await.is_err());
    assert!(matches!(
        guest.solved_games(vec![]).await,
        Err(CoreError::InvalidState)
    ));
}

#[tokio::test]
async fn interrupted_clear_finishes_on_next_open() {
    let dir = tempfile::tempdir().unwrap();
    let guest = GuestGames::open(dir.path().to_path_buf(), [4; 32])
        .await
        .unwrap();
    let obstruction = dir.path().join("campfire-guest.db.corrupt");
    std::fs::create_dir(&obstruction).unwrap();
    assert!(guest.clear().await.is_err());
    assert!(matches!(
        guest.solved_games(vec![]).await,
        Err(CoreError::InvalidState)
    ));
    assert!(dir.path().join("campfire-guest.db.reset").exists());
    std::fs::remove_dir(obstruction).unwrap();
    let reopened = GuestGames::open(dir.path().to_path_buf(), [5; 32])
        .await
        .unwrap();
    assert!(reopened.solved_games(vec![]).await.unwrap().is_empty());
    assert!(!dir.path().join("campfire-guest.db.reset").exists());
}

#[tokio::test]
async fn account_reset_and_sign_out_leave_guest_games() {
    let dir = tempfile::tempdir().unwrap();
    let guest = GuestGames::open(dir.path().to_path_buf(), [4; 32])
        .await
        .unwrap();
    let row = Game {
        puzzle_id: "p-1-6".into(),
        cells: format!("x{}", ".".repeat(35)),
        active_ms: 1,
        hints: 0,
        solved_at: None,
        updated_at: 1,
    };
    let saved = row.clone();
    guest
        .games
        .lock()
        .await
        .as_ref()
        .unwrap()
        .store
        .run(move |s| s.save_game(&saved))
        .await
        .unwrap();
    let (app, account) = app(dir.path()).await;
    guest
        .copy_to(&account, app.account.active_stamp().await.unwrap())
        .await
        .unwrap();
    app.account.logout().await.unwrap();
    drop(account);
    drop(app);
    let path = dir
        .path()
        .join(format!("relay-{}.db", stored("first").user_id));
    std::fs::write(path.with_extension("db.reset"), b"").unwrap();
    let (reset, _) = relay_storage::open_or_recover(&path, &[7; 32]).unwrap();
    assert!(reset.game_snapshot().unwrap().is_empty());
    drop(reset);
    assert_eq!(
        guest
            .games
            .lock()
            .await
            .as_ref()
            .unwrap()
            .store
            .run(|s| s.game("p-1-6"))
            .await
            .unwrap(),
        Some(row)
    );
}

async fn app(dir: &Path) -> (App, Service) {
    let app = App::offline(dir, &stored("first")).await;
    let service = app.open().await;
    set_chat(&service, None).await;
    (app, service)
}

async fn set_chat(service: &Service, contact_state: Option<ContactState>) {
    set_chat_id(service, conversation(), contact_state, false).await;
}

async fn set_chat_id(
    service: &Service,
    id: ConversationId,
    contact_state: Option<ContactState>,
    peer_deleted: bool,
) {
    let chat = ConversationRow {
        peer_deleted,
        id,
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
    let peer: UserId = "00000000-0000-0000-0000-000000000011".parse().unwrap();
    arrives_as(service, conversation(), peer, body).await;
}

async fn arrives_as(service: &Service, chat: ConversationId, sender_id: UserId, body: String) {
    let own = stored("").user_id;
    let arrived = service.store.run(move |s| {
        let n = s.cursor()?.0 + 1;
        let message = ConfirmedMessage {
            id: format!("00000000-0000-0000-0001-{n:012}").parse().unwrap(),
            conversation_id: chat,
            sender_id,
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
async fn a_game_is_kept_helped_solved_and_then_final() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, service) = app(dir.path()).await;
    let id: PuzzleId = "d-2026-12-31".parse().unwrap();
    let start = service.game(id).await.unwrap();
    let cells = start.puzzle.areas.len();
    assert_eq!(
        (start.cells.as_str(), start.active_ms),
        (".".repeat(cells).as_str(), 0)
    );
    assert_eq!(service.game_card(id).await, Err(CoreError::InvalidInput));

    // Two fires side by side break the rules, and a hint takes a wrong one away.
    let board = format!("ff{}", ".".repeat(cells - 2));
    let wrong = service.save_game(id, board, 5_000).await.unwrap();
    assert_eq!(wrong.conflicts, [0, 1]);
    let hinted = service.hint_game(id, 4_000).await.unwrap();
    assert_eq!((hinted.hints, hinted.active_ms), (1, 5_000));
    assert_eq!(hinted.cells.matches('f').count(), 1);
    for bad in ["f", &"g".repeat(cells)] {
        let saved = service.save_game(id, bad.into(), 9_000).await;
        assert_eq!(saved, Err(CoreError::InvalidInput));
    }

    let mut game = hinted;
    while game.solved_at.is_none() {
        assert!(game.hints < 20);
        game = service.hint_game(id, 222_900).await.unwrap();
    }
    assert!(game.conflicts.is_empty());
    let after = service.save_game(id, ".".repeat(cells), 900_000).await;
    assert_eq!(after.unwrap(), game);
    assert_eq!(service.hint_game(id, 900_000).await.unwrap(), game);
    assert_eq!(service.game(id).await.unwrap(), game);

    let body = service.game_card(id).await.unwrap();
    let card = Card::Campfire {
        puzzle: id,
        seconds: 222,
        hints: game.hints,
    };
    assert_eq!(cards::parse(&body), Some(card));
    let day = |id: &str| id.parse::<PuzzleId>().unwrap();
    let days = service.solved_days(day("d-2026-12-01"), id).await.unwrap();
    assert_eq!(days, [id]);
    let practice = day("p-48213-7");
    let solved = service.solved_games(vec![practice, id]).await.unwrap();
    assert_eq!(solved, [id]);
}

#[tokio::test]
async fn games_need_only_a_store_and_clock_for_every_night() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("games.db"), [3; 32])
        .await
        .unwrap();
    let games = CampfireGames::new(store, || Ok(12345));
    let ids = [
        "d-2027-01-01",
        "d-2027-01-02",
        "d-2027-01-03",
        "d-2027-01-07",
    ]
    .map(|id| id.parse::<PuzzleId>().unwrap());

    for (index, id) in ids.iter().copied().enumerate() {
        let start = games.game(id).await.unwrap();
        assert!(matches!(
            (&start.puzzle.night, index),
            (campfire::Night::Smoke(_), 0)
                | (campfire::Night::Wind(_), 1)
                | (campfire::Night::Clear, 2)
                | (campfire::Night::Rain(_), 3)
        ));
        let board = format!("x{}", ".".repeat(start.cells.len() - 1));
        let saved = games.save_game(id, board.clone(), 1000).await.unwrap();
        assert_eq!(saved.cells, board);
        assert_eq!(games.game(id).await.unwrap(), saved);
        let mut game = saved;
        while game.solved_at.is_none() {
            assert!(game.hints < 20);
            game = games.hint_game(id, 2000).await.unwrap();
        }
        assert_eq!(game.solved_at, Some(12345));
        assert_eq!(games.game(id).await.unwrap(), game);
        assert_eq!(games.hint_game(id, 3000).await.unwrap(), game);
    }
    assert_eq!(games.solved_days(ids[0], ids[3]).await.unwrap(), ids);
    assert_eq!(games.solved_games(ids.to_vec()).await.unwrap(), ids);
}

#[tokio::test]
async fn playing_after_copy_keeps_the_later_timestamp() {
    let dir = tempfile::tempdir().unwrap();
    let store = StoreHandle::open(dir.path().join("games.db"), [3; 32])
        .await
        .unwrap();
    let id: PuzzleId = "p-1-6".parse().unwrap();
    let copied = Game {
        puzzle_id: id.to_string(),
        cells: "x".repeat(36),
        active_ms: 1,
        hints: 0,
        solved_at: None,
        updated_at: 500,
    };
    let seeded = copied.clone();
    store.run(move |s| s.save_game(&seeded)).await.unwrap();
    let games = CampfireGames::new(store.clone(), || Ok(100));
    games
        .save_game(id, format!("f{}", ".".repeat(35)), 2)
        .await
        .unwrap();
    let after = store.run(|s| s.game("p-1-6")).await.unwrap().unwrap();
    assert_eq!(after.updated_at, 500);
    store.run(move |s| s.merge_games(&[copied])).await.unwrap();
    assert_eq!(store.run(|s| s.game("p-1-6")).await.unwrap(), Some(after));
}

/// The database accepts any time, and a recovery copies the rows as they are.
#[tokio::test]
async fn a_stored_time_over_the_limit_never_stops_a_game() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, service) = app(dir.path()).await;
    let ids = ["p-1-6", "p-2-6"].map(|id| id.parse::<PuzzleId>().unwrap());
    for id in ids {
        let game = Game {
            puzzle_id: id.to_string(),
            cells: ".".repeat(36),
            active_ms: i64::MAX,
            hints: 0,
            solved_at: None,
            updated_at: 1_798_700_000,
        };
        let write = service.store.run(move |s| s.save_game(&game)).await;
        write.unwrap();
    }

    // The first action is a move in one puzzle and a hint in the other.
    let hinted = service.hint_game(ids[1], 2_000).await.unwrap();
    assert_eq!((hinted.hints, hinted.active_ms), (1, LONGEST_GAME));
    let board = ".".repeat(36);
    let saved = service.save_game(ids[0], board, 1_000).await.unwrap();
    assert_eq!(saved.active_ms, LONGEST_GAME);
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

#[tokio::test]
async fn fireside_picks_support_crossing_waiting_and_repeated_answers() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, service) = app(dir.path()).await;
    let day: Day = "2026-12-31".parse().unwrap();
    assert_eq!(question_today(day), ("quiz", "puzzle"));

    let own = stored("").user_id;
    let other_chat: ConversationId = "00000000-0000-0000-0000-000000000099".parse().unwrap();
    set_chat_id(&service, other_chat, None, false).await;

    // Peer sends plain text containing our words and then sends their real pick card first
    // (crossing answer before we pick).
    arrives(&service, "I choose quiz.".into()).await;
    assert_eq!(
        service.picks(conversation(), day).await.unwrap(),
        (None, None)
    );

    let peer_first = Card::Pick {
        day,
        choice: Choice::First,
    }
    .body()
    .unwrap();
    arrives(&service, peer_first.clone()).await;
    // Another person's body with our exact card words counts only as theirs, not mine.
    assert_eq!(
        service.picks(conversation(), day).await.unwrap(),
        (None, Some(Choice::First))
    );
    // Repeated peer answer: first counts.
    let peer_second = Card::Pick {
        day,
        choice: Choice::Second,
    }
    .body()
    .unwrap();
    arrives(&service, peer_second).await;
    assert_eq!(
        service.picks(conversation(), day).await.unwrap(),
        (None, Some(Choice::First))
    );

    // Concurrent quick taps send only one card, which counts while waiting to be sent.
    let (a, b) = tokio::join!(
        service.pick_send(conversation(), day, Choice::Second),
        service.pick_send(conversation(), day, Choice::First)
    );
    let results = [a.unwrap(), b.unwrap()];
    assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1);
    assert_eq!(
        results
            .iter()
            .filter(|r| **r == Err(PickRefused::AlreadyAnswered))
            .count(),
        1
    );
    let sent_choice = if results[0].is_ok() {
        Choice::Second
    } else {
        Choice::First
    };
    assert_eq!(queued(&service).await.len(), 1);
    assert_eq!(
        service.picks(conversation(), day).await.unwrap(),
        (Some(sent_choice), Some(Choice::First))
    );
    // A second sequential call is also refused.
    assert_eq!(
        service
            .pick_send(conversation(), day, Choice::First)
            .await
            .unwrap(),
        Err(PickRefused::AlreadyAnswered)
    );

    // Another chat on the same day is independent; repeated confirmed own answer keeps first.
    assert_eq!(service.picks(other_chat, day).await.unwrap(), (None, None));
    arrives_as(&service, other_chat, own, peer_first).await;
    arrives_as(
        &service,
        other_chat,
        own,
        Card::Pick {
            day,
            choice: Choice::Second,
        }
        .body()
        .unwrap(),
    )
    .await;
    assert_eq!(
        service.picks(other_chat, day).await.unwrap(),
        (Some(Choice::First), None)
    );

    // Crossing the other way: my waiting answer exists before theirs arrives.
    let first_day: Day = "2026-01-01".parse().unwrap();
    assert!(
        service
            .pick_send(other_chat, first_day, Choice::Second)
            .await
            .unwrap()
            .is_ok()
    );
    assert_eq!(
        service.picks(other_chat, first_day).await.unwrap(),
        (Some(Choice::Second), None)
    );
    let peer: UserId = "00000000-0000-0000-0000-000000000011".parse().unwrap();
    arrives_as(
        &service,
        other_chat,
        peer,
        Card::Pick {
            day: first_day,
            choice: Choice::First,
        }
        .body()
        .unwrap(),
    )
    .await;
    assert_eq!(
        service.picks(other_chat, first_day).await.unwrap(),
        (Some(Choice::Second), Some(Choice::First))
    );

    // Another day in the first chat is still open, unless the chat is blocked or ended.
    let next_day: Day = "2027-01-01".parse().unwrap();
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
    assert_eq!(
        service
            .pick_send(conversation(), next_day, Choice::First)
            .await
            .unwrap(),
        Err(PickRefused::CannotShare)
    );
    set_chat(
        &service,
        Some(ContactState {
            blocked_by_me: false,
            ended_by_me: true,
            can_block: false,
            can_report: false,
        }),
    )
    .await;
    assert_eq!(
        service
            .pick_send(conversation(), next_day, Choice::First)
            .await
            .unwrap(),
        Err(PickRefused::CannotShare)
    );
    set_chat_id(&service, other_chat, None, true).await;
    assert_eq!(
        service
            .pick_send(other_chat, next_day, Choice::First)
            .await
            .unwrap(),
        Err(PickRefused::CannotShare)
    );
    assert_eq!(queued(&service).await.len(), 2);
}

#[tokio::test]
async fn game_state_reports_night_broken_for_rain_and_smoke() {
    let dir = tempfile::tempdir().unwrap();
    let (_app, service) = app(dir.path()).await;

    // 2027-01-07 is a 7x7 rain night with wet square 1.
    let rain_id: PuzzleId = "d-2027-01-07".parse().unwrap();
    let start = service.game(rain_id).await.unwrap();
    assert!(!start.night_broken);
    let cells = start.puzzle.areas.len();
    let mut wet_board = vec![b'.'; cells];
    wet_board[1] = b'f';
    let wet = service
        .save_game(rain_id, String::from_utf8(wet_board).unwrap(), 1_000)
        .await
        .unwrap();
    assert!(wet.night_broken);
    assert_eq!(wet.conflicts, [1]);

    // 2027-01-02 is a 7x7 rising-wind night: (0, 3) = 3 and (3, 0) = 21 share a rising line.
    let wind_id: PuzzleId = "d-2027-01-02".parse().unwrap();
    let wind_cells = service.game(wind_id).await.unwrap().puzzle.areas.len();
    let mut wind_ok = vec![b'.'; wind_cells];
    wind_ok[2] = b'f';
    wind_ok[21] = b'f';
    let ok = service
        .save_game(wind_id, String::from_utf8(wind_ok).unwrap(), 1_000)
        .await
        .unwrap();
    assert!(!ok.night_broken);
    assert!(ok.conflicts.is_empty());

    let mut wind_hit = vec![b'.'; wind_cells];
    wind_hit[3] = b'f';
    wind_hit[21] = b'f';
    let hit = service
        .save_game(wind_id, String::from_utf8(wind_hit).unwrap(), 2_000)
        .await
        .unwrap();
    assert!(hit.night_broken);
    assert_eq!(hit.conflicts, [3, 21]);

    // 2027-01-01 is a 7x7 smoke night with smoking squares 25 (row 3) and 40 (row 5).
    // Placing one fire in column 0 of every row leaves both smoke squares without a nearby fire.
    let smoke_id: PuzzleId = "d-2027-01-01".parse().unwrap();
    let size = usize::from(service.game(smoke_id).await.unwrap().puzzle.size);
    let mut row_fires = vec![b'.'; size * size];
    for row in 0..size {
        row_fires[row * size] = b'f';
    }
    let broken = service
        .save_game(smoke_id, String::from_utf8(row_fires).unwrap(), 1_000)
        .await
        .unwrap();
    assert!(broken.night_broken);
}
