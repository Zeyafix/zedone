#![forbid(unsafe_code)]
use std::{path::Path, sync::Arc};
use zedone_core::{
    cards::{CardStore, CreateCard},
    columns::ColumnStore,
    spaces::SpaceStore,
};
use zedone_storage::{Storage, access::PendingAccess};

async fn seed(path: &Path, label: &str) -> (Storage, Arc<PendingAccess>) {
    let db = Storage::open(path).await.unwrap();
    let access = Arc::new(PendingAccess::generate().unwrap());
    let boot = access.clone();
    let label = label.to_owned();
    db.transact(move |ctx| {
        ctx.bootstrap_access(&boot)?;
        ctx.create_space(&"1".repeat(32), &label, boot.subject())?;
        ctx.create_column(&"1".repeat(32), &"2".repeat(32), "Сохранить")?;
        ctx.create_card(
            &CreateCard {
                space: "1".repeat(32),
                column: "2".repeat(32),
                card: "3".repeat(32),
                title: "Карточка до очистки ё🙂".into(),
                description: "Сохранить при отказе и при очистке только копий.".into(),
            },
            boot.subject(),
            &"4".repeat(32),
        )?;
        Ok(())
    })
    .await
    .unwrap();
    db.daily_tick(true).await.unwrap();
    (db, access)
}
async fn prepare(directory: &Path) {
    std::fs::create_dir_all(directory).unwrap();
    let marker = directory.join("cleanup-fixture-v1");
    if marker.exists() {
        assert_eq!(std::fs::read(marker).unwrap(), b"isolated cleanup fixture");
        return;
    }
    assert_eq!(
        std::fs::read_dir(directory).unwrap().count(),
        0,
        "Fixture refuses nonempty directories"
    );
    let (db, access) = seed(&directory.join("zedone.sqlite"), "До очистки").await;
    let key = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    std::fs::write(
        directory.join("local-session.json"),
        serde_json::to_vec(&serde_json::json!({"subject":access.subject(),"key":key})).unwrap(),
    )
    .unwrap();
    let backups = directory.join("zedone.sqlite.backups");
    let copy = std::fs::read_dir(&backups)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    std::fs::write(
        copy.join("foreign.txt"),
        b"foreign content inside owned directory",
    )
    .unwrap();
    std::fs::copy(
        copy.join("space.bin"),
        directory.join("manual-export.zedone"),
    )
    .unwrap();
    db.shutdown().await.unwrap();
    let other = directory.join("other-device");
    std::fs::create_dir(&other).unwrap();
    let (db, _) = seed(&other.join("zedone.sqlite"), "Другое устройство").await;
    db.shutdown().await.unwrap();
    let foreign = std::fs::read_dir(other.join("zedone.sqlite.backups"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.is_dir())
        .unwrap();
    let target = backups.join(foreign.file_name().unwrap());
    std::fs::create_dir(&target).unwrap();
    for name in ["space.bin", "commit.json"] {
        std::fs::copy(foreign.join(name), target.join(name)).unwrap();
    }
    std::fs::write(marker, b"isolated cleanup fixture").unwrap();
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    assert_eq!(args.len(), 2);
    assert!(args[0] == "--prepare" || args[0] == "--serve");
    let directory = Path::new(&args[1]);
    prepare(directory).await;
    if args[0] == "--prepare" {
        return;
    }
    let shell = zedone_shell::open_shell(directory).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    println!("http://{address}");
    axum::serve(listener, zedone_shell::web::router(shell, address))
        .await
        .unwrap();
}
