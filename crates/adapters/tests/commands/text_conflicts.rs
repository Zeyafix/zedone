use super::spaces::{cli, setup_spaces, sid};
use super::*;
use zedone_core::{
    cards::{CardStore, CreateCard, EditCard},
    columns::ColumnStore,
    spaces::SpaceStore,
};

#[tokio::test]
async fn text_resolution_uses_identical_http_direct_cli_receipts_validation_and_revocation() {
    let (dir, db, service, admin) = setup_spaces().await;
    let init_owner = admin.clone();
    let remote_owner = admin.clone();
    let local_owner = admin.clone();
    common::seed_sync_conflict(
        &db,
        &admin,
        &sid(1),
        &sid(9),
        move |tx| {
            tx.create_space(&sid(1), "Board", init_owner.subject())?;
            tx.create_column(&sid(1), &sid(2), "Column")?;
            tx.create_card(
                &CreateCard {
                    space: sid(1),
                    column: sid(2),
                    card: sid(3),
                    title: "Base".into(),
                    description: "Base text".into(),
                },
                init_owner.subject(),
                &sid(4),
            )?;
            Ok(())
        },
        move |tx| {
            let before = tx.card_snapshot(&sid(1), &sid(3))?;
            tx.edit_card(
                &EditCard {
                    space: sid(1),
                    card: sid(3),
                    title: "Remote".into(),
                    description: "Remote text".into(),
                    expected: before.version,
                },
                remote_owner.subject(),
                &sid(5),
            )?;
            Ok(())
        },
        move |tx| {
            let before = tx.card_snapshot(&sid(1), &sid(3))?;
            tx.edit_card(
                &EditCard {
                    space: sid(1),
                    card: sid(3),
                    title: "Local".into(),
                    description: "Local text".into(),
                    expected: before.version,
                },
                local_owner.subject(),
                &sid(6),
            )?;
            Ok(())
        },
    )
    .await;
    let member = Arc::new(PendingAccess::generate().unwrap());
    let (owner, user) = (admin.clone(), member.clone());
    db.timed_transact(move |tx, clock| {
        tx.issue_access(
            &owner.credential(),
            clock,
            &user,
            &GrantScope::Spaces(BTreeMap::from([(sid(1), SpacePermission::Read)])),
            None,
        )
    })
    .await
    .unwrap();
    let secret = key(&admin);
    let read = request(10, "card.read", json!({"space":sid(1),"card":sid(3)}));
    let before = post(&service, "card.read", &read, &secret).await;
    let parameters = json!({"space":sid(1),"card":sid(3),"title":"Chosen","description":"Merged 😀","expected":before["result"]["version"]});
    let denied = request(11, "card.resolve_text", parameters.clone());
    for key in [key(&member), "00".repeat(32)] {
        let result = post(&service, "card.resolve_text", &denied, &key).await;
        assert_eq!(result["error"]["code"], "access_denied");
        assert_eq!(
            direct(&service, "card.resolve_text", &denied, &key).await,
            result
        );
    }
    for (id, field, value) in [
        (12, "title", json!(" \n")),
        (13, "unexpected", json!(true)),
        (14, "expected", json!([0])),
    ] {
        let mut invalid = parameters.clone();
        invalid[field] = value;
        let body = request(id, "card.resolve_text", invalid);
        let result = post(&service, "card.resolve_text", &body, &secret).await;
        assert_eq!(result["error"]["code"], "invalid_request");
        assert_eq!(
            direct(&service, "card.resolve_text", &body, &secret).await,
            result
        );
    }
    let body = request(15, "card.resolve_text", parameters.clone());
    let first = post(&service, "card.resolve_text", &body, &secret).await;
    assert_eq!(first["status"], "ok");
    assert_eq!(first["result"]["titles"], json!(["Chosen"]));
    let replay = direct(&service, "card.resolve_text", &body, &secret).await;
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["result"], first["result"]);
    assert_eq!(cli(&dir, &secret, "card.resolve_text", &body), replay);
    assert_eq!(
        post(
            &service,
            "card.resolve_text",
            &request(16, "card.resolve_text", parameters.clone()),
            &secret
        )
        .await["error"]["code"],
        "stale_state"
    );
    let history = post(
        &service,
        "card.history",
        &request(
            17,
            "card.history",
            json!({"space":sid(1),"card":sid(3),"after":null,"expected":null,"limit":100}),
        ),
        &secret,
    )
    .await;
    assert_eq!(history["result"]["versions"].as_array().unwrap().len(), 4);
    let second_admin = PendingAccess::generate().unwrap();
    let owner = admin.clone();
    db.timed_transact(move |tx, clock| {
        tx.issue_access(
            &owner.credential(),
            clock,
            &second_admin,
            &GrantScope::Administration,
            None,
        )
    })
    .await
    .unwrap();
    let access = post(
        &service,
        "access.inspect",
        &inspect(18, admin.subject()),
        &secret,
    )
    .await;
    assert_eq!(
        post(
            &service,
            "access.revoke",
            &request(
                19,
                "access.revoke",
                json!({"subject":admin.subject(),"expected":access["result"]["version"]})
            ),
            &secret
        )
        .await["status"],
        "ok"
    );
    assert_eq!(
        post(&service, "card.resolve_text", &body, &secret).await["error"]["code"],
        "access_denied"
    );
    assert_eq!(
        cli(&dir, &secret, "card.resolve_text", &body)["error"]["code"],
        "access_denied"
    );
}
