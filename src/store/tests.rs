use super::schema::verify;
use super::*;
use crate::files::BACKUP;

#[test]
fn backup_includes_uncheckpointed_rows_and_checks_the_schema() {
    let temp = tempfile::tempdir().unwrap();
    let dir = Directory::open(temp.path()).unwrap();
    let mut db = Connection::open(dir.root.join(DATABASE)).unwrap();
    initialize(&mut db).unwrap();
    db.execute_batch("PRAGMA wal_autocheckpoint=0;INSERT INTO accounts(id,subject,workspace,email,nickname,plan) VALUES('a','a','personal','','','')").unwrap();
    assert!(
        dir.root
            .join("manager.sqlite-wal")
            .metadata()
            .unwrap()
            .len()
            > 0
    );
    snapshot(&dir, &db).unwrap();
    let copy = Connection::open(dir.root.join(BACKUP)).unwrap();
    verify(&copy).unwrap();
    assert_eq!(
        copy.query_row("SELECT count(*) FROM accounts", [], |r| r.get::<_, i32>(0))
            .unwrap(),
        1
    );
    db.execute("UPDATE schema_info SET checksum=x'01'", [])
        .unwrap();
    assert_eq!(initialize(&mut db), Err(Fault::StoreFormat));
}

#[test]
fn occupied_snapshot_does_not_damage_the_live_database() {
    let temp = tempfile::tempdir().unwrap();
    let dir = Directory::open(temp.path()).unwrap();
    let mut db = Connection::open(dir.root.join(DATABASE)).unwrap();
    initialize(&mut db).unwrap();
    std::fs::create_dir(dir.root.join(BACKUP)).unwrap();
    assert!(snapshot(&dir, &db).is_err());
    verify(&db).unwrap();
}

#[test]
fn only_an_empty_database_can_be_initialized() {
    for setup in [
        "PRAGMA application_id=1234",
        "CREATE TABLE unrelated(id INTEGER)",
        "PRAGMA user_version=42",
        "PRAGMA user_version=1; PRAGMA application_id=0x43535731",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let dir = Directory::open(temp.path()).unwrap();
        let path = dir.root.join(DATABASE);
        let db = Connection::open(&path).unwrap();
        db.execute_batch(setup).unwrap();
        drop(db);
        let bytes = std::fs::read(&path).unwrap();
        assert!(matches!(Store::open(temp.path()), Err(Fault::StoreFormat)));
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
        assert!(!dir.root.join(BACKUP).exists());
    }
}

#[test]
fn fresh_store_reopens_with_only_the_current_tables() {
    let temp = tempfile::tempdir().unwrap();
    for _ in 0..2 {
        let store = Store::open(temp.path()).unwrap();
        let names: String = store.db.query_row(
            "SELECT group_concat(name, ',' ORDER BY name) FROM sqlite_schema WHERE type='table'",
            [], |r| r.get(0)
        ).unwrap();
        assert_eq!(names, "accounts,credential_entries,operations,schema_info");
        verify(&store.db).unwrap();
        assert!(!store.dir.root.join(BACKUP).exists());
    }
}

#[test]
fn opening_store_preserves_account_auth() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    store
        .db
        .execute(
            "INSERT INTO accounts(id,subject,workspace,email,nickname,plan,auth)
         VALUES('a','a','personal','','','',2)",
            [],
        )
        .unwrap();
    drop(store);
    let store = Store::open(temp.path()).unwrap();
    assert_eq!(
        store.list(&crate::model::Query::default()).unwrap().0[0].auth,
        2
    );
}

#[test]
fn startup_does_not_replace_untrusted_damaged_or_busy_stores() {
    for sql in [
        "PRAGMA application_id=42; PRAGMA user_version=4",
        "UPDATE schema_info SET checksum=x'00'",
        "PRAGMA user_version=4; INSERT INTO operations(id,kind,phase) VALUES('x','Profile','ProfileLaunch')",
        "PRAGMA user_version=4; INSERT INTO credential_entries VALUES('missing','orphan')",
    ] {
        let temp = tempfile::tempdir().unwrap();
        Store::open(temp.path()).unwrap().shutdown().unwrap();
        let root = temp.path().join("CodexSwitch");
        let path = root.join(DATABASE);
        let db = Connection::open(&path).unwrap();
        db.execute_batch("PRAGMA foreign_keys=OFF").unwrap();
        db.execute_batch(sql).unwrap();
        drop(db);
        let before = std::fs::read(&path).unwrap();
        assert!(Store::open(temp.path()).is_err());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[test]
fn format_rejection_preserves_unknown_files() {
    let temp = tempfile::tempdir().unwrap();
    let db = Store::open(temp.path()).unwrap();
    db.db.execute_batch("PRAGMA user_version=4").unwrap();
    let path = db.dir.root.join("unrelated.txt");
    std::fs::write(&path, b"keep").unwrap();
    db.shutdown().unwrap();
    assert!(Store::open(temp.path()).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"keep");
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 1);
}

#[test]
fn unknown_operations_stay_pending_and_block_conflicts() {
    for (kind, phase) in [
        ("Switch", "Inspect"),
        ("Switch", "Prepare"),
        ("Switch", "Guard"),
        ("Switch", "LaunchIntent"),
        ("Switch", "Verify"),
        ("Switch", "LoginIntent"),
        ("Switch", "QuitIntent"),
        ("Profile", "Unknown"),
        ("Unknown", "ProfileLaunch"),
    ] {
        let temp = tempfile::tempdir().unwrap();
        let db = Store::open(temp.path()).unwrap();
        db.db
            .execute(
                "INSERT INTO operations(id,kind,phase) VALUES ('test',?,?)",
                [kind, phase],
            )
            .unwrap();
        drop(db);
        let db = Store::open(temp.path()).unwrap();
        assert!(db.has_pending_operation().unwrap());
        assert_eq!(db.backup(), Err(Fault::InProgress));
        assert_eq!(
            db.db.query_row(
                "SELECT count(*) FROM operations WHERE id='test' AND kind=? AND phase=? AND result IS NULL",
                [kind, phase],
                |row| row.get::<_, i32>(0),
            ).unwrap(),
            1
        );
    }
}
