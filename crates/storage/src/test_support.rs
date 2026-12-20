use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use zedone_core::{
    access::Clock,
    command::{Command, CommandResult},
    sync::SyncStore,
    wire::CommandRequest,
};

use crate::{Storage, access::PendingAccess};

#[derive(Clone, Copy)]
pub(crate) struct FixedClock(pub(crate) u64);

impl Clock for FixedClock {
    fn now(&self) -> CommandResult<SystemTime> {
        Ok(UNIX_EPOCH + Duration::from_millis(self.0))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Now;

impl Clock for Now {
    fn now(&self) -> CommandResult<SystemTime> {
        FixedClock(100).now()
    }
}

#[derive(Clone, Copy)]
pub(crate) struct EpochClock;

impl Clock for EpochClock {
    fn now(&self) -> CommandResult<SystemTime> {
        FixedClock(1_700_000_000_000).now()
    }
}

pub(crate) fn sid(id: u8) -> String {
    format!("{id:032x}")
}

pub(crate) fn req<C: Command>(id: u8, parameters: C) -> CommandRequest<C> {
    CommandRequest {
        id: [id; 16],
        operation: C::NAME.into(),
        parameters,
    }
}

pub(crate) async fn copy_space(
    db: &Storage,
    path: PathBuf,
    admin: &Arc<PendingAccess>,
    space: &str,
) -> Storage {
    let space_id = space.to_owned();
    let page = db
        .transact(move |tx| {
            crate::sync_engine::page(tx.read().document(&space_id)?, &space_id, &vec![])
        })
        .await
        .unwrap();
    let remote = Storage::open(path).await.unwrap();
    let owner = admin.clone();
    let space_id = space.to_owned();
    remote
        .transact(move |tx| {
            tx.bootstrap_access(&owner)?;
            let selection = tx.read().sync_selection(&space_id, &sid(99))?;
            tx.set_sync_selected(&space_id, &sid(99), true, selection.version)?;
            tx.receive_sync_page(&space_id, &sid(99), owner.subject(), &page)
        })
        .await
        .unwrap();
    remote
}

pub(crate) async fn exchange_space(a: &Storage, b: &Storage, space: &str) {
    let space_left = space.to_owned();
    let left = a
        .transact(move |tx| {
            crate::sync_engine::page(tx.read().document(&space_left)?, &space_left, &vec![])
        })
        .await
        .unwrap();
    let space_right = space.to_owned();
    let right = b
        .transact(move |tx| {
            crate::sync_engine::page(tx.read().document(&space_right)?, &space_right, &vec![])
        })
        .await
        .unwrap();
    for (db, page) in [(a, right), (b, left)] {
        let space_id = space.to_owned();
        db.transact(move |tx| {
            tx.push_sync(&space_id, "test", &vec![], &page.changes)?;
            tx.push_sync(&space_id, "test", &vec![], &page.changes)?;
            Ok(())
        })
        .await
        .unwrap();
    }
}
