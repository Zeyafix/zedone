use super::*;
#[cfg(test)]
mod tests;
use crate::{Storage, access::PendingAccess};
use zedone_core::installation_setup::{SetupCommand, SetupId, SetupPhase, SetupView};

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Binding {
    owner: String,
    epoch: Option<[u8; 32]>,
    id: CommandId,
    expected: StateVersion,
    subject: String,
    verifier: [u8; 32],
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "phase", rename_all = "snake_case", deny_unknown_fields)]
pub(super) enum Journal {
    Available,
    Pending {
        binding: Binding,
        session: LocalSession,
    },
    Initialized {
        binding: Binding,
    },
    Cancelled {
        binding: Binding,
        cancel: CommandId,
        expected: StateVersion,
    },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeliveryStage {
    Pending,
    Committed,
    Published,
}

impl Binding {
    fn matches(&self, state: &State) -> bool {
        self.owner == state.identity
            && self.epoch == state.current_epoch
            && self.id != [0; 16]
            && valid_id(&self.subject)
    }

    fn check_session(&self, session: &LocalSession) -> StorageResult<()> {
        if self.subject != session.subject
            || self.verifier != session.restore_access()?.registration_verifier().0
        {
            return Err(StorageError::InvalidDatabase);
        }
        Ok(())
    }
}

impl Emergency {
    pub fn setup_delivery_pending(&self) -> StorageResult<bool> {
        Ok(matches!(self.load()?.setup, Some(Journal::Pending { .. })))
    }

    fn store_setup(&self, state: &mut State, journal: Journal) -> StorageResult<()> {
        state.setup = Some(journal);
        state.revision = state
            .revision
            .checked_add(1)
            .ok_or(StorageError::Unavailable)?;
        self.store(state)
    }

    pub async fn execute_setup(
        &self,
        storage: Option<&Storage>,
        key: &str,
        id: CommandId,
        command: SetupCommand,
    ) -> StorageResult<Execution<SetupView>> {
        self.setup_checked(storage, key, id, command, |_| Ok(()))
            .await
    }

    async fn setup_checked(
        &self,
        storage: Option<&Storage>,
        key: &str,
        id: CommandId,
        command: SetupCommand,
        checkpoint: impl Fn(DeliveryStage) -> StorageResult<()> + Send + Sync + 'static,
    ) -> StorageResult<Execution<SetupView>> {
        let _lock = self.control_lock()?;
        let mut state = self.load()?;
        if !self.authorize(&mut state, key)?.owner {
            return Err(error(ErrorCode::AccessDenied));
        }
        if id == [0; 16] {
            return Err(error(ErrorCode::InvalidRequest));
        }
        let directory = self.path.parent().ok_or(StorageError::Unavailable)?;
        let ready = storage.is_some() && !state.blocked && !state.cleanup.busy();
        let journal = state.setup.clone();
        let original = match &journal {
            Some(
                Journal::Pending { binding, .. }
                | Journal::Initialized { binding }
                | Journal::Cancelled { binding, .. },
            ) => Some(binding),
            _ => None,
        };
        let (available, committed) = if let Some(db) = storage.filter(|_| ready) {
            let binding = original.cloned();
            let path = self.path.clone();
            db.read(move |ctx| {
                let actual = Path::new(
                    ctx.connection()
                        .path()
                        .ok_or(StorageError::InvalidDatabase)?,
                );
                if ownership::database_path(actual)? != path {
                    return Err(StorageError::InvalidDatabase);
                }
                let committed = match binding {
                    Some(b) => {
                        ctx.initial_access_committed(&b.owner, b.id, &b.subject, b.verifier)?
                    }
                    None => false,
                };
                Ok((ctx.initial_access_available()?, committed))
            })
            .await?
        } else {
            (false, false)
        };
        let local = LocalSession::read_application(directory);
        let phase = match &journal {
            _ if !ready || original.is_some_and(|b| !b.matches(&state)) || local.is_err() => {
                SetupPhase::Blocked
            }
            Some(Journal::Available | Journal::Cancelled { .. })
                if available && matches!(&local, Ok(None)) =>
            {
                SetupPhase::Available
            }
            Some(Journal::Pending { binding, session })
                if (available || committed)
                    && (committed || matches!(&local, Ok(None)))
                    && binding.check_session(session).is_ok()
                    && local
                        .as_ref()
                        .ok()
                        .and_then(Option::as_ref)
                        .is_none_or(|s| binding.check_session(s).is_ok()) =>
            {
                SetupPhase::Pending
            }
            Some(Journal::Initialized { .. }) if committed => SetupPhase::Initialized,
            _ => SetupPhase::Blocked,
        };
        let view = |state: &State, phase, binding: Option<&Binding>| -> StorageResult<SetupView> {
            Ok(SetupView {
                phase,
                version: crate::state_version(
                    &(
                        "installation.setup.v1",
                        &state.identity,
                        state.current_epoch,
                    ),
                    &(state.revision, phase),
                )?,
                initialization: binding.map(|b| SetupId(b.id)),
                pending_expected: binding
                    .filter(|_| phase == SetupPhase::Pending)
                    .map(|b| b.expected),
                subject: binding.map(|b| b.subject.clone()),
            })
        };
        let current = view(
            &state,
            phase,
            original.filter(|_| matches!(phase, SetupPhase::Initialized | SetupPhase::Pending)),
        )?;
        if matches!(command, SetupCommand::Inspect {}) {
            return Ok(Execution {
                result: current,
                replayed: false,
            });
        }
        let db = storage
            .filter(|_| phase != SetupPhase::Blocked)
            .ok_or(error(ErrorCode::Conflict))?;
        match command {
            SetupCommand::Inspect {} => unreachable!(),
            SetupCommand::Cancel {
                initialization,
                expected,
            } => {
                if let Some(Journal::Cancelled {
                    binding,
                    cancel,
                    expected: previous,
                }) = &journal
                    && initialization == binding.id
                    && id == *cancel
                    && expected == *previous
                {
                    return Ok(Execution {
                        result: current,
                        replayed: true,
                    });
                }
                zedone_core::replay::require_current(expected, current.version)?;
                let Some(Journal::Pending { binding, .. }) = journal else {
                    return Err(error(ErrorCode::Conflict));
                };
                if binding.id != initialization
                    || id == initialization
                    || !available
                    || !matches!(local, Ok(None))
                {
                    return Err(error(ErrorCode::Conflict));
                }
                self.store_setup(
                    &mut state,
                    Journal::Cancelled {
                        binding,
                        cancel: id,
                        expected,
                    },
                )?;
                Ok(Execution {
                    result: view(&state, SetupPhase::Available, None)?,
                    replayed: false,
                })
            }
            SetupCommand::Initialize {
                confirmed,
                expected,
            } => {
                if !confirmed {
                    return Err(error(ErrorCode::InvalidRequest));
                }
                let (binding, session, finished) = match journal {
                    Some(Journal::Pending { binding, session }) => (binding, session, false),
                    Some(Journal::Initialized { binding }) => {
                        (binding, local?.ok_or(error(ErrorCode::AccessDenied))?, true)
                    }
                    Some(Journal::Cancelled {
                        ref binding,
                        cancel,
                        ..
                    }) if binding.id == id || cancel == id => {
                        return Err(error(ErrorCode::CommandMismatch));
                    }
                    _ if phase == SetupPhase::Available => {
                        zedone_core::replay::require_current(expected, current.version)?;
                        let pending = PendingAccess::generate()?;
                        let session = LocalSession::from_access(&pending);
                        let binding = Binding {
                            owner: state.identity.clone(),
                            epoch: state.current_epoch,
                            id,
                            expected,
                            subject: session.subject.clone(),
                            verifier: pending.registration_verifier().0,
                        };
                        self.store_setup(
                            &mut state,
                            Journal::Pending {
                                binding: binding.clone(),
                                session: session.clone(),
                            },
                        )?;
                        checkpoint(DeliveryStage::Pending)?;
                        (binding, session, false)
                    }
                    _ => return Err(error(ErrorCode::Conflict)),
                };
                if binding.id != id || binding.expected != expected {
                    return Err(error(ErrorCode::CommandMismatch));
                }
                binding.check_session(&session)?;
                let owner = binding.owner.clone();
                let pending = session.restore_access()?;
                if finished && available {
                    return Err(StorageError::InvalidDatabase);
                }
                let committed = db
                    .timed_transact(move |ctx, clock| {
                        ctx.initialize_access(&owner, id, &pending, clock)
                    })
                    .await?;
                if !finished {
                    checkpoint(DeliveryStage::Committed)?;
                    let owner = binding.owner.clone();
                    let target = directory.to_owned();
                    db.timed_transact(move |ctx, clock| {
                        let replay =
                            ctx.initialize_access(&owner, id, &session.restore_access()?, clock)?;
                        if !replay.replayed {
                            return Err(StorageError::InvalidDatabase);
                        }
                        session.publish_application(&target)?;
                        checkpoint(DeliveryStage::Published)?;
                        Ok(())
                    })
                    .await?;
                    self.store_setup(
                        &mut state,
                        Journal::Initialized {
                            binding: binding.clone(),
                        },
                    )?;
                }
                Ok(Execution {
                    result: view(&state, SetupPhase::Initialized, Some(&binding))?,
                    replayed: committed.replayed,
                })
            }
        }
    }
}
