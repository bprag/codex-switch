use codex_switch::{
    model::{PAGE, Profile, Query, Slot},
    service::{self, Job, Reply},
    store::Store,
    vault::{Key, Vault},
};
use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    fs,
};
use switch_core::{Action, Fault, Identity, Result};

#[derive(Default)]
struct Memory {
    items: RefCell<BTreeMap<Key, Vec<u8>>>,
    fail_write: Cell<bool>,
    fail_remove: Cell<bool>,
}
impl Vault for Memory {
    fn put_verified(&self, key: Key, value: &[u8]) -> Result<()> {
        self.items.borrow_mut().insert(key, value.to_vec());
        if self.fail_write.get() {
            return Err(Fault::Vault);
        }
        Ok(())
    }
    fn remove(&self, key: Key) -> Result<()> {
        if self.fail_remove.get() {
            return Err(Fault::Vault);
        }
        self.items.borrow_mut().remove(&key);
        Ok(())
    }
}

fn example(n: usize) -> Profile {
    Profile {
        identity: Identity {
            subject: format!("s{n}"),
            workspace: "personal".into(),
        },
        email: "shared@example.com".into(),
        nickname: format!("User {n:03}"),
        plan: "plus".into(),
    }
}

fn private_slot() -> Slot {
    Slot::Private(uuid::Uuid::new_v4())
}

fn setup() -> (tempfile::TempDir, Store, String) {
    let temp = tempfile::tempdir().unwrap();
    let mut store = Store::open(temp.path()).unwrap();
    store.save_login(private_slot(), &example(0)).unwrap();
    let id = store.list(&Query::default()).unwrap().0[0].id.clone();
    (temp, store, id)
}

#[test]
fn stable_pagination_literal_search_and_duplicate_subjects() {
    let (_temp, mut db, id) = setup();
    for i in 1..=3 * PAGE {
        db.save_login(private_slot(), &example(i)).unwrap();
    }
    let mut names = Vec::new();
    for page in 0..4 {
        let (rows, count) = db
            .list(&Query {
                page,
                search: "USER".into(),
            })
            .unwrap();
        assert_eq!(count, 3 * PAGE + 1);
        for a in rows {
            names.push(a.nickname);
        }
    }
    names.sort();
    assert_eq!(
        names,
        (0..=3 * PAGE)
            .map(|n| example(n).nickname)
            .collect::<Vec<_>>()
    );
    db.remark(&id, "测试_100%").unwrap();
    let q = Query {
        search: "_100%".into(),
        ..Default::default()
    };
    assert_eq!(db.list(&q).unwrap().1, 1);
    assert_eq!(
        db.save_login(private_slot(), &example(0)),
        Err(Fault::Duplicate)
    );
    let mut other = example(0);
    other.identity.workspace = "work".into();
    other.email.clear();
    db.save_login(private_slot(), &other).unwrap();
    other.identity.subject.clear();
    assert_eq!(
        db.save_login(private_slot(), &other),
        Err(Fault::MissingIdentity)
    );
    other.email = "SHARED@example.com".into();
    assert_eq!(
        db.save_login(private_slot(), &other),
        Err(Fault::MissingIdentity)
    );
}

#[test]
fn pending_key_survives_crash_and_old_binding_remains_usable() {
    let (temp, mut db, id) = setup();
    let vault = Memory::default();
    db.replace_reference(&id, &vault, b"old").unwrap();
    assert_eq!(
        db.replace_reference(&id, &vault, &[0; 2561]),
        Err(Fault::Vault)
    );
    vault.fail_write.set(true);
    assert_eq!(db.replace_reference(&id, &vault, b"new"), Err(Fault::Vault));
    assert_eq!(vault.items.borrow().len(), 2);
    drop(db);
    let mut db = Store::open(temp.path()).unwrap();
    db.reconcile(&vault).unwrap();
    assert_eq!(vault.items.borrow().len(), 1);
    assert_eq!(vault.items.borrow().values().next().unwrap(), b"old");
    vault.fail_write.set(false);
    db.replace_reference(&id, &vault, b"third").unwrap();
    assert_eq!(vault.items.borrow().len(), 1);
    vault.fail_remove.set(true);
    assert_eq!(db.delete(&id, &vault), Err(Fault::Vault));
    assert_eq!(db.list(&Query::default()).unwrap().1, 0);
    vault.fail_remove.set(false);
    db.reconcile(&vault).unwrap();
    assert!(vault.items.borrow().is_empty());
}

#[test]
fn credentials_never_appear_in_manager_files_or_snapshots() {
    let (temp, mut db, id) = setup();
    let vault = Memory::default();
    let canary = b"Authorization: Bearer TEST_ONLY_COOKIE_XY999";
    db.replace_reference(&id, &vault, canary).unwrap();
    db.backup().unwrap();
    for file in fs::read_dir(temp.path().join("CodexSwitch")).unwrap() {
        let bytes = fs::read(file.unwrap().path()).unwrap();
        assert!(!bytes.windows(canary.len()).any(|w| w == canary));
    }
    db.delete(&id, &vault).unwrap();
    assert!(!temp.path().join("CodexSwitch/previous.sqlite").exists());
    drop(db);
    assert_eq!(
        Store::open(temp.path())
            .unwrap()
            .list(&Query::default())
            .unwrap()
            .1,
        0
    );
}

#[test]
fn cleanup_refuses_unowned_files_and_is_retryable() {
    let (temp, db, _) = setup();
    let other = temp.path().join("official");
    let unknown = temp.path().join("CodexSwitch/foreign.db");
    fs::write(&unknown, b"other").unwrap();
    fs::write(&other, b"history").unwrap();
    db.backup().unwrap();
    assert_eq!(db.cleanup(&Memory::default()), Err(Fault::Cleanup));
    assert_eq!(fs::read(&unknown).unwrap(), b"other");
    fs::remove_file(unknown).unwrap();
    Store::open(temp.path())
        .unwrap()
        .cleanup(&Memory::default())
        .unwrap();
    assert!(!temp.path().join("CodexSwitch").exists());
    assert_eq!(fs::read(other).unwrap(), b"history");
}

#[test]
fn malformed_manifest_stops_cleanup_before_deleting_data() {
    let (temp, mut db, id) = setup();
    let vault = Memory::default();
    db.replace_reference(&id, &vault, b"test").unwrap();
    fs::write(
        temp.path().join("CodexSwitch/keys.json"),
        br#"{"keys":["other/name"]}"#,
    )
    .unwrap();
    assert!(db.cleanup(&vault).is_err());
    assert_eq!(vault.items.borrow().len(), 1);
    assert_eq!(
        Store::open(temp.path())
            .unwrap()
            .list(&Query::default())
            .unwrap()
            .1,
        1
    );
}

#[cfg(unix)]
#[test]
fn no_follow_or_hardlink_escape() {
    use std::os::unix::fs::symlink;
    for name in ["previous.sqlite", "keys.json", "manager.sqlite-wal"] {
        let (temp, db, _) = setup();
        drop(db);
        let path = temp.path().join("CodexSwitch").join(name);
        let other = temp.path().join("official");
        fs::write(&other, b"sentinel").unwrap();
        symlink(&other, &path).unwrap();
        assert!(Store::open(temp.path()).is_err());
        fs::remove_file(&path).unwrap();
        fs::hard_link(&other, &path).unwrap();
        assert!(Store::open(temp.path()).is_err());
        assert_eq!(fs::read(other).unwrap(), b"sentinel");
    }
    let temp = tempfile::tempdir().unwrap();
    symlink(temp.path(), temp.path().join("CodexSwitch")).unwrap();
    assert!(Store::open(temp.path()).is_err());
}

#[test]
fn window_and_tray_coordinator_fail_closed_and_stay_responsive() {
    let (temp, db, id) = setup();
    drop(db);
    let (client, rx) = service::Client::connect(temp.path().to_path_buf());
    for job in [
        Job::Desktop(Action::Switch, Some(id.clone())),
        Job::Desktop(Action::Add, None),
        Job::Desktop(Action::Reauthorize, Some(id.clone())),
        Job::Desktop(Action::Close, None),
    ] {
        client.submit(job, &Query::default()).unwrap();
        let Reply::Ready(data, Err(Fault::ForeignInstance | Fault::TaskUnknown), false) =
            rx.recv_blocking().unwrap()
        else {
            panic!("expected native safety gate")
        };
        assert_eq!(data.rows[0].auth, 1);
        assert!(data.rows[0].last_used.is_none());
        assert!(!data.pending);
    }
    client
        .submit(Job::Remark(id, "Home".into()), &Query::default())
        .unwrap();
    let Reply::Ready(data, Ok(_), false) = rx.recv_blocking().unwrap() else {
        panic!()
    };
    assert_eq!(data.menu[0].name(), "Home");
    wait_for_shutdown(&client);
}

#[test]
fn filtered_and_out_of_range_pages_do_not_change_recent_menu() {
    let (temp, mut db, _) = setup();
    for i in 1..=PAGE {
        db.save_login(private_slot(), &example(i)).unwrap();
    }
    let (recent, count) = db.list(&Query::default()).unwrap();
    let ids = |rows: &[codex_switch::model::Account]| {
        rows.iter().map(|row| row.id.clone()).collect::<Vec<_>>()
    };
    drop(db);
    let (client, replies) = service::Client::connect(temp.path().to_owned());
    for (query, size, total) in [
        (Query::default(), PAGE, count),
        (
            Query {
                page: 1,
                ..Default::default()
            },
            1,
            count,
        ),
        (
            Query {
                page: 2,
                ..Default::default()
            },
            0,
            count,
        ),
        (
            Query {
                search: "missing".into(),
                ..Default::default()
            },
            0,
            0,
        ),
        (
            Query {
                search: "User 000".into(),
                ..Default::default()
            },
            1,
            1,
        ),
    ] {
        client.submit(Job::List, &query).unwrap();
        let Reply::Ready(snapshot, Ok(_), _) = replies.recv_blocking().unwrap() else {
            panic!("expected account snapshot");
        };
        assert_eq!((snapshot.rows.len(), snapshot.count), (size, total));
        assert_eq!(ids(&snapshot.menu), ids(&recent));
    }
    wait_for_shutdown(&client);
}

#[test]
fn shutdown_drains_full_reply_queue_without_a_running_window() {
    shutdown_with_full_queue(false);
}

#[test]
fn dropping_window_receiver_preserves_accepted_writes() {
    shutdown_with_full_queue(true);
}

fn wait_for_shutdown(client: &service::Client) {
    use std::task::{Context, Waker};
    use std::time::{Duration, Instant};

    let limit = Instant::now() + Duration::from_secs(5);
    let mut shutdown = std::pin::pin!(client.shutdown());
    let mut cx = Context::from_waker(Waker::noop());
    while shutdown.as_mut().poll(&mut cx).is_pending() {
        assert!(Instant::now() < limit, "worker blocked on pending replies");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn shutdown_with_full_queue(drop_window: bool) {
    use std::time::{Duration, Instant};

    let (temp, db, id) = setup();
    drop(db);
    let (client, replies) = service::Client::connect(temp.path().to_owned());
    let limit = Instant::now() + Duration::from_secs(5);
    let query = Query::default();
    for _ in 0..replies.capacity().expect("bounded replies") {
        client.submit(Job::List, &query).unwrap();
    }
    while !replies.is_full() {
        assert!(Instant::now() < limit);
        std::thread::sleep(Duration::from_millis(1));
    }
    client.submit(Job::List, &query).unwrap();
    client
        .submit(Job::Remark(id, "queued".into()), &query)
        .unwrap();
    let mut window = Some(replies);
    if drop_window {
        window.take();
    }
    wait_for_shutdown(&client);
    assert!(window.is_none_or(|replies| replies.is_closed()));
    assert!(client.submit(Job::List, &query).is_err());
    let db = Store::open(temp.path()).unwrap();
    assert_eq!(db.list(&query).unwrap().0[0].remark, "queued");
}
