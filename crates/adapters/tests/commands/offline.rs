use super::cards::{creation, setup_cards};
use super::spaces::{cli, sid};
use super::*;

struct Board {
    dir: TempDir,
    storage: Storage,
    service: Service,
    secret: String,
    id: u8,
    first: usize,
    entries: usize,
    receipts: Vec<(String, String, Value)>,
}
impl Board {
    async fn new(first: usize) -> Self {
        Self::open_with_entries(first, 2).await
    }
    async fn with_cli(first: usize) -> Self {
        Self::open_with_entries(first, 3).await
    }
    async fn open_with_entries(first: usize, entries: usize) -> Self {
        let (dir, storage, service, admin) = setup_cards().await;
        let secret = key(&admin);
        let created = post(&service, "card.create", &creation(), &secret).await;
        assert_eq!(created["status"], "ok");
        Self {
            dir,
            storage,
            service,
            secret,
            id: 2,
            first,
            entries,
            receipts: vec![],
        }
    }
    async fn deliver(&self, entry: usize, op: &str, body: &str) -> Value {
        match entry % self.entries {
            0 => post(&self.service, op, body, &self.secret).await,
            1 => direct(&self.service, op, body, &self.secret).await,
            _ => cli(&self.dir, &self.secret, op, body),
        }
    }
    async fn call(&mut self, op: &str, p: Value) -> Value {
        let body = request(self.id, op, p);
        self.id += 1;
        let response = self.deliver(self.first, op, &body).await;
        self.first += 1;
        assert_eq!(response["status"], "ok", "{op}: {response}");
        assert_eq!(response["replayed"], false, "{op}: {response}");
        if !is_read_operation(op) {
            self.receipts.push((op.into(), body, response.clone()));
        }
        response["result"].clone()
    }
    async fn read(&mut self, kind: &str) -> Value {
        let p = match kind {
            "card" => json!({"space":sid(1),"card":sid(3)}),
            "column" => json!({"space":sid(1),"column":sid(2)}),
            "space" => json!({"space":sid(1)}),
            _ => unreachable!(),
        };
        self.call(&format!("{kind}.read"), p).await
    }
    async fn history(&mut self) -> Value {
        self.call(
            "card.history",
            json!({"space":sid(1),"card":sid(3),"limit":100,"after":null,"expected":null}),
        )
        .await
    }
    async fn change(&mut self, op: &str, card: &Value, extra: Value) -> Value {
        let mut p = json!({"space":sid(1),"card":sid(3),"expected":card["version"]});
        p.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        self.call(op, p).await
    }
    async fn stale(&mut self, op: &str, p: Value) {
        let body = request(self.id, op, p);
        self.id += 1;
        for entry in 0..self.entries {
            assert_eq!(
                self.deliver(entry, op, &body).await,
                json!({"status":"error","error":{"code":"stale_state"}}),
                "{op}"
            );
        }
    }
    async fn restart(&mut self) {
        self.storage.clone().shutdown().await.unwrap();
        self.storage = Storage::open(self.dir.path().join("device.db"))
            .await
            .unwrap();
        self.storage.recover_editing_sessions().await.unwrap();
        self.service = Service::new(self.storage.clone());
    }
    async fn replay_all(&self) {
        for (op, body, original) in &self.receipts {
            let mut expected = original.clone();
            expected["replayed"] = json!(true);
            for entry in 0..self.entries {
                assert_eq!(self.deliver(entry, op, body).await, expected, "{op}");
            }
        }
    }
}

#[path = "acceptance.rs"]
mod acceptance;

#[tokio::test]
async fn mixed_offline_lifecycle_restarts_and_replays_without_undoing_later_actions() {
    let mut b = Board::new(0).await;
    b.call(
        "column.create",
        json!({"space":sid(1),"column":sid(5),"name":"Done"}),
    )
    .await;
    let tag = b
        .call(
            "tag.create",
            json!({"space":sid(1),"tag":sid(4),"name":"Работа"}),
        )
        .await;
    let mut card = b.read("card").await;
    for (op, extra) in [
        (
            "card.set_tag",
            json!({"tag":sid(4),"present":true,"expected_tag":tag["version"]}),
        ),
        ("card.set_completed", json!({"completed":true})),
        ("card.move", json!({"column":sid(5),"before":null})),
        (
            "card.edit",
            json!({"title":"Current","description":"Сохранено 😀"}),
        ),
    ] {
        card = b.change(op, &card, extra).await;
    }
    let column = b.read("column").await;
    let removed = b
        .call(
            "column.trash",
            json!({"space":sid(1),"column":sid(2),"expected":column["version"]}),
        )
        .await;
    b.call(
        "column.restore",
        json!({"space":sid(1),"column":sid(2),"expected":removed["version"]}),
    )
    .await;
    let space = b.read("space").await;
    let deleted = b
        .call(
            "space.trash",
            json!({"space":sid(1),"expected":space["version"]}),
        )
        .await;
    b.call(
        "space.restore",
        json!({"space":sid(1),"expected":deleted["version"]}),
    )
    .await;
    card = b.read("card").await;
    assert_eq!(card["titles"], json!(["Current"]));
    assert_eq!(card["tags"], json!([sid(4)]));
    assert_eq!(card["state"], "active");
    assert_eq!(card["completed"], json!([true]));
    assert_eq!(card["columns"], json!([sid(5)]));
    let tag = b
        .call("tag.read", json!({"space":sid(1),"tag":sid(4)}))
        .await;
    for (op, extra) in [
        (
            "card.set_tag",
            json!({"tag":sid(4),"present":false,"expected_tag":tag["version"]}),
        ),
        ("card.set_completed", json!({"completed":false})),
        ("card.move", json!({"column":sid(2),"before":null})),
    ] {
        card = b.change(op, &card, extra).await;
    }
    assert_eq!(card["tags"], json!([]));
    assert_eq!(card["completed"], json!([false]));
    assert_eq!(card["columns"], json!([sid(2)]));
    let history = b.history().await;
    assert_eq!(history["versions"].as_array().unwrap().len(), 2);
    let column = b.read("column").await;
    let space = b.read("space").await;
    b.restart().await;
    b.replay_all().await;
    let (first_op, first_body, first_original) = &b.receipts[0];
    let mut first_expected = first_original.clone();
    first_expected["replayed"] = json!(true);
    assert_eq!(cli(&b.dir, &b.secret, first_op, first_body), first_expected);
    let (last_op, last_body, last_original) = b.receipts.last().unwrap();
    let mut last_expected = last_original.clone();
    last_expected["replayed"] = json!(true);
    assert_eq!(cli(&b.dir, &b.secret, last_op, last_body), last_expected);
    assert_eq!(b.read("card").await, card);
    assert_eq!(b.read("column").await, column);
    assert_eq!(b.read("space").await, space);
    assert_eq!(b.history().await, history);
    let found = cli(
        &b.dir,
        &b.secret,
        "card.search",
        &request(
            240,
            "card.search",
            json!({"query":"сохранено","scope":{"kind":"all"}}),
        ),
    );
    assert_eq!(
        found["result"]["spaces"][0]["hits"],
        json!([{"card":card,"placement_conflict":false}])
    );
    b.storage.shutdown().await.unwrap();
}

#[tokio::test]
async fn unavailable_host_preserves_original_request_for_cli_reopen_and_concurrent_delivery() {
    let mut b = Board::with_cli(0).await;
    let card = b.read("card").await;
    let parameters = json!({"space":sid(1),"card":sid(3),"title":"After outage","description":"Saved once","expected":card["version"]});
    let body = request(200, "card.edit", parameters.clone());
    b.storage.clone().shutdown().await.unwrap();
    for entry in 0..2 {
        assert_eq!(
            b.deliver(entry, "card.edit", &body).await,
            json!({"status":"error","error":{"code":"unavailable"}})
        );
    }
    let original = b.deliver(2, "card.edit", &body).await;
    assert_eq!(original["status"], "ok");
    assert_eq!(original["replayed"], false);
    b.storage = Storage::open(b.dir.path().join("device.db")).await.unwrap();
    b.service = Service::new(b.storage.clone());
    let peer = Storage::open(b.dir.path().join("device.db")).await.unwrap();
    let other = Service::new(peer.clone());
    let (http, direct_reply) = tokio::join!(
        post(&b.service, "card.edit", &body, &b.secret),
        direct(&other, "card.edit", &body, &b.secret)
    );
    let mut expected = original.clone();
    expected["replayed"] = json!(true);
    assert_eq!(http, expected);
    assert_eq!(direct_reply, expected);
    peer.shutdown().await.unwrap();
    let later = b
        .change(
            "card.edit",
            &original["result"],
            json!({"title":"Later","description":"Keep this"}),
        )
        .await;
    b.restart().await;
    for entry in 0..3 {
        assert_eq!(b.deliver(entry, "card.edit", &body).await, expected);
        let mut changed = parameters.clone();
        changed["expected"] = later["version"].clone();
        assert_eq!(
            b.deliver(entry, "card.edit", &request(200, "card.edit", changed))
                .await,
            json!({"status":"error","error":{"code":"command_mismatch"}})
        );
    }
    assert_eq!(b.read("card").await, later);
    assert_eq!(b.history().await["versions"].as_array().unwrap().len(), 3);
    b.storage.shutdown().await.unwrap();
}
