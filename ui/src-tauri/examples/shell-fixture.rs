#![forbid(unsafe_code)]
use std::sync::Arc;

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    if args.len() == 2 && args[0] == "--cleanup-devices" {
        use zedone_adapters::secrets::{SecretStore, Slot};
        let directory = std::path::Path::new(&args[1]);
        assert!(directory.join("host-namespace-v1").is_file());
        let namespace = zedone_adapters::device_host::namespace(directory).unwrap();
        let store = zedone_adapters::secrets::windows::WindowsSecrets::new(
            namespace,
            &directory.join("host-locks"),
        );
        for slot in [
            Slot::ChannelIdentity,
            Slot::PendingPairing,
            Slot::ConnectedPairing,
            Slot::OutgoingInvitation,
        ] {
            store.remove(slot).await.unwrap();
        }
        return;
    }
    assert_eq!(
        args.len(),
        2,
        "Expected --prepare and an empty test directory"
    );
    assert_eq!(args[0], "--prepare");
    let directory = std::path::Path::new(&args[1]);
    std::fs::create_dir_all(directory).unwrap();
    assert_eq!(
        std::fs::read_dir(directory).unwrap().count(),
        0,
        "Fixture refuses nonempty directory"
    );
    let storage = zedone_storage::Storage::open(directory.join("zedone.sqlite"))
        .await
        .unwrap();
    let access = Arc::new(zedone_storage::access::PendingAccess::generate().unwrap());
    let pending = access.clone();
    storage
        .timed_transact(move |ctx, _| ctx.bootstrap_access(&pending))
        .await
        .unwrap();
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    std::fs::write(
        directory.join("local-session.json"),
        serde_json::to_vec(&serde_json::json!({
            "subject": access.subject(),
            "key": key,
        }))
        .unwrap(),
    )
    .unwrap();
    storage.shutdown().await.unwrap();
}
