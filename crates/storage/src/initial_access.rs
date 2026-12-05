use zedone_core::{
    access::{Clock, RequiredAccess, with_authorized},
    error::{CommandError, ErrorCode},
    replay::{CommandId, Execution, RecordedCommand, canonical_json},
};

use crate::{ReadContext, StorageError, StorageResult, WriteContext, access::PendingAccess};

#[cfg(test)]
mod tests;

const KEY: &[u8] = b"\0zedone/internal/initial-access/v1";

fn rejected(code: ErrorCode) -> StorageError {
    CommandError { code }.into()
}

impl ReadContext<'_> {
    pub(crate) fn initial_access_committed(
        &self,
        owner: &str,
        id: CommandId,
        subject: &str,
        verifier: [u8; 32],
    ) -> StorageResult<bool> {
        let Some(saved) = self.recorded(KEY)? else {
            return Ok(false);
        };
        let request = canonical_json(&("zedone.initial-access.v1", owner, id, subject, verifier))?;
        Ok(saved.request == request && saved.result == canonical_json(&subject)?)
    }

    pub fn initial_access_available(&self) -> StorageResult<bool> {
        for table in [
            "documents",
            "changes",
            "peers",
            "sync_spaces",
            "sync_selections",
            "sync_incoming",
            "access_principals",
            "access_keys",
            "access_spaces",
            "access_bootstrap",
            "card_editing",
            "pairing_invitations",
            "pairing_requests",
        ] {
            if self.connection().query_row(
                &format!("SELECT EXISTS(SELECT 1 FROM {table})"),
                [],
                |row| row.get::<_, bool>(0),
            )? {
                return Ok(false);
            }
        }
        Ok(!self.connection().query_row(
            "SELECT EXISTS(SELECT 1 FROM command_results WHERE key NOT IN (?1, ?2, ?3))",
            (
                crate::backup_catalog::KEY,
                crate::daily_backup::GLOBAL,
                crate::updates::KEY,
            ),
            |row| row.get::<_, bool>(0),
        )?)
    }
}

impl WriteContext<'_> {
    pub fn initialize_access(
        &mut self,
        owner: &str,
        id: CommandId,
        pending: &PendingAccess,
        clock: &impl Clock,
    ) -> StorageResult<Execution<String>> {
        let result = (|| {
            if !crate::columns::valid_id(owner) || id == [0; 16] {
                return Err(rejected(ErrorCode::InvalidRequest));
            }
            clock.now()?;
            let request = canonical_json(&(
                "zedone.initial-access.v1",
                owner,
                id,
                pending.subject(),
                pending.registration_verifier(),
            ))?;
            if let Some(saved) = self.read().recorded(KEY)? {
                return Ok(with_authorized(
                    self,
                    &pending.credential(),
                    &[RequiredAccess::ActiveGrant],
                    clock,
                    |_, subject| {
                        if saved.request != request {
                            return Err(CommandError {
                                code: ErrorCode::CommandMismatch,
                            });
                        }
                        let result: String =
                            serde_json::from_slice(&saved.result).map_err(|_| CommandError {
                                code: ErrorCode::Unavailable,
                            })?;
                        if result != subject || result != pending.subject() {
                            return Err(CommandError {
                                code: ErrorCode::Unavailable,
                            });
                        }
                        Ok(Execution {
                            result,
                            replayed: true,
                        })
                    },
                )?);
            }
            if !self.read().initial_access_available()? {
                return Err(rejected(ErrorCode::AccessDenied));
            }
            self.bootstrap_access(pending)?;
            let subject = pending.subject().to_owned();
            self.record(
                KEY,
                &RecordedCommand {
                    request,
                    result: canonical_json(&subject)?,
                },
            )?;
            Ok(Execution {
                result: subject,
                replayed: false,
            })
        })();
        self.checked(result)
    }
}
