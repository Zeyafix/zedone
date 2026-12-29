use super::cards::{creation, setup_cards};
use super::spaces::{cli, sid};
use super::*;

async fn same(service: &Service, secret: &str, op: &str, body: &str) -> Value {
    let first = post(service, op, body, secret).await;
    assert_eq!(first["status"], "ok", "{first}");
    let mut replay = first.clone();
    replay["replayed"] = json!(!is_read_operation(op));
    assert_eq!(direct(service, op, body, secret).await, replay);
    first["result"].clone()
}

#[tokio::test]
async fn tag_lifecycle_and_assignment_share_real_http_cli_direct_and_restart_receipts() {
    let (dir, storage, service, admin) = setup_cards().await;
    let secret = key(&admin);
    let c = same(&service, &secret, "card.create", &creation()).await;
    let t = same(
        &service,
        &secret,
        "tag.create",
        &request(
            2,
            "tag.create",
            json!({"space":sid(1),"tag":sid(4),"name":" Работа 😀 "}),
        ),
    )
    .await;
    let assigned = same(
        &service,
        &secret,
        "card.set_tag",
        &request(
            3,
            "card.set_tag",
            json!({"space":sid(1),"card":sid(3),"tag":sid(4),"present":true,"expected":c["version"],"expected_tag":t["version"]}),
        ),
    )
    .await;
    assert_eq!(assigned["tags"], json!([sid(4)]));
    let t = same(
        &service,
        &secret,
        "tag.read",
        &request(4, "tag.read", json!({"space":sid(1),"tag":sid(4)})),
    )
    .await;
    let renamed = same(
        &service,
        &secret,
        "tag.rename",
        &request(
            5,
            "tag.rename",
            json!({"space":sid(1),"tag":sid(4),"name":"Личное","expected":t["version"]}),
        ),
    )
    .await;
    assert_eq!(renamed["names"], json!(["Личное"]));
    let list = same(
        &service,
        &secret,
        "tag.list",
        &request(
            6,
            "tag.list",
            json!({"space":sid(1),"include_deleted":false}),
        ),
    )
    .await;
    assert_eq!(list["tags"], json!([renamed.clone()]));
    let c = same(
        &service,
        &secret,
        "card.read",
        &request(7, "card.read", json!({"space":sid(1),"card":sid(3)})),
    )
    .await;
    let removed = same(
        &service,
        &secret,
        "card.set_tag",
        &request(
            8,
            "card.set_tag",
            json!({"space":sid(1),"card":sid(3),"tag":sid(4),"present":false,"expected":c["version"],"expected_tag":renamed["version"]}),
        ),
    )
    .await;
    assert_eq!(removed["tags"], json!([]));
    let t = same(
        &service,
        &secret,
        "tag.read",
        &request(9, "tag.read", json!({"space":sid(1),"tag":sid(4)})),
    )
    .await;
    let body = request(
        10,
        "tag.delete",
        json!({"space":sid(1),"tag":sid(4),"expected":t["version"]}),
    );
    let deleted = same(&service, &secret, "tag.delete", &body).await;
    assert_eq!(deleted["state"], "deleted");
    storage.shutdown().await.unwrap();
    let expected_replay = json!({"status":"ok","replayed":true,"result":deleted});
    assert_eq!(cli(&dir, &secret, "tag.delete", &body), expected_replay);
    let storage = Storage::open(dir.path().join("device.db")).await.unwrap();
    let service = Service::new(storage.clone());
    assert_eq!(
        post(&service, "tag.delete", &body, &secret).await,
        expected_replay
    );
    let recreated = same(
        &service,
        &secret,
        "tag.create",
        &request(
            11,
            "tag.create",
            json!({"space":sid(1),"tag":sid(5),"name":"Личное"}),
        ),
    )
    .await;
    assert_ne!(recreated["tag"], deleted["tag"]);
    let c = post(
        &service,
        "card.read",
        &request(12, "card.read", json!({"space":sid(1),"card":sid(3)})),
        &secret,
    )
    .await;
    assert_eq!(c["result"]["tags"], json!([]));
    storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn tag_commands_reject_malformed_fields_and_stale_conditions_on_every_adapter() {
    let (dir, _storage, service, admin) = setup_cards().await;
    let secret = key(&admin);
    post(&service, "card.create", &creation(), &secret).await;
    let t = post(
        &service,
        "tag.create",
        &request(
            2,
            "tag.create",
            json!({"space":sid(1),"tag":sid(4),"name":"Все"}),
        ),
        &secret,
    )
    .await;
    for (op, params, code) in [
        (
            "tag.create",
            json!({"space":sid(1),"tag":sid(5),"name":" ВСЕ "}),
            "conflict",
        ),
        (
            "tag.create",
            json!({"space":sid(1),"tag":sid(5),"name":"\u{2003}"}),
            "invalid_request",
        ),
        (
            "tag.read",
            json!({"space":sid(1),"tag":sid(4),"extra":true}),
            "invalid_request",
        ),
        (
            "tag.list",
            json!({"space":sid(1),"include_deleted":"false"}),
            "invalid_request",
        ),
        (
            "tag.rename",
            json!({"space":sid(1),"tag":sid(4),"name":"New","expected":vec![0;32]}),
            "stale_state",
        ),
        (
            "tag.delete",
            json!({"space":sid(1),"tag":sid(4),"expected":vec![0;32]}),
            "stale_state",
        ),
        (
            "card.set_tag",
            json!({"space":sid(1),"card":sid(3),"tag":sid(4),"present":"true","expected":vec![0;32],"expected_tag":t["result"]["version"]}),
            "invalid_request",
        ),
        (
            "tag.restore",
            json!({"space":sid(1),"tag":sid(4)}),
            "invalid_request",
        ),
        (
            "card.inspect_tags",
            json!({"space":sid(1),"card":sid(3),"extra":true}),
            "invalid_request",
        ),
        (
            "card.resolve_tag",
            json!({"space":sid(1),"card":sid(3),"tag":sid(4),"present":true,"expected":vec![0;32],"expected_tag":t["result"]["version"]}),
            "stale_state",
        ),
        (
            "tag.resolve_names",
            json!({"space":sid(1),"tag":sid(4),"names":[{"tag":sid(4),"name":"New","expected":t["result"]["version"]}]}),
            "conflict",
        ),
        (
            "tag.resolve_deletion",
            json!({"space":sid(1),"tag":sid(4),"keep":true,"expected":vec![0;32]}),
            "stale_state",
        ),
        (
            "tag.resolve_deletion",
            json!({"space":sid(1),"tag":sid(4),"keep":"true","expected":t["result"]["version"]}),
            "invalid_request",
        ),
        (
            "tag.resolve_deletion",
            json!({"space":sid(1),"tag":sid(4),"keep":false,"expected":t["result"]["version"]}),
            "conflict",
        ),
    ] {
        let body = request(3, op, params);
        let expected = json!({"status":"error","error":{"code":code}});
        assert_eq!(post(&service, op, &body, &secret).await, expected);
        assert_eq!(direct(&service, op, &body, &secret).await, expected);
    }
    assert_eq!(
        cli(
            &dir,
            &secret,
            "tag.create",
            &request(
                3,
                "tag.create",
                json!({"space":sid(1),"tag":sid(5),"name":" ВСЕ "})
            )
        ),
        json!({"status":"error","error":{"code":"conflict"}})
    );
}

#[tokio::test]
async fn tag_collision_decisions_share_successful_http_direct_cli_and_original_receipts() {
    use zedone_core::{
        cards::CardStore,
        tags::{CreateTag, SetCardTag, TagStore},
    };
    let (dir, db, service, admin) = setup_cards().await;
    let secret = key(&admin);
    post(&service, "card.create", &creation(), &secret).await;
    common::seed_sync_conflict(
        &db,
        &admin,
        &sid(1),
        &sid(9),
        |tx| {
            for (tag, name) in [(4, "Work"), (5, "Home"), (6, "Deleted")] {
                tx.create_tag(&CreateTag {
                    space: sid(1),
                    tag: sid(tag),
                    name: name.into(),
                })?;
            }
            let c = tx.card_snapshot(&sid(1), &sid(3))?;
            let t = tx.tag_snapshot(&sid(1), &sid(6))?;
            tx.set_card_tag(&SetCardTag {
                space: sid(1),
                card: sid(3),
                tag: sid(6),
                present: true,
                expected: c.version,
                expected_tag: t.version,
            })?;
            Ok(())
        },
        |tx| {
            tx.rename_tag(&sid(1), &sid(5), " Important ")?;
            let c = tx.card_snapshot(&sid(1), &sid(3))?;
            let t = tx.tag_snapshot(&sid(1), &sid(6))?;
            tx.set_card_tag(&SetCardTag {
                space: sid(1),
                card: sid(3),
                tag: sid(6),
                present: true,
                expected: c.version,
                expected_tag: t.version,
            })?;
            Ok(())
        },
        |tx| {
            tx.rename_tag(&sid(1), &sid(4), "Important")?;
            tx.delete_tag(&sid(1), &sid(6))?;
            Ok(())
        },
    )
    .await;
    let mut names = Vec::new();
    for (tag, name) in [(4, "Все"), (5, "Всё")] {
        let t = same(
            &service,
            &secret,
            "tag.read",
            &request(40 + tag, "tag.read", json!({"space":sid(1),"tag":sid(tag)})),
        )
        .await;
        names.push(json!({"tag":sid(tag),"name":name,"expected":t["version"]}));
    }
    let result = same(
        &service,
        &secret,
        "tag.resolve_names",
        &request(
            50,
            "tag.resolve_names",
            json!({"space":sid(1),"tag":sid(4),"names":names}),
        ),
    )
    .await;
    assert!(
        result["tags"]
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["state"] == "active")
    );
    let t = same(
        &service,
        &secret,
        "tag.read",
        &request(51, "tag.read", json!({"space":sid(1),"tag":sid(6)})),
    )
    .await;
    assert_eq!(t["deletion_conflict"], true);
    let resolve_deletion = request(
        52,
        "tag.resolve_deletion",
        json!({"space":sid(1),"tag":sid(6),"keep":true,"expected":t["version"]}),
    );
    let chosen = same(&service, &secret, "tag.resolve_deletion", &resolve_deletion).await;
    assert_eq!(chosen["state"], "active");
    assert!(chosen.get("deletion_conflict").is_none());
    assert_eq!(
        cli(&dir, &secret, "tag.resolve_deletion", &resolve_deletion),
        json!({"status":"ok","replayed":true,"result":chosen})
    );
    let c = same(
        &service,
        &secret,
        "card.read",
        &request(53, "card.read", json!({"space":sid(1),"card":sid(3)})),
    )
    .await;
    assert_eq!(c["state"], "active");
    assert_eq!(c["tags"], json!([sid(6)]));
}
