use super::*;

#[tokio::test]
async fn updates_share_http_ipc_cli_receipts_original_versions_and_fresh_rights() {
    let (dir, storage, service, admin, member) = setup().await;
    let secret = key(&admin);
    let inspect = request(1, "updates.execute", json!({"action":"inspect"}));
    let initial = post(&service, "updates.execute", &inspect, &secret).await;
    assert_eq!(initial["result"]["channel"], "stable");
    let configure = request(
        2,
        "updates.execute",
        json!({"action":"configure","automatic":false,"channel":"nightly","expected":initial["result"]["version"]}),
    );
    let changed = post(&service, "updates.execute", &configure, &secret).await;
    assert_eq!(changed["status"], "ok");
    let replay: Value =
        serde_json::from_str(&ipc::invoke(&service, "updates.execute", &configure, &secret).await)
            .unwrap();
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["result"], changed["result"]);
    assert_eq!(
        spaces::cli(&dir, &secret, "updates.execute", &configure),
        replay
    );
    assert_eq!(
        spaces::cli(&dir, &secret, "updates.execute", &inspect)["result"]["automatic"],
        false
    );
    let stale = request(
        3,
        "updates.execute",
        json!({"action":"configure","automatic":true,"channel":"stable","expected":initial["result"]["version"]}),
    );
    assert_eq!(
        spaces::cli(&dir, &secret, "updates.execute", &stale)["error"]["code"],
        "stale_state"
    );
    for body in [&inspect, &configure] {
        assert_eq!(
            post(&service, "updates.execute", body, &key(&member)).await["error"]["code"],
            "access_denied"
        );
        let r: Value = serde_json::from_str(
            &ipc::invoke(&service, "updates.execute", body, &key(&member)).await,
        )
        .unwrap();
        assert_eq!(r["error"]["code"], "access_denied");
        assert_eq!(
            spaces::cli(&dir, &key(&member), "updates.execute", body)["error"]["code"],
            "access_denied"
        );
    }
    let reverse = request(
        4,
        "updates.execute",
        json!({"action":"configure","automatic":false,"channel":"stable","expected":changed["result"]["version"]}),
    );
    assert_eq!(
        spaces::cli(&dir, &secret, "updates.execute", &reverse)["result"]["channel"],
        "stable"
    );
    for parameters in [
        json!({"action":"inspect","endpoint":"https://evil.invalid"}),
        json!({"action":"check","credential":"forged"}),
        json!({"action":"configure","automatic":false,"channel":"other","expected":vec![0;32]}),
    ] {
        let body = request(5, "updates.execute", parameters);
        assert_eq!(
            post(&service, "updates.execute", &body, &secret).await["error"]["code"],
            "invalid_request"
        );
    }
    storage.shutdown().await.unwrap();
}
