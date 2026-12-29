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
fn recovery_does_not_replay_and_blocks_conflicts() {
    for phase in [
        "Inspect",
        "Guard",
        "LaunchIntent",
        "Verify",
        "LoginIntent",
        "QuitIntent",
    ] {
        let temp = tempfile::tempdir().unwrap();
        let db = Store::open(temp.path()).unwrap();
        db.db
            .execute(
                "INSERT INTO operations(id,kind,phase) VALUES ('test','Switch',?)",
                [phase],
            )
            .unwrap();
        drop(db);
        let mut db = Store::open(temp.path()).unwrap();
        let uncertain = !matches!(phase, "Inspect" | "Guard");
        assert_eq!(db.recover(false), Ok(uncertain));
        if uncertain {
            assert_eq!(db.backup(), Err(Fault::InProgress));
        }
        assert_eq!(db.recover(true), Ok(false));
        assert!(!active(&db.db).unwrap());
    }
}
