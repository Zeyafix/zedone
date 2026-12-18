use std::sync::Arc;
use zedone_core::{cards::CardStore, columns::ColumnStore, spaces::SpaceStore};
use zedone_storage::{Storage, access::PendingAccess};

pub async fn seed(storage: &Storage, access: &Arc<PendingAccess>) {
    let owner = access.clone();
    storage
        .transact(move |tx| {
            let space = "1".repeat(32);
            let column = "2".repeat(32);
            tx.create_space(&space, "Большой перенос", owner.subject())?;
            tx.create_column(&space, &column, &"x".repeat(18 * 1024 * 1024))?;
            tx.create_card(
                &zedone_core::cards::CreateCard {
                    space,
                    column,
                    card: "3".repeat(32),
                    title: "Большой архив".into(),
                    description: "Сохранённое описание".into(),
                },
                owner.subject(),
                &"4".repeat(32),
            )?;
            Ok(())
        })
        .await
        .unwrap();
}
