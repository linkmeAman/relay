#![allow(clippy::unwrap_used)]
//! Puzzle progress and reminders in the encrypted database of the user.

use relay_domain::{ClientMessageId, ConversationId, EventSeq, SequenceNumber, SessionId, UserId};
use relay_storage::{
    BodyMatch, ConfirmedMessage, ContactState, ConversationRow, DeletedAuthor, Draft, DraftSaved,
    Game, MAX_OPEN_REMINDERS, PendingSend, PendingStatus, PickQueued, Reminder, ReminderAdded,
    ReportedCursors, Snapshot, Store,
};
use std::path::PathBuf;
use std::sync::{Arc, Barrier};
use std::thread;

const KEY: [u8; 32] = [51; 32];
const NOW: i64 = 1_798_700_000;

#[test]
fn body_match_debug_does_not_reveal_the_answer() {
    let first = format!("{:?}", BodyMatch::First);
    let second = format!("{:?}", BodyMatch::Second);
    assert_eq!(first, second);
    assert!(!first.to_lowercase().contains("first"));
    assert!(!first.to_lowercase().contains("second"));
}

fn id(n: u64) -> String {
    format!("00000000-0000-0000-0000-{n:012x}")
}
fn chat(n: u64) -> ConversationId {
    id(0xc00 + n).parse().unwrap()
}
fn new_store() -> (tempfile::TempDir, PathBuf, Store) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let store = Store::open(&path, &KEY).unwrap();
    for n in 1..=2 {
        store.upsert_conversation(&conversation(n)).unwrap();
    }
    (dir, path, store)
}
fn conversation(n: u64) -> ConversationRow {
    ConversationRow {
        peer_deleted: false,
        id: chat(n),
        peer_user_id: id(0xb00 + n).parse().unwrap(),
        peer_handle: "bob".into(),
        last_sequence: SequenceNumber(0),
        last_activity: "2026-12-25T00:00:00Z".into(),
        created_at: None,
        reported: ReportedCursors::default(),
        contact_state: None,
    }
}
fn game(puzzle_id: &str, solved_at: Option<i64>) -> Game {
    Game {
        puzzle_id: puzzle_id.into(),
        cells: "..xf".repeat(9),
        active_ms: 84_500,
        hints: 0,
        solved_at,
        updated_at: NOW,
    }
}

#[test]
fn guest_merge_conflicts_repeat_and_rollback() {
    for (account_solve, guest_solve, account_time, guest_time, guest_wins) in [
        (None, Some(30), 10, 20, true),
        (Some(30), None, 10, 20, false),
        (Some(30), Some(20), 10, 20, true),
        (Some(20), Some(30), 10, 20, false),
        (Some(20), Some(20), 10, 20, false),
        (None, None, 10, 20, true),
        (None, None, 20, 10, false),
        (None, None, 20, 20, false),
    ] {
        let (_dir, _, mut account) = new_store();
        let (_dir2, _, guest_store) = new_store();
        let mut a = game("p-1-6", account_solve);
        a.updated_at = account_time;
        a.active_ms = 10;
        a.hints = 2;
        let mut g = game("p-1-6", guest_solve);
        g.cells = "x".repeat(36);
        g.updated_at = guest_time;
        g.active_ms = 20;
        g.hints = 3;
        account.save_game(&a).unwrap();
        guest_store.save_game(&g).unwrap();
        let snapshot = guest_store.game_snapshot().unwrap();
        assert!(account.games_would_change(&snapshot).unwrap());
        account.merge_games(&snapshot).unwrap();
        let mut expected = if guest_wins { g } else { a };
        expected.hints = 3;
        expected.updated_at = account_time.max(guest_time);
        assert_eq!(account.game("p-1-6").unwrap(), Some(expected.clone()));
        assert!(!account.games_would_change(&snapshot).unwrap());
        account.merge_games(&snapshot).unwrap();
        assert_eq!(account.game("p-1-6").unwrap(), Some(expected));
        let before = account.game_snapshot().unwrap();
        let mut bad = game("p-3-6", None);
        bad.cells = "bad".into();
        assert!(account.merge_games(&[game("p-2-6", None), bad]).is_err());
        assert_eq!(account.game_snapshot().unwrap(), before);
        assert_eq!(guest_store.game_snapshot().unwrap(), snapshot);
    }
}
#[test]
fn guest_empty_boards_bring_nothing() {
    let (_dir, _, mut account) = new_store();
    let mut empty = game("p-1-6", None);
    empty.cells = ".".repeat(36);
    empty.updated_at = 100;
    assert!(!account.games_would_change(&[empty.clone()]).unwrap());
    account.merge_games(&[empty.clone()]).unwrap();
    assert!(account.game("p-1-6").unwrap().is_none());
    account.save_game(&empty).unwrap();
    let mut marked = empty.clone();
    marked.cells = "x".repeat(36);
    marked.updated_at = 1;
    assert!(account.games_would_change(&[marked.clone()]).unwrap());
    account.merge_games(&[marked]).unwrap();
    let kept = account.game("p-1-6").unwrap().unwrap();
    assert_eq!(kept.cells, "x".repeat(36));
    assert!(!account.games_would_change(&[empty.clone()]).unwrap());
    account.merge_games(&[empty]).unwrap();
    assert_eq!(account.game("p-1-6").unwrap(), Some(kept));
}
#[test]
fn a_later_change_time_alone_is_kept_but_is_no_gain() {
    for solved_at in [None, Some(50)] {
        let (_dir, _, mut account) = new_store();
        let mut mine = game("p-1-6", solved_at);
        mine.updated_at = 100;
        account.save_game(&mine).unwrap();
        let later = Game {
            updated_at: 200,
            ..mine.clone()
        };
        // The second copy changes nothing, and an earlier time never wins.
        for copied in [&later, &later, &mine] {
            let copied = std::slice::from_ref(copied);
            assert!(!account.games_would_change(copied).unwrap());
            account.merge_games(copied).unwrap();
            assert_eq!(account.game("p-1-6").unwrap(), Some(later.clone()));
        }
    }
}
#[test]
fn guest_hint_on_an_empty_board_never_replaces_marks() {
    let (_dir, _, mut account) = new_store();
    let marked = game("p-1-6", None);
    account.save_game(&marked).unwrap();
    let mut hinted = game("p-1-6", None);
    hinted.cells = ".".repeat(36);
    hinted.hints = 1;
    hinted.updated_at += 10;
    account.merge_games(&[hinted.clone()]).unwrap();
    let expected = Game {
        hints: 1,
        updated_at: hinted.updated_at,
        ..marked
    };
    assert_eq!(account.game("p-1-6").unwrap(), Some(expected));
}

/// A reminder of the user alone; `n` below 900 gives a valid id.
fn reminder(n: usize, due_at: i64) -> Reminder {
    let digit = |n: usize| char::from(b"23456789abcdefghjkmnpqrstuvwxyz"[n % 31]);
    Reminder {
        id: format!("aaaaaaaa{}{}", digit(n / 31), digit(n)),
        text: "Buy milk".into(),
        due_at,
        offset_minutes: 330,
        conversation_id: None,
        shared: false,
        done_at: None,
        created_at: NOW,
    }
}
fn shared(n: usize, due_at: i64) -> Reminder {
    Reminder {
        conversation_id: Some(chat(1)),
        shared: true,
        ..reminder(n, due_at)
    }
}

#[test]
fn a_game_is_saved_until_it_is_solved_and_survives_a_restart() {
    let (_dir, path, store) = new_store();
    assert_eq!(store.game("p-48213-7").unwrap(), None);
    let mut played = Game {
        cells: ".".repeat(49),
        ..game("p-48213-7", None)
    };
    assert!(store.save_game(&played).unwrap());
    played.cells = "f".repeat(49);
    played.active_ms += 1_000;
    played.hints = 255;
    played.solved_at = Some(NOW + 5);
    played.updated_at = NOW + 5;
    assert!(store.save_game(&played).unwrap());
    // A save that was already on its way can't reopen or change it.
    for late in [
        Game {
            solved_at: None,
            ..played.clone()
        },
        Game {
            active_ms: 1,
            ..played.clone()
        },
    ] {
        assert!(!store.save_game(&late).unwrap());
    }
    drop(store);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.game("p-48213-7").unwrap(), Some(played));
    assert_eq!(store.game("p-48213-6").unwrap(), None);
}

#[test]
fn solved_games_and_days_leave_out_the_rest() {
    let (_dir, _path, store) = new_store();
    let solved = [
        game("d-2026-12-31", Some(NOW)),
        game("d-2027-01-01", Some(NOW)),
        game("p-1-6", Some(NOW)),
        game("d-2026-12-27", Some(NOW)),
    ];
    for game in solved.iter().chain([&game("d-2026-12-30", None)]) {
        assert!(store.save_game(game).unwrap());
    }
    let ids = ["p-1-6", "d-2026-12-30", "d-2026-12-29", "d-2026-12-31"].map(String::from);
    assert_eq!(
        store.solved_games(&ids).unwrap(),
        [solved[2].clone(), solved[0].clone()]
    );
    assert_eq!(store.solved_games(&[]).unwrap(), []);
    let days = |from, to| store.solved_days(from, to).unwrap();
    assert_eq!(
        days("d-2026-12-27", "d-2027-01-01"),
        ["d-2026-12-27", "d-2026-12-31", "d-2027-01-01"]
    );
    assert_eq!(days("d-2026-12-28", "d-2026-12-31"), ["d-2026-12-31"]);
    assert_eq!(days("d-2026-12-28", "d-2026-12-30"), [""; 0]);
    // A wrong upper end doesn't let practice puzzles in.
    assert_eq!(days("d-2026-12-31", "z"), ["d-2026-12-31", "d-2027-01-01"]);
}

#[test]
fn games_out_of_range_are_refused() {
    let (_dir, _path, store) = new_store();
    let good = game("d-2026-12-31", None);
    for puzzle_id in [
        "",
        "d-2026-12-3",
        "d-2026-12-311",
        "x-2026-12-31",
        "p-0-6",
        "p-1-5",
        "p-1-9",
        "p--6",
        "p-1a-6",
        "p-1-1-6",
        "p-100000000-6",
        "p-1-6\0",
    ] {
        let bad = game(puzzle_id, None);
        assert!(store.save_game(&bad).is_err(), "{puzzle_id:?}");
        assert_eq!(store.game(puzzle_id).unwrap(), None);
    }
    for bad in [
        Game {
            cells: ".".repeat(35),
            ..good.clone()
        },
        Game {
            cells: format!("{}F", ".".repeat(35)),
            ..good.clone()
        },
        Game {
            cells: format!("{}\0", ".".repeat(36)),
            ..good.clone()
        },
        Game {
            cells: format!("{}\0", ".".repeat(35)),
            ..good.clone()
        },
        Game {
            active_ms: -1,
            ..good.clone()
        },
        Game {
            solved_at: Some(-1),
            ..good.clone()
        },
        // Milliseconds.
        Game {
            updated_at: NOW * 1_000,
            ..good.clone()
        },
    ] {
        assert!(store.save_game(&bad).is_err(), "{bad:?}");
    }
    assert_eq!(store.game(&good.puzzle_id).unwrap(), None);
    for (puzzle_id, cells) in [("p-1-6", 36), ("p-99999999-8", 64), ("d-2026-12-31", 49)] {
        let good = Game {
            cells: "f".repeat(cells),
            active_ms: 0,
            ..game(puzzle_id, None)
        };
        assert!(store.save_game(&good).unwrap(), "{puzzle_id}");
    }
}

#[test]
fn a_reminder_is_added_moved_finished_and_deleted_once() {
    let (_dir, path, mut store) = new_store();
    let mut late = shared(1, NOW + 200);
    let soon = reminder(2, NOW + 100);
    for reminder in [&late, &soon] {
        assert_eq!(
            store.add_reminder(reminder, None).unwrap(),
            ReminderAdded::Stored
        );
    }
    let changed = Reminder {
        text: "other".into(),
        ..late.clone()
    };
    assert_eq!(
        store.add_reminder(&changed, None).unwrap(),
        ReminderAdded::Existing
    );
    assert_eq!(store.reminders().unwrap(), [soon.clone(), late.clone()]);

    assert!(store.move_reminder(&late.id, NOW + 50, -60).unwrap());
    (late.due_at, late.offset_minutes) = (NOW + 50, -60);
    assert_eq!(store.reminders().unwrap(), [late.clone(), soon.clone()]);
    assert_eq!(store.open_shared_reminders().unwrap(), [late.clone()]);

    assert!(store.finish_reminder(&late.id, NOW + 60, None).unwrap());
    assert!(!store.finish_reminder(&late.id, NOW + 70, None).unwrap());
    assert!(!store.move_reminder(&late.id, NOW + 80, 0).unwrap());
    late.done_at = Some(NOW + 60);
    assert_eq!(
        store.add_reminder(&changed, None).unwrap(),
        ReminderAdded::Existing
    );
    drop(store);
    let store = Store::open(&path, &KEY).unwrap();
    assert_eq!(store.reminder(&late.id).unwrap(), Some(late.clone()));
    assert_eq!(store.reminders().unwrap(), [soon.clone(), late.clone()]);
    assert_eq!(store.open_shared_reminders().unwrap(), []);

    assert_eq!(store.prune_reminders(NOW + 60).unwrap(), 0);
    assert_eq!(store.prune_reminders(NOW + 61).unwrap(), 1);
    assert_eq!(store.reminders().unwrap(), std::slice::from_ref(&soon));
    assert!(store.delete_reminder(&soon.id).unwrap());
    assert!(!store.delete_reminder(&soon.id).unwrap());
    assert!(!store.finish_reminder(&soon.id, NOW, None).unwrap());
    assert!(!store.move_reminder(&soon.id, NOW, 0).unwrap());
    assert_eq!(store.reminder(&soon.id).unwrap(), None);
}

#[test]
fn only_a_hundred_reminders_can_be_open() {
    let (_dir, _path, mut store) = new_store();
    for n in 0..100 {
        assert_eq!(
            store.add_reminder(&reminder(n, NOW), None).unwrap(),
            ReminderAdded::Stored
        );
    }
    let next = reminder(100, NOW);
    assert_eq!(
        store.add_reminder(&next, None).unwrap(),
        ReminderAdded::Full
    );
    assert_eq!(store.reminder(&next.id).unwrap(), None);
    // A card that was already added stays "added", also when the list is full.
    assert_eq!(
        store.add_reminder(&reminder(5, NOW), None).unwrap(),
        ReminderAdded::Existing
    );
    assert!(
        store
            .finish_reminder(&reminder(0, NOW).id, NOW, None)
            .unwrap()
    );
    assert_eq!(
        store.add_reminder(&next, None).unwrap(),
        ReminderAdded::Stored
    );
    assert_eq!(
        store.add_reminder(&reminder(101, NOW), None).unwrap(),
        ReminderAdded::Full
    );
    assert_eq!(MAX_OPEN_REMINDERS, 100);
}

#[test]
fn reminders_out_of_range_are_refused() {
    let (_dir, _path, mut store) = new_store();
    let good = reminder(1, NOW);
    let with_id = |id: &str| Reminder {
        id: id.into(),
        ..good.clone()
    };
    let with_text = |text: String| Reminder {
        text,
        ..good.clone()
    };
    for bad in [
        with_id("aaaaaaaaa"),
        with_id("aaaaaaaaaaa"),
        with_id("aaaaaaaaa0"),
        with_id("aaaaaaaaaa\0"),
        with_id("aaaaaaaaa\0"),
        with_id("aaaaaaaaal"),
        with_id("Aaaaaaaaaa"),
        with_text(String::new()),
        with_text("a".repeat(201)),
        with_text("a\0".into()),
        Reminder {
            due_at: -1,
            ..good.clone()
        },
        Reminder {
            due_at: NOW * 1_000,
            ..good.clone()
        },
        Reminder {
            offset_minutes: 1_081,
            ..good.clone()
        },
        Reminder {
            offset_minutes: -1_081,
            ..good.clone()
        },
        // Shared with nobody.
        Reminder {
            shared: true,
            ..good.clone()
        },
    ] {
        assert!(store.add_reminder(&bad, None).is_err(), "{bad:?}");
    }
    assert_eq!(store.reminders().unwrap(), []);
    // The longest text: 200 characters of four bytes.
    let longest = with_text("\u{1f525}".repeat(200));
    assert_eq!(
        store.add_reminder(&longest, None).unwrap(),
        ReminderAdded::Stored
    );
    assert!(store.move_reminder(&good.id, NOW, 1_081).is_err());
    assert!(store.finish_reminder(&good.id, NOW * 1_000, None).is_err());
    assert_eq!(store.reminders().unwrap(), [longest]);
}

#[test]
fn debug_output_has_no_reminder_text() {
    let secret = Reminder {
        text: "surprise party".into(),
        ..shared(1, NOW)
    };
    let shown = format!("{secret:?}");
    assert!(shown.contains(&secret.id));
    assert!(!shown.contains("surprise") && !shown.contains("party"));
}

fn message(chat_number: u64, sequence: u64, body: &[u8]) -> ConfirmedMessage {
    let n = chat_number * 1_000 + sequence;
    ConfirmedMessage {
        id: id(0x10_0000 + n).parse().unwrap(),
        conversation_id: chat(chat_number),
        sender_id: id(0xa).parse().unwrap(),
        client_message_id: id(0x20_0000 + n).parse().unwrap(),
        sequence_number: SequenceNumber(sequence),
        body: body.to_vec(),
        created_at: "2026-12-31T10:00:00Z".into(),
        parked: false,
    }
}

fn add(store: &mut Store, message: ConfirmedMessage) {
    store.upsert_confirmed(&message, message.sender_id).unwrap();
}

fn pending(n: u64, body: &str) -> PendingSend {
    PendingSend {
        client_message_id: id(n).parse::<ClientMessageId>().unwrap(),
        conversation_id: chat(1),
        body: body.as_bytes().to_vec(),
        created_at: "2026-12-31T10:00:00Z".into(),
        attempts: 0,
        last_error: None,
        status: PendingStatus::Pending,
    }
}

#[test]
fn only_a_confirmed_message_of_this_chat_with_exactly_the_text_counts() {
    let (_dir, _path, mut store) = new_store();
    let done = "Done: Buy milk\n[relay reminder-done 1 aaaaaaaaaa]";
    let has = |store: &Store| store.has_message(chat(1), done).unwrap();
    add(&mut store, message(2, 1, done.as_bytes()));
    add(&mut store, message(1, 1, format!("see {done}").as_bytes()));
    add(
        &mut store,
        ConfirmedMessage {
            parked: true,
            ..message(1, 2, done.as_bytes())
        },
    );
    store.enqueue(&pending(0x3001, done)).unwrap();
    assert!(!has(&store));
    add(&mut store, message(1, 3, done.as_bytes()));
    // Later texts that look alike don't hide it.
    for sequence in 10..60 {
        let body = format!("{sequence} {done}");
        add(&mut store, message(1, sequence, body.as_bytes()));
    }
    assert!(has(&store));
}

#[test]
fn a_reminder_and_its_message_are_stored_together_or_not_at_all() {
    let (_dir, _path, mut store) = new_store();
    let queued = |store: &Store| store.list_in_creation_order().unwrap().len();
    let first = shared(1, NOW);
    let card = pending(0x3001, "card");
    assert_eq!(
        store.add_reminder(&first, Some(&card)).unwrap(),
        ReminderAdded::Stored
    );
    assert_eq!(
        store.add_reminder(&first, Some(&card)).unwrap(),
        ReminderAdded::Existing
    );
    assert_eq!(queued(&store), 1);
    // The id of the message is taken: nothing of the second one stays.
    assert!(store.add_reminder(&shared(2, NOW), Some(&card)).is_err());
    assert_eq!(store.reminders().unwrap(), std::slice::from_ref(&first));
    assert!(store.finish_reminder(&first.id, NOW, Some(&card)).is_err());
    assert_eq!(store.reminders().unwrap(), std::slice::from_ref(&first));

    let done = pending(0x3002, "done");
    assert!(store.finish_reminder(&first.id, NOW, Some(&done)).unwrap());
    let again = pending(0x3003, "done");
    assert!(!store.finish_reminder(&first.id, NOW, Some(&again)).unwrap());
    assert_eq!(queued(&store), 2);
}

/// Both tables belong to the user's file, not to a session or to the chats the server lists.
#[test]
fn a_sign_out_or_a_server_reset_keeps_puzzles_and_reminders() {
    let (_dir, _path, mut store) = new_store();
    let session: SessionId = id(0x501).parse().unwrap();
    let played = game("d-2026-12-31", Some(NOW));
    let planned = shared(1, NOW);
    let draft = Draft {
        conversation_id: chat(1),
        session_id: session,
        body: b"unsent".to_vec(),
        send_id: id(0x3001).parse().unwrap(),
    };
    assert!(store.save_game(&played).unwrap());
    assert_eq!(
        store.add_reminder(&planned, None).unwrap(),
        ReminderAdded::Stored
    );
    assert_eq!(store.save_draft(&draft).unwrap(), DraftSaved::Stored);
    let kept = |store: &Store| {
        assert_eq!(store.game(&played.puzzle_id).unwrap(), Some(played.clone()));
        assert_eq!(store.reminders().unwrap(), std::slice::from_ref(&planned));
    };
    assert!(store.end_session(session, || true).unwrap());
    assert_eq!(store.draft(chat(1), session).unwrap(), None);
    kept(&store);
    for next in [session, id(0x502).parse().unwrap()] {
        store.begin_session(next).unwrap();
        assert_eq!(store.draft(chat(1), session).unwrap(), None);
        kept(&store);
    }
    let empty = Snapshot {
        conversations: vec![],
        messages: vec![],
    };
    store.reset_snapshot(&empty, EventSeq(1)).unwrap();
    assert!(store.conversations().unwrap().is_empty());
    kept(&store);
}

#[test]
fn first_messages_finds_mine_including_waiting_and_theirs_without_deleted_or_other_chats() {
    let (_dir, _path, mut store) = new_store();
    let own: UserId = id(0xa).parse().unwrap();
    let peer: UserId = id(0xb01).parse().unwrap();
    let first = "Fireside question 2026-01-01: Mountains or sea? I choose mountains.\n[relay campfire-pick 1 2026-01-01 a]";
    let second = "Fireside question 2026-01-01: Mountains or sea? I choose sea.\n[relay campfire-pick 1 2026-01-01 b]";
    let found = |store: &Store| store.first_messages(chat(1), own, first, second).unwrap();

    // Unrelated chat, near-miss body, and parked/deleted messages do not count.
    add(&mut store, message(2, 1, first.as_bytes()));
    add(&mut store, message(1, 1, format!("see {first}").as_bytes()));
    add(
        &mut store,
        ConfirmedMessage {
            parked: true,
            ..message(1, 2, first.as_bytes())
        },
    );
    add(
        &mut store,
        ConfirmedMessage {
            sender_id: peer,
            parked: true,
            ..message(1, 3, second.as_bytes())
        },
    );
    assert_eq!(found(&store), (None, None));

    // Waiting sends of mine count in insertion order before any confirmed send exists.
    store.enqueue(&pending(0x3001, second)).unwrap();
    store.enqueue(&pending(0x3002, first)).unwrap();
    assert_eq!(found(&store), (Some(BodyMatch::Second), None));

    // Confirmed send of mine wins over waiting sends, and lowest sequence wins.
    add(&mut store, message(1, 5, first.as_bytes()));
    assert_eq!(found(&store), (Some(BodyMatch::First), None));
    add(&mut store, message(1, 4, second.as_bytes()));
    assert_eq!(found(&store), (Some(BodyMatch::Second), None));

    // Peer's first confirmed message counts, and later ones do not replace it.
    add(
        &mut store,
        ConfirmedMessage {
            sender_id: peer,
            ..message(1, 6, first.as_bytes())
        },
    );
    add(
        &mut store,
        ConfirmedMessage {
            sender_id: peer,
            ..message(1, 7, second.as_bytes())
        },
    );
    assert_eq!(
        found(&store),
        (Some(BodyMatch::Second), Some(BodyMatch::First))
    );

    // Deleting the peer hides their messages.
    store
        .apply_batch_with_effects(
            &[],
            &[],
            &[],
            &[],
            &[DeletedAuthor {
                conversation_id: chat(1),
                actor_id: peer,
            }],
            EventSeq(1),
            own,
        )
        .unwrap();
    assert_eq!(found(&store), (Some(BodyMatch::Second), None));
}

#[test]
fn queue_pick_checks_and_queues_in_one_transaction() {
    let (_dir, _path, mut store) = new_store();
    let own: UserId = id(0xa).parse().unwrap();
    let peer: UserId = id(0xb01).parse().unwrap();
    let first = "first";
    let second = "second";

    // Peer already answered: mine is still allowed.
    add(
        &mut store,
        ConfirmedMessage {
            sender_id: peer,
            ..message(1, 1, first.as_bytes())
        },
    );
    let send1 = pending(0x3010, second);
    assert_eq!(
        store.queue_pick(own, first, second, &send1).unwrap(),
        PickQueued::Queued
    );
    // Second own answer in the same chat is refused.
    let send2 = pending(0x3011, first);
    assert_eq!(
        store.queue_pick(own, first, second, &send2).unwrap(),
        PickQueued::AlreadyAnswered
    );
    assert_eq!(store.list_in_creation_order().unwrap().len(), 1);

    // Unknown, blocked, ended, or deleted-peer chat is refused.
    let unknown = PendingSend {
        conversation_id: chat(99),
        ..pending(0x3012, first)
    };
    assert_eq!(
        store.queue_pick(own, first, second, &unknown).unwrap(),
        PickQueued::CannotShare
    );
    store
        .upsert_conversation(&ConversationRow {
            contact_state: Some(ContactState {
                blocked_by_me: true,
                ended_by_me: false,
                can_block: true,
                can_report: true,
            }),
            ..conversation(2)
        })
        .unwrap();
    let blocked = PendingSend {
        conversation_id: chat(2),
        ..pending(0x3013, first)
    };
    assert_eq!(
        store.queue_pick(own, first, second, &blocked).unwrap(),
        PickQueued::CannotShare
    );
    store
        .upsert_conversation(&ConversationRow {
            contact_state: Some(ContactState {
                blocked_by_me: false,
                ended_by_me: true,
                can_block: true,
                can_report: true,
            }),
            ..conversation(2)
        })
        .unwrap();
    assert_eq!(
        store.queue_pick(own, first, second, &blocked).unwrap(),
        PickQueued::CannotShare
    );
    store
        .upsert_conversation(&ConversationRow {
            peer_deleted: true,
            ..conversation(1)
        })
        .unwrap();
    assert_eq!(
        store
            .queue_pick(own, first, second, &pending(0x3014, first))
            .unwrap(),
        PickQueued::CannotShare
    );
    assert_eq!(store.list_in_creation_order().unwrap().len(), 1);
}

#[test]
fn a_failed_pick_still_counts_as_answered() {
    let (_dir, _path, mut store) = new_store();
    let own: UserId = id(0xa).parse().unwrap();
    let mut send = pending(0x3010, "first");
    assert_eq!(
        store.queue_pick(own, "first", "second", &send).unwrap(),
        PickQueued::Queued
    );
    store
        .mark_failed(send.client_message_id, "forbidden")
        .unwrap();
    send.status = PendingStatus::Failed;
    send.last_error = Some("forbidden".into());
    assert_eq!(
        store
            .first_messages(chat(1), own, "first", "second")
            .unwrap(),
        (Some(BodyMatch::First), None)
    );
    assert_eq!(
        store
            .queue_pick(own, "first", "second", &pending(0x3011, "second"))
            .unwrap(),
        PickQueued::AlreadyAnswered
    );
    assert_eq!(store.list_in_creation_order().unwrap(), [send]);
}

#[test]
fn simultaneous_picks_queue_only_one_answer() {
    let (_dir, path, store) = new_store();
    let other = Store::open(&path, &KEY).unwrap();
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = [
        (store, pending(0x3020, "first")),
        (other, pending(0x3021, "second")),
    ]
    .into_iter()
    .map(|(mut store, send)| {
        let barrier = Arc::clone(&barrier);
        thread::spawn(move || {
            let own = id(0xa).parse().unwrap();
            barrier.wait();
            let result = store.queue_pick(own, "first", "second", &send);
            (store, send, result)
        })
    })
    .collect();
    let attempts: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
    let mut outcomes = Vec::new();
    for (mut store, send, result) in attempts {
        // SQLite busy is reported as Database; retry after both threads have released their locks.
        let outcome = match result {
            Err(relay_storage::StorageError::Database) => {
                store.queue_pick(id(0xa).parse().unwrap(), "first", "second", &send)
            }
            result => result,
        }
        .unwrap();
        outcomes.push(outcome);
        assert_eq!(store.list_in_creation_order().unwrap().len(), 1);
    }
    assert_eq!(
        outcomes
            .iter()
            .filter(|&&r| r == PickQueued::Queued)
            .count(),
        1
    );
    assert_eq!(
        outcomes
            .iter()
            .filter(|&&r| r == PickQueued::AlreadyAnswered)
            .count(),
        1
    );
}
