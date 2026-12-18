use super::*;
use zedone_core::installation_cleanup::{
    CleanupCommand, CleanupItem, CleanupPhase, CleanupPlan, CleanupView,
};

mod inventory;
mod progress;
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CopyKind {
    Daily,
    Recovery,
    Migration,
    MigrationIndex,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnedBackup {
    root: String,
    id: String,
    kind: CopyKind,
    fingerprint: Option<[u8; 32]>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    id: String,
    request: Vec<u8>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Progress {
    Pending,
    Moving,
    Staged,
    Deleting,
    Done,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Target {
    root: String,
    relative: Vec<String>,
    bytes: u64,
    sha256: [u8; 32],
    stage: String,
    progress: Progress,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Directory {
    root: String,
    relative: Vec<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Work {
    public: CleanupPlan,
    prepare: Vec<Binding>,
    apply: Vec<Binding>,
    previous_blocked: bool,
    previous_reason: Option<String>,
    files: Vec<Target>,
    directories: Vec<Directory>,
    namespace: Option<[u8; 32]>,
    secrets_cleared: bool,
    owned: Vec<OwnedBackup>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct CleanupReceipt {
    request: Vec<u8>,
    result: CleanupView,
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CleanupState {
    plan: Option<Work>,
    owned: Vec<OwnedBackup>,
    receipts: BTreeMap<String, CleanupReceipt>,
    reset_epoch: Option<String>,
    #[serde(default)]
    allow_empty_database: bool,
}
impl CleanupState {
    pub(super) fn bootstrap(missing: bool) -> Self {
        Self {
            allow_empty_database: missing,
            ..Default::default()
        }
    }
    pub(super) fn allows_empty_database(&self) -> bool {
        self.allow_empty_database
    }
    pub(super) fn busy(&self) -> bool {
        self.plan.as_ref().is_some_and(|p| {
            matches!(
                p.public.phase,
                CleanupPhase::Preparing | CleanupPhase::Prepared | CleanupPhase::Applying
            )
        })
    }
}
fn binding(id: CommandId, command: &CleanupCommand) -> StorageResult<Binding> {
    if id == [0; 16] {
        return Err(error(ErrorCode::InvalidRequest));
    }
    Ok(Binding {
        id: id.iter().map(|b| format!("{b:02x}")).collect(),
        request: zedone_core::replay::canonical_json(command)?,
    })
}
fn bump(state: &mut State) -> StorageResult<()> {
    state.revision = state
        .revision
        .checked_add(1)
        .ok_or(StorageError::Unavailable)?;
    Ok(())
}
fn view(state: &State, ready: bool) -> StorageResult<CleanupView> {
    Ok(CleanupView {
        version: version(state)?,
        normal_ready: ready,
        plan: state.cleanup.plan.as_ref().map(|p| p.public.clone()),
        reset_epoch: state.cleanup.reset_epoch.clone(),
    })
}

impl Emergency {
    pub fn cleanup_blocks_startup(&self) -> StorageResult<bool> {
        let _lock = self.control_lock()?;
        let state = self.load()?;
        Ok(state.cleanup.busy() || state.cleanup.allow_empty_database && state.blocked)
    }
    pub fn cleanup_reopen_failed(&self) -> StorageResult<()> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        state.blocked = true;
        state.reason = Some("Очистка завершена, но обычный запуск не подтверждён. Проверьте доступность файлов и повторите запуск явно.".into());
        self.store(&state)
    }
    pub(super) fn consume_cleanup_admission(&self) -> StorageResult<()> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        if state.cleanup.allow_empty_database {
            state.cleanup.allow_empty_database = false;
            self.store(&state)?;
        }
        Ok(())
    }
    pub fn cleanup_busy(&self) -> StorageResult<bool> {
        let _lock = self.control_lock()?;
        Ok(self.load()?.cleanup.busy())
    }
    fn cleanup_owner(&self, state: &mut State, key: &str) -> StorageResult<Role> {
        let role = self.authorize(state, key)?;
        if !role.owner {
            return Err(error(ErrorCode::AccessDenied));
        }
        let parent = self.source.parent().ok_or(StorageError::InvalidDatabase)?;
        crate::installation_cleanup::FileManifest::capture(parent, &[], Default::default())?;
        if backup_io::exists(&self.source)? {
            let name = self
                .source
                .file_name()
                .and_then(|s| s.to_str())
                .ok_or(StorageError::InvalidDatabase)?;
            crate::installation_cleanup::validate_file_path(parent, &[name.into()])?;
        }
        Ok(role)
    }
    pub fn check_cleanup(
        &self,
        key: &str,
        id: CommandId,
        command: &CleanupCommand,
        ready: bool,
    ) -> StorageResult<Option<Execution<CleanupView>>> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        self.cleanup_owner(&mut state, key)?;
        self.cleanup_check(&state, id, command, ready)
    }
    fn cleanup_check(
        &self,
        state: &State,
        id: CommandId,
        command: &CleanupCommand,
        ready: bool,
    ) -> StorageResult<Option<Execution<CleanupView>>> {
        let request = binding(id, command)?;
        if let Some(receipt) = state.cleanup.receipts.get(&request.id) {
            if receipt.request != request.request {
                return Err(error(ErrorCode::CommandMismatch));
            }
            return Ok(Some(Execution {
                result: receipt.result.clone(),
                replayed: true,
            }));
        }
        if matches!(command, CleanupCommand::Inspect {}) {
            return Ok(Some(Execution {
                result: self.cleanup_view(state, ready)?,
                replayed: false,
            }));
        }
        let continuing = state.cleanup.plan.as_ref().is_some_and(|plan| {
            plan.prepare
                .iter()
                .chain(&plan.apply)
                .any(|b| b.id == request.id && b.request == request.request)
        });
        if state.cleanup.plan.as_ref().is_some_and(|plan| {
            plan.prepare
                .iter()
                .chain(&plan.apply)
                .any(|b| b.id == request.id && b.request != request.request)
        }) {
            return Err(error(ErrorCode::CommandMismatch));
        }
        if !continuing && let Some(expected) = command.expected() {
            zedone_core::replay::require_current(expected, version(state)?)?;
        }
        match command {
            CleanupCommand::Prepare { selection, .. } => {
                if !selection.working_data && !selection.automatic_copies {
                    return Err(error(ErrorCode::InvalidRequest));
                }
                if state.cleanup.busy()
                    && !state.cleanup.plan.as_ref().is_some_and(|p| {
                        p.public.phase == CleanupPhase::Preparing
                            && p.public.selection == *selection
                    })
                {
                    return Err(error(ErrorCode::Conflict));
                }
            }
            CleanupCommand::Apply {
                plan,
                confirm_final_loss,
                ..
            }
            | CleanupCommand::Continue {
                plan,
                confirm_final_loss,
                ..
            } => {
                if !confirm_final_loss {
                    return Err(error(ErrorCode::InvalidRequest));
                }
                let work = state
                    .cleanup
                    .plan
                    .as_ref()
                    .filter(|p| p.public.id == *plan)
                    .ok_or(error(ErrorCode::NotFound))?;
                let valid = matches!(command, CleanupCommand::Apply { .. })
                    && work.public.phase == CleanupPhase::Prepared
                    || work.public.phase == CleanupPhase::Applying
                        && (continuing || matches!(command, CleanupCommand::Continue { .. }));
                if !valid {
                    return Err(error(ErrorCode::Conflict));
                }
            }
            CleanupCommand::Cancel { plan, .. } => {
                let work = state
                    .cleanup
                    .plan
                    .as_ref()
                    .filter(|p| p.public.id == *plan)
                    .ok_or(error(ErrorCode::NotFound))?;
                if !matches!(
                    work.public.phase,
                    CleanupPhase::Preparing | CleanupPhase::Prepared
                ) {
                    return Err(error(ErrorCode::Conflict));
                }
            }
            CleanupCommand::Inspect {} => unreachable!(),
        }
        Ok(None)
    }
    pub fn begin_cleanup(
        &mut self,
        key: &str,
        id: CommandId,
        command: &CleanupCommand,
    ) -> StorageResult<()> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        self.cleanup_owner(&mut state, key)?;
        if self.cleanup_check(&state, id, command, false)?.is_some() {
            return Ok(());
        }
        let CleanupCommand::Prepare { selection, .. } = command else {
            return Err(error(ErrorCode::InvalidRequest));
        };
        self.acquire()?;
        let request = binding(id, command)?;
        if state.cleanup.busy() {
            let work = state
                .cleanup
                .plan
                .as_mut()
                .ok_or(StorageError::InvalidDatabase)?;
            if !work.prepare.iter().any(|b| b.id == request.id) {
                work.prepare.push(request);
            }
        } else {
            state.cleanup.plan = Some(Work {
                public: CleanupPlan {
                    id: backup_io::random_id()?,
                    selection: *selection,
                    phase: CleanupPhase::Preparing,
                    items: vec![],
                    removed_files: 0,
                    total_bytes: 0,
                    preserved_unknown_files: 0,
                },
                prepare: vec![request],
                apply: vec![],
                previous_blocked: state.blocked,
                previous_reason: state.reason.clone(),
                files: vec![],
                directories: vec![],
                namespace: None,
                secrets_cleared: false,
                owned: vec![],
            });
            state.blocked = true;
            state.reason = Some("Подготовка очистки установки. Обычная работа остановлена до завершения или отмены подготовки.".into());
            bump(&mut state)?;
        }
        self.store(&state)
    }
    pub fn prepare_cleanup(
        &mut self,
        key: &str,
        id: CommandId,
        command: &CleanupCommand,
    ) -> StorageResult<Execution<CleanupView>> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        let role = self.cleanup_owner(&mut state, key)?;
        if let Some(cached) = self.cleanup_check(&state, id, command, false)? {
            return Ok(cached);
        }
        self.acquire()?;
        let mut work = state
            .cleanup
            .plan
            .clone()
            .ok_or(StorageError::InvalidDatabase)?;
        inventory::prepare(self, &state, &mut work)?;
        self.refresh_role(&mut state, &role)?;
        work.public.phase = CleanupPhase::Prepared;
        state.cleanup.plan = Some(work.clone());
        bump(&mut state)?;
        let result = view(&state, false)?;
        for b in &work.prepare {
            state.cleanup.receipts.insert(
                b.id.clone(),
                CleanupReceipt {
                    request: b.request.clone(),
                    result: result.clone(),
                },
            );
        }
        self.store(&state)?;
        Ok(Execution {
            result,
            replayed: false,
        })
    }
    pub fn start_cleanup_apply(
        &mut self,
        key: &str,
        id: CommandId,
        command: &CleanupCommand,
    ) -> StorageResult<Option<[u8; 32]>> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        self.cleanup_owner(&mut state, key)?;
        if self.cleanup_check(&state, id, command, false)?.is_some() {
            return Ok(None);
        }
        self.acquire()?;
        let request = binding(id, command)?;
        let mut work = state
            .cleanup
            .plan
            .clone()
            .ok_or(StorageError::InvalidDatabase)?;
        if work.public.phase == CleanupPhase::Applying {
            let cursor = self.read_cleanup_progress(&work)?;
            progress::restore(&mut work, &cursor);
        }
        inventory::preflight(&work)?;
        let namespace = if work.public.selection.working_data && !work.secrets_cleared {
            work.namespace
        } else {
            None
        };
        work.public.phase = CleanupPhase::Applying;
        if work.apply.is_empty() {
            self.begin_cleanup_progress(&work)?;
        }
        if !work.apply.iter().any(|b| b.id == request.id) {
            work.apply.push(request);
            bump(&mut state)?;
        }
        state.cleanup.plan = Some(work);
        state.reason = Some("Очистка установки выполняется. После прерывания продолжите подтверждённый план; обычная работа остановлена.".into());
        self.store(&state)?;
        Ok(namespace)
    }
    pub fn cleanup_secrets_cleared(&mut self, key: &str) -> StorageResult<()> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        self.cleanup_owner(&mut state, key)?;
        let work = state
            .cleanup
            .plan
            .as_mut()
            .ok_or(StorageError::InvalidDatabase)?;
        if work.public.phase != CleanupPhase::Applying {
            return Err(error(ErrorCode::Conflict));
        }
        work.secrets_cleared = true;
        self.store(&state)
    }
    pub fn finish_cleanup(
        &mut self,
        key: &str,
        id: CommandId,
        command: &CleanupCommand,
    ) -> StorageResult<Execution<CleanupView>> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        let role = self.cleanup_owner(&mut state, key)?;
        if let Some(cached) = self.cleanup_check(&state, id, command, false)? {
            return Ok(cached);
        }
        self.acquire()?;
        let mut work = state
            .cleanup
            .plan
            .clone()
            .ok_or(StorageError::InvalidDatabase)?;
        if matches!(command, CleanupCommand::Cancel { .. }) {
            work.public.phase = CleanupPhase::Cancelled;
            state.blocked = work.previous_blocked;
            state.reason = work.previous_reason.clone();
            work.files.clear();
            work.directories.clear();
            work.owned.clear();
        } else {
            if work.public.phase != CleanupPhase::Applying
                || work.namespace.is_some() && !work.secrets_cleared
            {
                return Err(error(ErrorCode::Conflict));
            }
            let mut cursor = self.read_cleanup_progress(&work)?;
            progress::restore(&mut work, &cursor);
            inventory::preflight(&work)?;
            self.refresh_role(&mut state, &role)?;
            for index in cursor.next..work.files.len() {
                if matches!(work.files[index].progress, Progress::Pending) {
                    cursor.moving = true;
                    self.save_cleanup_progress(&work.public.id, &cursor)?;
                    work.files[index].progress = Progress::Moving;
                }
                inventory::stage(&mut work.files[index])?;
                work.files[index].progress = Progress::Deleting;
                cursor.moving = false;
                cursor.deleting = true;
                self.save_cleanup_progress(&work.public.id, &cursor)?;
                inventory::remove(&work.files[index])?;
                work.files[index].progress = Progress::Done;
                cursor.next = index + 1;
                cursor.deleting = false;
                work.public.removed_files = cursor.next;
                self.save_cleanup_progress(&work.public.id, &cursor)?;
                #[cfg(test)]
                if std::env::var("ZEDONE_CLEANUP_CRASH").as_deref() == Ok("after_file") {
                    std::process::exit(76);
                }
            }
            self.refresh_role(&mut state, &role)?;
            inventory::remove_empty_directories(&work)?;
            if work.public.selection.automatic_copies && !work.public.selection.working_data {
                inventory::forget_deleted_copies(self, &work)?;
            }
            if work.public.selection.working_data {
                state.plan = None;
                state.problems.clear();
                state.grants.clear();
                state.receipts.clear();
                state.deleting.clear();
                state.current_epoch = None;
                state.setup = Some(super::setup::Journal::Available);
                state.root = ownership::sibling(&self.path, ".backups")
                    .to_str()
                    .ok_or(StorageError::Unavailable)?
                    .into();
                state.cleanup.reset_epoch = Some(work.public.id.clone());
                state.cleanup.allow_empty_database = true;
                state.cleanup.owned = if work.public.selection.automatic_copies {
                    vec![]
                } else {
                    work.owned.clone()
                };
                state.blocked = true;
                state.reason = Some("Рабочие данные этой установки очищены. Прежние продуктовые и выданные служебные права отключены. Откройте новую пустую базу явно.".into());
            } else {
                state
                    .cleanup
                    .owned
                    .retain(|owned| !work.owned.contains(owned));
                state.blocked = work.previous_blocked;
                state.reason = work.previous_reason.clone();
            }
            work.public.phase = CleanupPhase::Completed;
            work.files.clear();
            work.directories.clear();
            work.owned.clear();
            work.namespace = None;
        }
        state.cleanup.plan = Some(work.clone());
        bump(&mut state)?;
        let result = view(&state, false)?;
        let mut bindings = work.apply;
        bindings.push(binding(id, command)?);
        for b in bindings {
            state.cleanup.receipts.insert(
                b.id,
                CleanupReceipt {
                    request: b.request,
                    result: result.clone(),
                },
            );
        }
        self.store(&state)?;
        let _ = backup_io::remove_file(
            &self.cleanup_progress_path(
                &result
                    .plan
                    .as_ref()
                    .ok_or(StorageError::InvalidDatabase)?
                    .id,
            )?,
        );
        if !state.blocked {
            self.exclusive = None;
        }
        Ok(Execution {
            result,
            replayed: false,
        })
    }
    pub fn cleanup_can_reopen(&self) -> StorageResult<bool> {
        let _lock = self.control_lock()?;
        Ok(!self.load()?.blocked && self.path.is_file())
    }
}
