#![forbid(unsafe_code)]
use std::{future::Future, pin::Pin, sync::Arc};
use zedone_adapters::{
    Service,
    updates::{FeedResult, UpdateSource},
};
use zedone_core::updates::*;
use zedone_storage::{
    Storage,
    access::PendingAccess,
    updates::{UpdateBuild, UpdateFeed},
};

struct Source(std::path::PathBuf);
impl UpdateSource for Source {
    fn fetch(&self, _: Option<String>) -> Pin<Box<dyn Future<Output = FeedResult> + Send + '_>> {
        Box::pin(async move {
            match std::fs::read_to_string(&self.0).as_deref() {
                Ok("network") => Err((UpdateFailure::Network, 0)),
                Ok("current") => Ok(UpdateFeed {
                    stable: None,
                    nightly: None,
                    etag: None,
                    unchanged: false,
                }),
                _ => Ok(UpdateFeed {
                    stable: Some(UpdateRelease {
                        version: "0.2.0.1".into(),
                        channel: UpdateChannel::Stable,
                        url: "https://github.com/Zeyafix/zedone/releases/tag/v0.2.0.1".into(),
                    }),
                    nightly: Some(UpdateRelease {
                        version: "0.3.0.1".into(),
                        channel: UpdateChannel::Nightly,
                        url: "https://github.com/Zeyafix/zedone/releases/tag/nightly-v0.3.0.1"
                            .into(),
                    }),
                    etag: None,
                    unchanged: false,
                }),
            }
        })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    assert_eq!(args.len(), 1);
    let directory = std::path::PathBuf::from(&args[0]);
    std::fs::create_dir_all(&directory).unwrap();
    let storage = Storage::open(directory.join("zedone.sqlite"))
        .await
        .unwrap();
    if !directory.join("local-session.json").exists() {
        let access = Arc::new(PendingAccess::generate().unwrap());
        let a = access.clone();
        storage
            .timed_transact(move |ctx, _| ctx.bootstrap_access(&a))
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
            serde_json::to_vec(&serde_json::json!({"subject":access.subject(),"key":key})).unwrap(),
        )
        .unwrap();
        let request = |id, parameters| zedone_core::wire::CommandRequest {
            id: [id; 16],
            operation: "updates.execute".into(),
            parameters,
        };
        let state = storage
            .update_command(
                access.credential().0.to_vec(),
                request(1, UpdateCommand::Inspect {}),
                UpdateBuild::default(),
            )
            .await
            .unwrap()
            .result;
        storage
            .update_command(
                access.credential().0.to_vec(),
                request(
                    2,
                    UpdateCommand::Configure {
                        automatic: false,
                        channel: UpdateChannel::Stable,
                        expected: state.version,
                    },
                ),
                UpdateBuild::default(),
            )
            .await
            .unwrap();
    }
    let build = UpdateBuild {
        version: "0.1.0.1".into(),
        channel: "stable".into(),
    };
    let service =
        Service::new(storage).with_updates(build, Arc::new(Source(directory.join("source"))));
    let shell = zedone_shell::Shell::new(Some(service), directory.join("local-session.json"));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    println!("http://{address}");
    axum::serve(listener, zedone_shell::web::router(shell, address))
        .await
        .unwrap();
}
