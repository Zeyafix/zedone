use super::*;
use zedone_core::installation_setup::SetupCommand;

impl Maintenance {
    pub(super) async fn dispatch_setup(
        self: &Arc<Self>,
        body: &[u8],
        key: &str,
    ) -> CommandResponse<serde_json::Value> {
        if body.len() > crate::MAX_REQUEST_BYTES {
            return Err(CommandError {
                code: ErrorCode::InvalidRequest,
            })
            .into();
        }
        let request = match decode_request::<SetupCommand>(body) {
            Ok(request) => request,
            Err(e) => return Err(e).into(),
        };
        let control = self.clone();
        let key = key.to_owned();
        let generation = self.generation.load(Ordering::Acquire);
        let result = tokio::spawn(async move {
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
                let execution = tokio::runtime::Handle::current().block_on(
                    engine.execute_setup(db.as_ref(), &key, request.id, request.parameters),
                )?;
                Ok(Execution {
                    result: serde_json::to_value(execution.result).map_err(|_| CommandError {
                        code: ErrorCode::Unavailable,
                    })?,
                    replayed: execution.replayed,
                })
            })
            .await
            .map_err(|_| CommandError {
                code: ErrorCode::OutcomeUnknown,
            })?
        })
        .await
        .unwrap_or(Err(CommandError {
            code: ErrorCode::OutcomeUnknown,
        }));
        result.into()
    }
}
