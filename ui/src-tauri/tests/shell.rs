#![forbid(unsafe_code)]
use axum::{
    body::{Body, to_bytes},
    http::Request,
};
use serde_json::{Value, json};
use tower::ServiceExt;
use zedone_shell::{Session, Shell};

#[tokio::test]
async fn new_application_host_finishes_saved_editing_series_before_exposing_service() {
    let dir = tempfile::tempdir().unwrap();
    let storage = zedone_storage::Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = zedone_storage::access::PendingAccess::generate().unwrap();
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    storage
        .transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .unwrap();
    let service = zedone_adapters::Service::new(storage.clone());
    let space = "1".repeat(32);
    let column = "2".repeat(32);
    let card = "3".repeat(32);
    async fn call(
        service: &zedone_adapters::Service,
        key: &str,
        id: u8,
        operation: &str,
        parameters: Value,
    ) -> Value {
        let result = serde_json::to_value(
            service
                .dispatch(
                    operation,
                    json!({"id":vec![id;16],"operation":operation,"parameters":parameters})
                        .to_string()
                        .as_bytes(),
                    key,
                )
                .await,
        )
        .unwrap();
        assert_eq!(result["status"], "ok");
        result["result"].clone()
    }
    call(
        &service,
        &key,
        1,
        "space.create",
        json!({"space":space,"name":"Board"}),
    )
    .await;
    call(
        &service,
        &key,
        2,
        "column.create",
        json!({"space":space,"column":column,"name":"Column"}),
    )
    .await;
    let first = call(
        &service,
        &key,
        3,
        "card.create",
        json!({"space":space,"column":column,"card":card,"title":"Initial","description":""}),
    )
    .await;
    call(
        &service,
        &key,
        4,
        "card.begin_editing",
        json!({"space":space,"card":card,"expected":first["version"]}),
    )
    .await;
    let saved = call(&service,&key,5,"card.autosave",json!({"space":space,"card":card,"session":"04".repeat(16),"title":"Last saved title","description":"Last saved description","expected":first["version"]})).await;
    storage.shutdown().await.unwrap();
    drop(service);
    let shell = zedone_shell::open_shell(dir.path()).await;
    let service = shell.service.as_ref().unwrap();
    assert_eq!(
        call(
            service,
            &key,
            6,
            "card.read",
            json!({"space":space,"card":card})
        )
        .await,
        saved
    );
    let history = call(
        service,
        &key,
        7,
        "card.history",
        json!({"space":space,"card":card,"after":null,"limit":100,"expected":null}),
    )
    .await;
    assert_eq!(history["versions"].as_array().unwrap().len(), 2);
    assert_eq!(history["versions"][1]["title"], "Last saved title");
    assert_eq!(
        history["versions"][1]["description"],
        "Last saved description"
    );
}

#[tokio::test]
async fn session_never_grants_access_or_swallows_corrupt_configuration() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("local-session.json");
    let shell = zedone_shell::open_shell(dir.path()).await;
    assert!(matches!(shell.session(), Session::Unconfigured));
    for bytes in [
        "{}".to_string(),
        "{".to_string(),
        "x".repeat(4097),
        json!({"subject":"a".repeat(32),"key":"b".repeat(64),"extra":true}).to_string(),
    ] {
        std::fs::write(&path, bytes).unwrap();
        assert!(matches!(shell.session(), Session::Unavailable));
    }
    std::fs::write(
        &path,
        json!({"subject":"a".repeat(32), "key":"b".repeat(64)}).to_string(),
    )
    .unwrap();
    assert!(matches!(shell.session(), Session::Configured { .. }));
    let response = shell
        .service
        .as_ref()
        .unwrap()
        .dispatch(
            "space.list",
            json!({
                "id":vec![1;16],"operation":"space.list","parameters":{"include_trashed":false}
            })
            .to_string()
            .as_bytes(),
            &"b".repeat(64),
        )
        .await;
    let value = serde_json::to_value(response).unwrap();
    assert_eq!(value["error"]["code"], "access_denied");
    std::fs::remove_file(path).unwrap();
    assert!(matches!(shell.session(), Session::Unconfigured));
    assert!(matches!(
        Shell::new(None, dir.path().join("missing")).session(),
        Session::Unavailable
    ));
}

#[tokio::test]
async fn embedded_host_rejects_foreign_pages_hosts_and_arbitrary_files() {
    let dir = tempfile::tempdir().unwrap();
    let app = zedone_shell::web::router(
        zedone_shell::open_shell(dir.path()).await,
        "127.0.0.1:12345".parse().unwrap(),
    );
    for (uri, host, origin, site) in [
        ("/host/session", "evil.test", None, None),
        (
            "/host/session",
            "127.0.0.1:12345",
            Some("https://evil.test"),
            None,
        ),
        ("/host/session", "127.0.0.1:12345", None, Some("cross-site")),
        ("/host/session", "127.0.0.1:12345", None, Some("same-site")),
        ("/host/devices/host.start", "evil.test", None, None),
        (
            "/host/devices/offer.read",
            "127.0.0.1:12345",
            Some("https://evil.test"),
            None,
        ),
    ] {
        let mut request = Request::get(uri).header("host", host);
        if let Some(origin) = origin {
            request = request.header("origin", origin);
        }
        if let Some(site) = site {
            request = request.header("sec-fetch-site", site);
        }
        assert_eq!(
            app.clone()
                .oneshot(request.body(Body::empty()).unwrap())
                .await
                .unwrap()
                .status(),
            403
        );
    }
    for key in [None, Some("not-a-key")] {
        let mut request = Request::post("/host/devices/host.start")
            .header("host", "127.0.0.1:12345")
            .header("content-type", "application/json");
        if let Some(key) = key {
            request = request.header("authorization", format!("Bearer {key}"));
        }
        let response = app
            .clone()
            .oneshot(
                request
                    .body(Body::from(r#"{"address":"127.0.0.1:0"}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        let value: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(value["status"], "error");
    }
    for (uri, content_type) in [
        ("/", "text/html; charset=utf-8"),
        ("/app.js", "text/javascript; charset=utf-8"),
        ("/index.css", "text/css; charset=utf-8"),
        ("/legal/LICENSE.txt", "text/plain; charset=utf-8"),
        ("/legal/CC-BY-NC-SA-4.0.txt", "text/plain; charset=utf-8"),
        (
            "/legal/THIRD_PARTY_NOTICES.txt",
            "text/plain; charset=utf-8",
        ),
        ("/legal/ANDROID-SERVICES.txt", "text/plain; charset=utf-8"),
        ("/host/session", "application/json"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::get(uri)
                    .header("host", "127.0.0.1:12345")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(response.headers()["content-type"], content_type);
        assert_eq!(response.headers()["cache-control"], "no-store");
        assert_eq!(
            response.headers()["cross-origin-resource-policy"],
            "same-origin"
        );
        assert!(
            response.headers()["content-security-policy"]
                .to_str()
                .unwrap()
                .contains("frame-ancestors 'none'")
        );
        if uri == "/host/session" {
            let body: Value =
                serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap())
                    .unwrap();
            assert_eq!(body, json!({"status":"unconfigured"}));
        }
    }
    let response = app
        .oneshot(
            Request::get("/../local-session.json")
                .header("host", "127.0.0.1:12345")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let body: Value =
        serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(body["error"]["code"], "invalid_request");
}

#[tokio::test]
async fn client_state_host_bridge_enforces_auth_origin_and_roundtrips_bundle() {
    use std::{collections::BTreeMap, sync::Arc};
    use zedone_adapters::PendingDelivery;
    use zedone_core::{
        access_commands::{AccessMode, AccessScope, IssueAccess, SpacesKind, SpacesScope},
        cards::CreateCard,
        columns::CreateColumn,
        command::Command,
        snapshots::ImportSpace,
        spaces::CreateSpace,
        wire::{CommandRequest, CommandResponse},
    };
    use zedone_storage::client_state::{
        ClientScope, ClientStateBundle, EditorDraft, HandoffSource, HandoffSourceKind,
        PendingIntention,
    };

    let dir = tempfile::tempdir().unwrap();
    let db = zedone_storage::Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = zedone_storage::access::PendingAccess::generate().unwrap();
    let subject = access.subject().to_owned();
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    db.transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .unwrap();
    db.shutdown().await.unwrap();

    let shell = Arc::new(zedone_shell::open_shell(dir.path()).await);
    let client = shell.command_client();
    let space = "11".repeat(16);
    let column = "22".repeat(16);
    let card = "33".repeat(16);
    assert!(matches!(
        client
            .execute(
                [1; 16],
                CreateSpace {
                    space: space.clone(),
                    name: "Host Board".to_owned(),
                },
                &key,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    assert!(matches!(
        client
            .execute(
                [2; 16],
                CreateColumn {
                    space: space.clone(),
                    column: column.clone(),
                    name: "Todo".to_owned(),
                },
                &key,
            )
            .await,
        CommandResponse::Ok(_)
    ));
    let card_snap = match client
        .execute(
            [3; 16],
            CreateCard {
                space: space.clone(),
                column: column.clone(),
                card: card.clone(),
                title: "Base".to_owned(),
                description: "Desc".to_owned(),
            },
            &key,
        )
        .await
    {
        CommandResponse::Ok(ok) => ok.result,
        CommandResponse::Error(err) => panic!("seed card failed: {err:?}"),
    };

    let other = zedone_storage::access::PendingAccess::generate().unwrap();
    let other_key: String = other
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let mut granted = BTreeMap::new();
    granted.insert(space.clone(), AccessMode::ReadWrite);
    assert!(matches!(
        client
            .execute(
                [4; 16],
                IssueAccess {
                    subject: other.subject().to_owned(),
                    verifier: other.registration_verifier(),
                    scope: AccessScope::Spaces(SpacesScope {
                        kind: SpacesKind::Spaces,
                        spaces: granted,
                    }),
                    expires_at_unix_ms: None,
                },
                &key,
            )
            .await,
        CommandResponse::Ok(_)
    ));

    let app = zedone_shell::web::shared_router(shell.clone(), "127.0.0.1:12345".parse().unwrap());

    for (host, origin, site) in [
        ("evil.test", None, None),
        ("127.0.0.1:12345", Some("https://evil.test"), None),
        ("127.0.0.1:12345", None, Some("cross-site")),
    ] {
        let mut req = Request::get("/host/client-state/status")
            .header("host", host)
            .header("authorization", format!("Bearer {key}"));
        if let Some(origin) = origin {
            req = req.header("origin", origin);
        }
        if let Some(site) = site {
            req = req.header("sec-fetch-site", site);
        }
        assert_eq!(
            app.clone()
                .oneshot(req.body(Body::empty()).unwrap())
                .await
                .unwrap()
                .status(),
            403
        );
    }

    for auth in [None, Some("Basic nope"), Some(&"0".repeat(64))] {
        let mut req = Request::get("/host/client-state/status").header("host", "127.0.0.1:12345");
        if let Some(value) = auth {
            let header = if value.contains(' ') {
                value.to_owned()
            } else {
                format!("Bearer {value}")
            };
            req = req.header("authorization", header);
        }
        let response = app
            .clone()
            .oneshot(req.body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), 403);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body, json!({"status":"error","code":"access_denied"}));
    }

    let bad_ct = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/import")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "text/plain")
                .body(Body::from("{}"))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(bad_ct.status(), 400);

    let status_res = app
        .clone()
        .oneshot(
            Request::get("/host/client-state/status")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(status_res.status(), 200);
    let status_json: Value =
        serde_json::from_slice(&to_bytes(status_res.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(status_json["status"], "ok");
    let scope: ClientScope =
        serde_json::from_value(status_json["result"]["scope"].clone()).unwrap();
    assert_eq!(scope.subject, subject);
    assert_eq!(scope.channel, "development");
    assert_eq!(status_json["result"]["handoff"]["phase"], "not_attempted");

    let unavail_res = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/unavailable")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"source_kind":"windows_browser","reason":"profile_locked"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(unavail_res.status(), 200);
    let unavail_json: Value =
        serde_json::from_slice(&to_bytes(unavail_res.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(unavail_json["result"]["phase"], "source_unavailable");

    let skip_res = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/skip")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(json!({"reason":"deferred"}).to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(skip_res.status(), 200);
    let skip_json: Value =
        serde_json::from_slice(&to_bytes(skip_res.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(skip_json["result"]["phase"], "explicitly_skipped");

    let cmd_bytes = [0x91; 16];
    let cmd_id: String = cmd_bytes.iter().map(|b| format!("{b:02x}")).collect();
    let large_cmd_bytes = [0x92; 16];
    let large_cmd_id: String = large_cmd_bytes.iter().map(|b| format!("{b:02x}")).collect();
    let draft = EditorDraft {
        id: "aa".repeat(16),
        subject: subject.clone(),
        space: space.clone(),
        card: card.clone(),
        version: card_snap.version,
        title: "Host bridged draft".to_owned(),
        description: "Body".to_owned(),
        saved_title: "Base".to_owned(),
        saved_description: "Desc".to_owned(),
    };
    let intention_small = PendingIntention {
        namespace: "shell".to_owned(),
        id: cmd_id.clone(),
        subject: subject.clone(),
        operation: CreateSpace::NAME.to_owned(),
        body: serde_json::to_string(&CommandRequest {
            id: cmd_bytes,
            operation: CreateSpace::NAME.to_owned(),
            parameters: CreateSpace {
                space: "99".repeat(16),
                name: "Bridged Space".to_owned(),
            },
        })
        .unwrap(),
    };
    let intention_large = PendingIntention {
        namespace: "shell".to_owned(),
        id: large_cmd_id.clone(),
        subject: subject.clone(),
        operation: ImportSpace::NAME.to_owned(),
        body: serde_json::to_string(&CommandRequest {
            id: large_cmd_bytes,
            operation: ImportSpace::NAME.to_owned(),
            parameters: ImportSpace {
                archive: Some("00".repeat(40_000)),
                upload: None,
            },
        })
        .unwrap(),
    };
    let bundle = ClientStateBundle::build(
        scope.clone(),
        HandoffSource {
            kind: HandoffSourceKind::WindowsBrowser,
            origin: Some("http://127.0.0.1:12345".to_owned()),
            cleanup_epoch: Some("epoch-host".to_owned()),
        },
        vec![draft.clone()],
        vec![intention_small, intention_large],
    )
    .unwrap();
    let bundle_bytes = bundle.to_json_bytes().unwrap();
    assert!(bundle_bytes.len() > zedone_adapters::MAX_REQUEST_BYTES);

    let wrong_identity = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/import")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {other_key}"))
                .header("content-type", "application/json")
                .body(Body::from(bundle_bytes.clone()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(wrong_identity.status(), 409);
    let wrong_json: Value =
        serde_json::from_slice(&to_bytes(wrong_identity.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(wrong_json["code"], "identity_changed");

    let import_res = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/import")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(bundle_bytes))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(import_res.status(), 200);
    let import_json: Value =
        serde_json::from_slice(&to_bytes(import_res.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(import_json["result"]["verified"], true);
    assert_eq!(import_json["result"]["replayed"], false);
    assert_eq!(import_json["result"]["drafts_imported"], 1);
    assert_eq!(import_json["result"]["intentions_imported"], 2);

    let verify_res = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/verify")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"bundle_sha256": bundle.sha256}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(verify_res.status(), 200);
    let verify_json: Value =
        serde_json::from_slice(&to_bytes(verify_res.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(verify_json["result"]["verified"], true);
    assert_eq!(verify_json["result"]["source_cleaned"], false);

    let cleaned_res = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/cleaned")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"bundle_sha256": bundle.sha256}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(cleaned_res.status(), 200);
    let cleaned_json: Value =
        serde_json::from_slice(&to_bytes(cleaned_res.into_body(), 8192).await.unwrap()).unwrap();
    assert_eq!(cleaned_json["result"]["source_cleaned"], true);

    let export_res = app
        .clone()
        .oneshot(
            Request::post("/host/client-state/export")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"source_kind":"user_export","origin":null}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(export_res.status(), 200);
    let export_json: Value =
        serde_json::from_slice(&to_bytes(export_res.into_body(), 512 * 1024).await.unwrap())
            .unwrap();
    let exported: ClientStateBundle =
        serde_json::from_value(export_json["result"].clone()).unwrap();
    exported.verify_integrity().unwrap();
    assert_eq!(exported.drafts, vec![draft]);
    assert_eq!(exported.intentions.len(), 2);

    let delivered = shell
        .local_client_state()
        .unwrap()
        .deliver_pending(&scope, "shell", &cmd_id, &subject, &key)
        .await
        .unwrap();
    assert!(matches!(
        delivered,
        PendingDelivery::Completed {
            replayed: false,
            ..
        }
    ));

    shell.shutdown().await.unwrap();
}

#[tokio::test]
async fn agent_router_omits_web_bundle_and_blocks_browser_origins() {
    let dir = tempfile::tempdir().unwrap();
    let db = zedone_storage::Storage::open(dir.path().join("zedone.sqlite"))
        .await
        .unwrap();
    let access = zedone_storage::access::PendingAccess::generate().unwrap();
    let key: String = access
        .credential()
        .0
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    db.transact(move |ctx| ctx.bootstrap_access(&access))
        .await
        .unwrap();
    db.shutdown().await.unwrap();

    let shell = std::sync::Arc::new(zedone_shell::open_shell(dir.path()).await);
    let app = zedone_shell::web::agent_router(shell.clone(), "127.0.0.1:12345".parse().unwrap());

    for uri in ["/", "/app.js", "/index.css", "/host/session"] {
        let response = app
            .clone()
            .oneshot(
                Request::get(uri)
                    .header("host", "127.0.0.1:12345")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        let body: Value =
            serde_json::from_slice(&to_bytes(response.into_body(), 4096).await.unwrap()).unwrap();
        assert_eq!(body["error"]["code"], "invalid_request");
    }

    for (host, origin, site) in [
        ("evil.test", None, None),
        ("127.0.0.1:12345", Some("http://127.0.0.1:12345"), None),
        ("127.0.0.1:12345", Some("https://evil.test"), None),
        ("127.0.0.1:12345", None, Some("same-origin")),
        ("127.0.0.1:12345", None, Some("cross-site")),
    ] {
        let mut req = Request::post("/v1/commands/space.list")
            .header("host", host)
            .header("authorization", format!("Bearer {key}"))
            .header("content-type", "application/json");
        if let Some(origin) = origin {
            req = req.header("origin", origin);
        }
        if let Some(site) = site {
            req = req.header("sec-fetch-site", site);
        }
        assert_eq!(
            app.clone()
                .oneshot(
                    req.body(Body::from(
                        json!({"id": vec![1u8; 16], "operation": "space.list", "parameters": {"include_trashed": false}}).to_string()
                    ))
                    .unwrap(),
                )
                .await
                .unwrap()
                .status(),
            403
        );
    }

    let ok_res = app
        .clone()
        .oneshot(
            Request::post("/v1/commands/space.list")
                .header("host", "127.0.0.1:12345")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"id": vec![2u8; 16], "operation": "space.list", "parameters": {"include_trashed": false}}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_res.status(), 200);
    let ok_body: Value =
        serde_json::from_slice(&to_bytes(ok_res.into_body(), 4096).await.unwrap()).unwrap();
    assert_eq!(ok_body["status"], "ok");

    shell.shutdown().await.unwrap();
}
