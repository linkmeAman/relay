#![allow(clippy::unwrap_used)]

use relay_domain::SessionId;
use relay_storage::Store;

fn session(n: u8) -> SessionId {
    format!("00000000-0000-0000-0000-{n:012}").parse().unwrap()
}

#[test]
fn answers_survive_reopen_and_acknowledgement_does_not_lose_an_edit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("store.db");
    let key = [7; 32];
    let mut store = Store::open(&path, &key).unwrap();
    store.set_taste_membership(session(3), "first").unwrap();
    store
        .save_taste_answer("first", "card", "like", None)
        .unwrap();
    store
        .save_taste_answer("first", "card", "pass", None)
        .unwrap();
    store.confirm_taste_answer("first", "card", 1).unwrap();
    drop(store);
    let mut store = Store::open(&path, &key).unwrap();
    let answers = store.taste_answers("first", true).unwrap();
    assert_eq!(answers.len(), 1);
    assert_eq!((answers[0].revision, answers[0].sent_revision), (2, 1));
    assert!(store.taste_answers("second", false).unwrap().is_empty());
    store.clear_taste().unwrap();
    assert!(store.taste_answers("first", false).unwrap().is_empty());
}

#[test]
fn cards_and_pictures_are_scoped_and_cache_is_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[8; 32]).unwrap();
    store.set_taste_membership(session(3), "first").unwrap();
    store
        .save_taste_cards("first", &[("card".into(), 1, "payload".into())])
        .unwrap();
    assert!(store.taste_cards("second").unwrap().is_empty());
    let bytes = vec![1; 300 * 1024];
    for n in 0..137 {
        store
            .save_taste_picture("first", &n.to_string(), &bytes)
            .unwrap();
    }
    assert!(store.taste_picture("first", "0").unwrap().is_none());
    assert!(store.taste_picture("second", "136").unwrap().is_none());
    assert_eq!(store.taste_picture("first", "136").unwrap(), Some(bytes));
    store.clear_taste().unwrap();
    assert!(store.taste_cards("first").unwrap().is_empty());
    assert!(store.taste_picture("first", "136").unwrap().is_none());
}

#[test]
fn changing_membership_removes_old_period_and_signout_clears_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[10; 32]).unwrap();
    store.set_taste_membership(session(3), "first").unwrap();
    store
        .save_taste_answer("first", "card", "like", None)
        .unwrap();
    store.set_taste_membership(session(3), "second").unwrap();
    assert!(store.taste_answers("first", false).unwrap().is_empty());
    store
        .save_taste_answer("second", "card", "pass", None)
        .unwrap();
    assert!(store.end_session(session(3), || true).unwrap());
    assert!(store.taste_membership().unwrap().is_none());
    assert!(store.taste_answers("second", false).unwrap().is_empty());
}

/// Every kind of data a store holds for its membership.
fn fill(store: &mut Store, owner: SessionId) {
    store.set_taste_membership(owner, "period").unwrap();
    store
        .save_taste_answer("period", "card", "like", None)
        .unwrap();
    store
        .save_taste_cards("period", &[("card".into(), 1, "payload".into())])
        .unwrap();
    store
        .save_taste_picture("period", "hash", b"picture")
        .unwrap();
}

/// How many kinds of data are left, looked for as if the membership were still open.
fn left(store: &mut Store, owner: SessionId) -> usize {
    let kept = usize::from(store.taste_membership().unwrap().is_some());
    store.set_taste_membership(owner, "period").unwrap();
    kept + store.taste_answers("period", false).unwrap().len()
        + store.taste_cards("period").unwrap().len()
        + usize::from(store.taste_picture("period", "hash").unwrap().is_some())
}

#[test]
fn taste_data_belongs_to_the_session_that_stored_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path().join("store.db"), &[11; 32]).unwrap();
    fill(&mut store, session(1));

    // The same session goes on after a restart.
    store.begin_session(session(1)).unwrap();
    assert_eq!(left(&mut store, session(1)), 4);

    // Its sign-out was interrupted before anything was committed; the next session starts empty.
    assert!(!store.end_session(session(1), || false).unwrap());
    assert_eq!(left(&mut store, session(1)), 4);
    store.begin_session(session(2)).unwrap();
    assert_eq!(left(&mut store, session(1)), 0);

    // A sign-out that finishes after the next sign-in leaves the new data alone.
    fill(&mut store, session(2));
    assert!(store.end_session(session(1), || true).unwrap());
    assert_eq!(left(&mut store, session(2)), 4);

    // A write that outlived the sign-out of its own session goes when that session returns.
    assert!(store.end_session(session(2), || true).unwrap());
    fill(&mut store, session(2));
    store.begin_session(session(2)).unwrap();
    assert_eq!(left(&mut store, session(2)), 0);

    // Another session never takes over the data, also when nothing was cleaned up.
    fill(&mut store, session(1));
    store.set_taste_membership(session(2), "period").unwrap();
    assert!(store.taste_answers("period", false).unwrap().is_empty());
}
