use super::*;

#[tokio::test]
async fn updates_share_http_direct_cli_receipts_original_versions_and_fresh_rights() {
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
    let replay = direct(&service, "updates.execute", &configure, &secret).await;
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
        let r = direct(&service, "updates.execute", body, &key(&member)).await;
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
        json!({"action":"download","expected":vec![0;32],"extra":true}),
        json!({"action":"cancel_download","expected":vec![0;32],"extra":true}),
        json!({"action":"install","expected":vec![0;32],"extra":true}),
    ] {
        let body = request(5, "updates.execute", parameters);
        assert_eq!(
            post(&service, "updates.execute", &body, &secret).await["error"]["code"],
            "invalid_request"
        );
    }
    let current = post(&service, "updates.execute", &inspect, &secret).await;
    let cancel_idle = request(
        6,
        "updates.execute",
        json!({"action":"cancel_download","expected":current["result"]["version"]}),
    );
    let cancelled = post(&service, "updates.execute", &cancel_idle, &secret).await;
    assert_eq!(cancelled["status"], "ok");
    assert_eq!(cancelled["result"]["download"]["status"], "idle");
    assert_eq!(
        spaces::cli(&dir, &secret, "updates.execute", &cancel_idle)["replayed"],
        true
    );
    let install_conflict = request(
        7,
        "updates.execute",
        json!({"action":"install","expected":cancelled["result"]["version"]}),
    );
    assert_eq!(
        post(&service, "updates.execute", &install_conflict, &secret).await["error"]["code"],
        "conflict"
    );
    assert_eq!(
        direct(
            &service,
            "updates.execute",
            &install_conflict,
            &key(&member)
        )
        .await["error"]["code"],
        "access_denied"
    );
    storage.shutdown().await.unwrap();
}
