use std::{collections::BTreeMap, fs, path::PathBuf, process::Command};

use automerge::{ReadDoc, transaction::Transactable};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

use super::*;
use crate::Storage;

const V1: &[u8] = include_bytes!("../../tests/fixtures/schema-v1.sqlite");
const SPACE: &str = "Историческое ../ 空間";

fn fixture() -> (TempDir, PathBuf) {
    let root = TempDir::new().unwrap();
    let path = root.path().join("device.sqlite");
    fs::write(&path, V1).unwrap();
    (root, path)
}

#[tokio::test]
async fn only_initial_schema_is_registered_and_new_installation_needs_no_backup() {
    assert_eq!(REGISTRY.0.len(), 1);
    assert_eq!(REGISTRY.current().version, 1);
    let root = TempDir::new().unwrap();
    let path = root.path().join("device.sqlite");
    Storage::open(&path)
        .await
        .unwrap()
        .shutdown()
        .await
        .unwrap();
    let connection = Connection::open(&path).unwrap();
    REGISTRY.target(&connection).unwrap();
    for table in [
        "access_principals",
        "access_keys",
        "access_spaces",
        "access_bootstrap",
        "sync_spaces",
        "sync_selections",
    ] {
        let count: i64 = connection
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 0, "new installation must not invent access");
    }
    let clock: (i64, i64) = connection
        .query_row(
            "SELECT calendar_ms, effective_ms FROM access_clock",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert_eq!(clock, (0, 0));
    assert!(
        fs::read_dir(root.path())
            .unwrap()
            .all(|entry| !entry.unwrap().path().is_dir())
    );
}

#[tokio::test]
async fn previous_development_schemas_are_rejected_without_migration_or_reset() {
    for version in 1..=6 {
        let (root, path) = fixture();
        let connection = Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "user_version", version)
            .unwrap();
        if version == 1 {
            connection
                .execute_batch(
                    "DROP TABLE access_clock; DROP TABLE access_bootstrap;
                 DROP TABLE access_spaces; DROP TABLE access_keys; DROP TABLE access_principals",
                )
                .unwrap();
        }
        connection.close().unwrap();
        let before = durable_files(&path);
        let options = crate::startup::MigrationOptions {
            folder: root.path().to_owned(),
            created_at_unix_ms: 10,
            limits: crate::migration_backup::tests::LIMITS,
        };
        let error = if version == 1 {
            StorageError::InvalidDatabase
        } else {
            StorageError::UnsupportedSchema
        };
        assert_eq!(Storage::open(&path).await.err(), Some(error));
        assert_eq!(
            crate::startup::Startup::new(&path)
                .automatic(Some(options))
                .await
                .err(),
            Some(error)
        );
        assert_eq!(durable_files(&path), before);
        let mut entries = fs::read_dir(root.path())
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect::<Vec<_>>();
        entries.sort();
        let mut expected = vec![
            path.clone(),
            crate::ownership::sibling(&path, ".owner.lock"),
        ];
        expected.sort();
        assert_eq!(entries, expected);
        assert_eq!(
            fs::metadata(crate::ownership::sibling(&path, ".owner.lock"))
                .unwrap()
                .len(),
            0
        );
    }
}

#[tokio::test]
async fn previous_single_clock_layout_is_rejected_without_writes() {
    let (_dir, path) = fixture();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch(
            "DROP TABLE access_clock;
             CREATE TABLE access_clock (
                 singleton INTEGER PRIMARY KEY NOT NULL CHECK(singleton = 1),
                 observed_ms INTEGER NOT NULL CHECK(observed_ms >= 0)
             ) STRICT, WITHOUT ROWID;
             INSERT INTO access_clock VALUES (1, 42);",
        )
        .unwrap();
    connection.close().unwrap();
    let before = durable_files(&path);
    assert_eq!(
        Storage::open(&path).await.err(),
        Some(StorageError::InvalidDatabase)
    );
    assert_eq!(durable_files(&path), before);
}

#[tokio::test]
async fn layout_before_pairing_invitations_is_rejected_without_writes() {
    let (_dir, path) = fixture();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("DROP TABLE pairing_invitations")
        .unwrap();
    connection.close().unwrap();
    let before = durable_files(&path);
    assert_eq!(
        Storage::open(&path).await.err(),
        Some(StorageError::InvalidDatabase)
    );
    assert_eq!(durable_files(&path), before);
}

#[tokio::test]
async fn layout_before_pending_requests_is_rejected_without_writes() {
    let (_dir, path) = fixture();
    let connection = Connection::open(&path).unwrap();
    connection
        .execute_batch("DROP TABLE pairing_requests")
        .unwrap();
    connection.close().unwrap();
    let before = durable_files(&path);
    assert_eq!(
        Storage::open(&path).await.err(),
        Some(StorageError::InvalidDatabase)
    );
    assert_eq!(durable_files(&path), before);
}

fn durable_files(path: &Path) -> BTreeMap<String, Vec<u8>> {
    ["", "-wal", "-journal"]
        .into_iter()
        .filter_map(|suffix| {
            let file = path.with_file_name(format!("device.sqlite{suffix}"));
            match fs::read(file) {
                Ok(bytes) => Some((suffix.to_owned(), bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
                Err(error) => panic!("{error}"),
            }
        })
        .collect()
}

#[tokio::test]
async fn initial_v1_opens_keeps_receipts_and_supports_reverse_after_restart() {
    assert_eq!(
        Sha256::digest(V1)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>(),
        "626f0bbe1761a5b4d7c0f94ff4b85cf726f833049238c878f3b669e9437525aa"
    );
    let (_root, path) = fixture();
    let storage = Storage::open(&path).await.unwrap();
    storage
        .write(b"edit".to_vec(), vec![], |ctx| {
            assert_eq!(ctx.read().document(SPACE)?.get_actor().to_bytes(), &[0x31]);
            let record = ctx.read().recorded(b"old-command")?.unwrap();
            assert_eq!(record.request, b"original request");
            assert_eq!(record.result, b"\"original result\"");
            ctx.edit(SPACE, |tx| {
                tx.put(automerge::ROOT, "title", "Новая правка")?;
                Ok(())
            })
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();
    let storage = Storage::open(&path).await.unwrap();
    storage
        .write(b"reverse".to_vec(), vec![], |ctx| {
            assert_eq!(ctx.read().document(SPACE)?.get_actor().to_bytes(), &[0x31]);
            ctx.edit(SPACE, |tx| {
                tx.delete(automerge::ROOT, "title")?;
                Ok(())
            })
        })
        .await
        .unwrap();
    storage
        .read(|ctx| {
            assert!(
                ctx.document(SPACE)?
                    .get(automerge::ROOT, "title")?
                    .is_none()
            );
            assert_eq!(ctx.document(SPACE)?.get_changes(&[]).len(), 2);
            assert!(ctx.recorded(b"old-command")?.is_some());
            Ok(())
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn future_schema_rejected_before_writer_admission_in_delete_and_live_wal() {
    for mode in ["DELETE", "WAL"] {
        let (_root, path) = fixture();
        let connection = Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "journal_mode", mode)
            .unwrap();
        connection.pragma_update(None, "user_version", 99).unwrap();
        connection
            .execute_batch(
                "BEGIN IMMEDIATE; INSERT INTO command_results VALUES (x'01', x'02', x'03')",
            )
            .unwrap();
        let before = durable_files(&path);
        assert_eq!(
            Storage::open(&path).await.err(),
            Some(StorageError::UnsupportedSchema)
        );
        assert_eq!(durable_files(&path), before);
        assert!(
            !connection.is_autocommit(),
            "other writer remains untouched"
        );
        connection.execute_batch("ROLLBACK").unwrap();
    }
}

#[tokio::test]
async fn foreign_keys_are_checked_before_enabling_wal_and_retry_can_succeed() {
    let (_root, path) = fixture();
    let connection = Connection::open(&path).unwrap();
    connection
        .pragma_update(None, "foreign_keys", false)
        .unwrap();
    connection
        .execute(
            "INSERT INTO changes VALUES ('missing', zeroblob(32), x'01')",
            [],
        )
        .unwrap();
    connection.close().unwrap();
    let before = durable_files(&path);
    assert_eq!(
        Storage::open(&path).await.err(),
        Some(StorageError::InvalidDatabase)
    );
    assert_eq!(durable_files(&path), before);
    let connection = Connection::open(&path).unwrap();
    connection
        .execute("DELETE FROM changes WHERE space = 'missing'", [])
        .unwrap();
    connection.close().unwrap();
    Storage::open(&path)
        .await
        .unwrap()
        .shutdown()
        .await
        .unwrap();
}

#[tokio::test]
async fn invalid_layout_and_false_empty_identity_do_not_enable_wal_or_reset_data() {
    for sql in [
        "PRAGMA application_id = 7",
        "PRAGMA application_id = 0; PRAGMA user_version = 0",
        "PRAGMA user_version = 0",
        "DROP TABLE peers",
        "CREATE INDEX unexpected ON documents(actor)",
    ] {
        let (_root, path) = fixture();
        let connection = Connection::open(&path).unwrap();
        connection.execute_batch(sql).unwrap();
        connection.close().unwrap();
        let before = durable_files(&path);
        assert!(Storage::open(&path).await.is_err());
        assert_eq!(durable_files(&path), before);
    }
}

#[tokio::test]
async fn damaged_sqlite_files_are_preserved_and_never_initialized() {
    for bytes in [b"not sqlite".as_slice(), &V1[..V1.len() - 4096]] {
        let (_root, path) = fixture();
        fs::write(&path, bytes).unwrap();
        let before = durable_files(&path);
        assert!(Storage::open(&path).await.is_err());
        assert_eq!(durable_files(&path), before);
    }
}

#[test]
fn admission_is_rechecked_after_preflight_before_any_persistent_pragma() {
    for sql in [
        "PRAGMA user_version = 99",
        "CREATE TABLE surprise(value BLOB)",
        "INSERT INTO changes VALUES ('missing', zeroblob(32), x'01')",
    ] {
        let (_root, path) = fixture();
        preflight(&path).unwrap();
        let mut connection = Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "foreign_keys", false)
            .unwrap();
        connection.execute_batch(sql).unwrap();
        let before = durable_files(&path);
        assert!(initialize(&mut connection).is_err());
        assert_eq!(durable_files(&path), before);
        assert_eq!(
            connection
                .query_row("PRAGMA journal_mode", [], |r| r.get::<_, String>(0))
                .unwrap(),
            "delete"
        );
    }
}

#[tokio::test]
async fn preflight_does_not_create_missing_or_initialize_empty_files() {
    let root = TempDir::new().unwrap();
    let path = root.path().join("device.sqlite");
    preflight(&path).unwrap();
    assert!(!path.exists());
    fs::write(&path, []).unwrap();
    preflight(&path).unwrap();
    assert!(fs::read(&path).unwrap().is_empty());
    Storage::open(&path)
        .await
        .unwrap()
        .shutdown()
        .await
        .unwrap();
    assert!(fs::metadata(path).unwrap().len() > 0);
}

#[test]
#[ignore]
fn hot_journal_child() {
    let Some(path) = std::env::var_os("ZEDONE_SCHEMA_HOT_JOURNAL_CHILD") else {
        return;
    };
    let connection = Connection::open(PathBuf::from(path)).unwrap();
    connection
        .execute_batch(
            "PRAGMA cache_size = 1; PRAGMA synchronous = FULL; BEGIN IMMEDIATE;
        UPDATE command_results SET result = zeroblob(1048576)",
        )
        .unwrap();
    std::process::exit(71);
}

#[tokio::test]
async fn readonly_preflight_does_not_roll_back_a_future_database_hot_journal() {
    let (_root, path) = fixture();
    let connection = Connection::open(&path).unwrap();
    connection.pragma_update(None, "user_version", 99).unwrap();
    connection.close().unwrap();
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "schema::tests::hot_journal_child",
            "--nocapture",
        ])
        .env("ZEDONE_SCHEMA_HOT_JOURNAL_CHILD", &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(71));
    let before = durable_files(&path);
    assert!(
        before
            .get("-journal")
            .is_some_and(|bytes| !bytes.is_empty())
    );
    assert!(Storage::open(&path).await.is_err());
    assert_eq!(durable_files(&path), before);
}

#[tokio::test]
async fn layout_before_pairing_decisions_is_rejected_without_writes() {
    let (_dir, path) = fixture();
    let c = Connection::open(&path).unwrap();
    c.execute_batch("DROP TABLE pairing_requests;").unwrap();
    let sql = include_str!("v1.sql");
    let table = &sql[sql.find("CREATE TABLE pairing_requests").unwrap()..];
    let table =
        table[..table.find(",\n    decision").unwrap()].to_owned() + "\n) STRICT, WITHOUT ROWID;";
    c.execute_batch(&table).unwrap();
    c.close().unwrap();
    let before = durable_files(&path);
    assert_eq!(
        Storage::open(&path).await.err(),
        Some(StorageError::InvalidDatabase)
    );
    assert_eq!(durable_files(&path), before);
}

#[tokio::test]
async fn layout_before_sync_control_is_rejected_without_writes() {
    let (_dir, path) = fixture();
    let c = Connection::open(&path).unwrap();
    c.execute_batch("DROP TABLE sync_selections; DROP TABLE sync_spaces;")
        .unwrap();
    c.close().unwrap();
    let before = durable_files(&path);
    assert_eq!(
        Storage::open(&path).await.err(),
        Some(StorageError::InvalidDatabase)
    );
    assert_eq!(durable_files(&path), before);
}

#[tokio::test]
async fn fast_admission_rejects_broken_fk_in_changes_sync_incoming_and_control_tables() {
    let cases = [
        "INSERT INTO documents VALUES ('alpha', x'01');
         INSERT INTO changes VALUES ('alpha', zeroblob(32), x'01');
         INSERT INTO changes VALUES ('missing', zeroblob(32), x'02');",
        "INSERT INTO sync_incoming VALUES ('missing', '00000000000000000000000000000001', zeroblob(32), x'01');",
        "INSERT INTO peers VALUES ('missing', x'01', x'02');",
    ];
    for sql in cases {
        let (_dir, path) = fixture();
        let c = Connection::open(&path).unwrap();
        c.pragma_update(None, "foreign_keys", false).unwrap();
        c.execute_batch(sql).unwrap();
        c.close().unwrap();
        let before = durable_files(&path);
        assert_eq!(
            Storage::open(&path).await.err(),
            Some(StorageError::InvalidDatabase)
        );
        assert_eq!(durable_files(&path), before);
    }
}

#[tokio::test]
async fn fast_admission_rejects_truncated_multi_page_database_without_writes() {
    let (_dir, path) = fixture();
    let c = Connection::open(&path).unwrap();
    c.execute("INSERT INTO documents VALUES ('alpha', x'01')", [])
        .unwrap();
    for i in 0u8..8 {
        let mut hash = [0u8; 32];
        hash[0] = i;
        c.execute(
            "INSERT INTO changes VALUES ('alpha', ?1, zeroblob(16384))",
            [hash.as_slice()],
        )
        .unwrap();
    }
    c.close().unwrap();
    let mut bytes = fs::read(&path).unwrap();
    bytes.truncate(bytes.len() - 4096);
    fs::write(&path, &bytes).unwrap();
    let before = durable_files(&path);
    assert!(matches!(
        Storage::open(&path).await.err(),
        Some(StorageError::InvalidDatabase | StorageError::Unavailable)
    ));
    assert_eq!(durable_files(&path), before);
}

#[tokio::test]
async fn released_v0_1_0_sqlite_fixture_is_immutable_readable_and_writable_without_migration() {
    use std::time::{Duration, SystemTime, UNIX_EPOCH};
    use zedone_core::{
        access::{Clock, Credential},
        card_history::{self, ReadCardHistory},
        cards::{self, CreateCard, ListCards, ReadCard},
        columns::{self, ListColumns},
        command::{Command, CommandResult},
        error::ErrorCode,
        spaces::{self, ListSpaces, RenameSpace},
        tags::{self, ListTags},
        wire::CommandRequest,
    };

    const V010_SQLITE: &[u8] = include_bytes!("../../tests/fixtures/v0.1.0-schema-v1.sqlite");
    const V010_SQLITE_SHA256: &str =
        "02e8cb457f298cd2ae08e42c03468ad4ee92c872c4c870fd52c0aa2f39e289e9";

    struct FixedClock(u64);
    impl Clock for FixedClock {
        fn now(&self) -> CommandResult<SystemTime> {
            Ok(UNIX_EPOCH + Duration::from_millis(self.0))
        }
    }

    let actual_sha: String = Sha256::digest(V010_SQLITE)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(actual_sha, V010_SQLITE_SHA256);

    let root = TempDir::new().unwrap();
    let path = root.path().join("v0.1.0.sqlite");
    fs::write(&path, V010_SQLITE).unwrap();

    let space = format!("{:032x}", 0x10u8);
    let col_todo = format!("{:032x}", 0x20u8);
    let tag_id = format!("{:032x}", 0x30u8);
    let card_main = format!("{:032x}", 0x40u8);
    let card_done = format!("{:032x}", 0x41u8);
    let peer = format!("{:032x}", 0x99u8);
    let initial_desc = (1..=12)
        .map(|i| format!("Строка {i:02}: эталонное описание карточки из релиза ZeDone v0.1.0."))
        .collect::<Vec<_>>()
        .join("\n");
    let updated_desc = format!(
        "{initial_desc}\n\nОбновлено в сессии правки: [ZeDone](https://example.invalid/zedone)"
    );

    let storage = Storage::open(&path).await.unwrap();
    let (sp_clone, c1_clone, tg_clone, cm_clone, cd_clone, peer_clone, init_clone, upd_clone) = (
        space.clone(),
        col_todo.clone(),
        tag_id.clone(),
        card_main.clone(),
        card_done.clone(),
        peer.clone(),
        initial_desc.clone(),
        updated_desc.clone(),
    );
    let original_version = storage
        .transact(move |ctx| {
            let admin = Credential(&[0x5a; 32]);
            let reader = Credential(&[0x5b; 32]);
            let clock = FixedClock(1_766_060_010_000);

            let listed_spaces = spaces::list(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x21; 16],
                    operation: ListSpaces::NAME.into(),
                    parameters: ListSpaces {
                        include_trashed: false,
                        include_contents: Some(true),
                    },
                },
            )?
            .result;
            assert_eq!(listed_spaces.spaces.len(), 1);
            assert_eq!(listed_spaces.spaces[0].space, sp_clone);
            assert_eq!(
                listed_spaces.spaces[0].names,
                vec!["ZeDone v0.1.0 Эталон 空間"]
            );
            let space_version = listed_spaces.spaces[0].version;

            let listed_cols = columns::list(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x22; 16],
                    operation: ListColumns::NAME.into(),
                    parameters: ListColumns {
                        space: sp_clone.clone(),
                        include_trashed: false,
                    },
                },
            )?
            .result;
            assert_eq!(listed_cols.columns.len(), 2);
            assert_eq!(listed_cols.columns[0].names, vec!["To Do — Дела"]);
            assert_eq!(listed_cols.columns[1].names, vec!["Done"]);

            let listed_tags = tags::list(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x23; 16],
                    operation: ListTags::NAME.into(),
                    parameters: ListTags {
                        space: sp_clone.clone(),
                        include_deleted: false,
                    },
                },
            )?
            .result;
            assert_eq!(listed_tags.tags.len(), 1);
            assert_eq!(listed_tags.tags[0].tag, tg_clone);
            assert_eq!(listed_tags.tags[0].names, vec!["release-v0.1.0"]);

            let listed_cards = cards::list(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x24; 16],
                    operation: ListCards::NAME.into(),
                    parameters: ListCards {
                        space: sp_clone.clone(),
                        include_trashed: false,
                    },
                },
            )?
            .result;
            assert_eq!(listed_cards.cards.len(), 2);

            let main_card = cards::read(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x25; 16],
                    operation: ReadCard::NAME.into(),
                    parameters: ReadCard {
                        space: sp_clone.clone(),
                        card: cm_clone.clone(),
                    },
                },
            )?
            .result;
            assert_eq!(main_card.titles, vec!["Карточка v0.1.0 после правки 😀"]);
            assert_eq!(main_card.descriptions, vec![upd_clone]);
            assert_eq!(main_card.tags, vec![tg_clone.clone()]);
            assert_eq!(main_card.completed, vec![false]);

            let done_card = cards::read(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x26; 16],
                    operation: ReadCard::NAME.into(),
                    parameters: ReadCard {
                        space: sp_clone.clone(),
                        card: cd_clone,
                    },
                },
            )?
            .result;
            assert_eq!(done_card.titles, vec!["Готовая задача"]);
            assert_eq!(done_card.completed, vec![true]);

            let card_hist = card_history::history(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x27; 16],
                    operation: ReadCardHistory::NAME.into(),
                    parameters: ReadCardHistory {
                        space: sp_clone.clone(),
                        card: cm_clone.clone(),
                        after: None,
                        limit: 10,
                        expected: None,
                    },
                },
            )?
            .result;
            assert_eq!(card_hist.versions.len(), 2);
            assert_eq!(card_hist.versions[0].title, "Первая карточка v0.1.0");
            assert_eq!(card_hist.versions[0].description, init_clone);
            assert_eq!(
                card_hist.versions[1].title,
                "Карточка v0.1.0 после правки 😀"
            );

            assert!(ctx.read().sync_selection(&sp_clone, &peer_clone)?.selected);
            assert!(ctx.read().space_sync_control(&sp_clone)?.paused);

            let replayed = cards::create(
                ctx,
                &admin,
                &clock,
                &CommandRequest {
                    id: [5; 16],
                    operation: CreateCard::NAME.into(),
                    parameters: CreateCard {
                        space: sp_clone.clone(),
                        column: c1_clone,
                        card: cm_clone,
                        title: "Первая карточка v0.1.0".into(),
                        description: init_clone,
                    },
                },
            )?;
            assert!(replayed.replayed);
            assert_eq!(replayed.result.titles, vec!["Первая карточка v0.1.0"]);

            let denied = spaces::rename(
                ctx,
                &reader,
                &clock,
                &CommandRequest {
                    id: [0x28; 16],
                    operation: RenameSpace::NAME.into(),
                    parameters: RenameSpace {
                        space: sp_clone.clone(),
                        name: "Неавторизованное переименование".into(),
                        expected: space_version,
                    },
                },
            )
            .unwrap_err();
            assert_eq!(denied.code, ErrorCode::AccessDenied);

            let renamed = spaces::rename(
                ctx,
                &admin,
                &clock,
                &CommandRequest {
                    id: [0x29; 16],
                    operation: RenameSpace::NAME.into(),
                    parameters: RenameSpace {
                        space: sp_clone,
                        name: "ZeDone v0.1.0 после обновления".into(),
                        expected: space_version,
                    },
                },
            )?
            .result;
            assert_eq!(renamed.names, vec!["ZeDone v0.1.0 после обновления"]);
            Ok(renamed.version)
        })
        .await
        .unwrap();
    storage.shutdown().await.unwrap();

    let reopened = Storage::open(&path).await.unwrap();
    let sp_rev = space.clone();
    reopened
        .transact(move |ctx| {
            let admin = Credential(&[0x5a; 32]);
            let clock = FixedClock(1_766_060_011_000);
            let restored = spaces::rename(
                ctx,
                &admin,
                &clock,
                &CommandRequest {
                    id: [0x2a; 16],
                    operation: RenameSpace::NAME.into(),
                    parameters: RenameSpace {
                        space: sp_rev,
                        name: "ZeDone v0.1.0 Эталон 空間".into(),
                        expected: original_version,
                    },
                },
            )?
            .result;
            assert_eq!(restored.names, vec!["ZeDone v0.1.0 Эталон 空間"]);
            Ok(())
        })
        .await
        .unwrap();
    reopened.shutdown().await.unwrap();

    let future_path = root.path().join("v0.1.0-future.sqlite");
    fs::write(&future_path, V010_SQLITE).unwrap();
    let conn = Connection::open(&future_path).unwrap();
    conn.pragma_update(None, "user_version", 2).unwrap();
    conn.close().unwrap();
    let before = durable_files(&future_path);
    assert_eq!(
        Storage::open(&future_path).await.err(),
        Some(StorageError::UnsupportedSchema)
    );
    assert_eq!(durable_files(&future_path), before);
}
