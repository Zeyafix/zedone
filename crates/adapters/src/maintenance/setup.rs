use super::*;
use zedone_core::installation_setup::{SetupCommand, SetupView};

impl Maintenance {
    pub(crate) async fn execute_setup(
        self: &Arc<Self>,
        request: CommandRequest<SetupCommand>,
        key: &str,
    ) -> Result<Execution<SetupView>, CommandError> {
        let control = self.clone();
        let key = key.to_owned();
        let generation = self.generation.load(Ordering::Acquire);
        tokio::spawn(async move {
            let _operation = control.operations.lock().await;
            if control.stopping.load(Ordering::Acquire)
                || control.generation.load(Ordering::Acquire) != generation
            {
                return Err(CommandError {
                    code: ErrorCode::Unavailable,
                });
            }
            let engine = control.engine.clone();
            let db = control.service().map(|s| s.storage);
            tokio::task::spawn_blocking(move || {
                let engine = engine.lock().map_err(|_| CommandError {
                    code: ErrorCode::Unavailable,
                })?;
                tokio::runtime::Handle::current()
                    .block_on(engine.execute_setup(
                        db.as_ref(),
                        &key,
                        request.id,
                        request.parameters,
                    ))
                    .map_err(CommandError::from)
            })
            .await
            .map_err(|_| CommandError {
                code: ErrorCode::OutcomeUnknown,
            })?
        })
        .await
        .unwrap_or(Err(CommandError {
            code: ErrorCode::OutcomeUnknown,
        }))
    }
}
