use std::sync::Arc;
use tempfile::TempDir;
use zedone_storage::{Storage, StorageResult, WriteContext, access::PendingAccess};

#[allow(dead_code)]
pub async fn seed_sync_conflict<I, R, L>(
    db: &Storage,
    owner: &Arc<PendingAccess>,
    space: &str,
    peer: &str,
    init: I,
    remote_change: R,
    local_change: L,
) where
    I: FnOnce(&mut WriteContext<'_>) -> StorageResult<()> + Send + 'static,
    R: FnOnce(&mut WriteContext<'_>) -> StorageResult<()> + Send + 'static,
    L: FnOnce(&mut WriteContext<'_>) -> StorageResult<()> + Send + 'static,
{
    let space_id = space.to_owned();
    let initial = db
        .transact(move |tx| {
            init(tx)?;
            zedone_storage::sync_engine::page(tx.read().document(&space_id)?, &space_id, &vec![])
        })
        .await
        .unwrap();
    let remote_dir = TempDir::new().unwrap();
    let remote = Storage::open(remote_dir.path().join("remote.db"))
        .await
        .unwrap();
    let remote_owner = owner.clone();
    let space_id = space.to_owned();
    let peer_id = peer.to_owned();
    let page = remote
        .transact(move |tx| {
            tx.bootstrap_access(&remote_owner)?;
            let selected = tx.read().sync_selection(&space_id, &peer_id)?;
            tx.set_sync_selected(&space_id, &peer_id, true, selected.version)?;
            tx.receive_sync_page(&space_id, &peer_id, remote_owner.subject(), &initial)?;
            remote_change(tx)?;
            zedone_storage::sync_engine::page(tx.read().document(&space_id)?, &space_id, &vec![])
        })
        .await
        .unwrap();
    remote.shutdown().await.unwrap();
    let space_id = space.to_owned();
    db.transact(move |tx| {
        local_change(tx)?;
        tx.apply_changes(
            &space_id,
            zedone_storage::sync_engine::decode_changes(&page.changes)?,
        )
    })
    .await
    .unwrap();
}
