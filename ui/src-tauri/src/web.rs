use crate::Shell;
use axum::{
    Router,
    body::Body,
    extract::Request,
    http::{HeaderValue, StatusCode},
    middleware::{self, Next},
    response::Response,
};
use std::sync::Arc;

const AGENT_CSP: &str = "default-src 'none'; frame-ancestors 'none'";

pub fn agent_router(shell: Arc<Shell>, address: std::net::SocketAddr) -> Router {
    let authority = address.to_string();
    let app = if let Some(maintenance) = shell.maintenance.clone() {
        zedone_adapters::http::maintenance_router(maintenance, None)
    } else if let Some(service) = shell.service.clone() {
        zedone_adapters::http::router_with_origin(service, None)
    } else {
        Router::new().fallback(|| async {
            axum::Json(
                zedone_core::wire::CommandResponse::<serde_json::Value>::from(Err(
                    zedone_core::error::CommandError {
                        code: zedone_core::error::ErrorCode::Unavailable,
                    },
                )),
            )
        })
    };
    app.layer(middleware::from_fn(move |request: Request, next: Next| {
        let authority = authority.clone();
        async move {
            let headers = request.headers();
            let denied = headers.get_all("host").iter().count() != 1
                || headers.get("host").and_then(|h| h.to_str().ok()) != Some(authority.as_str())
                || headers.contains_key("origin")
                || headers.get("sec-fetch-site").is_some_and(|h| h != "none");
            let mut response = if denied {
                Response::builder()
                    .status(StatusCode::FORBIDDEN)
                    .body(Body::empty())
                    .expect("fixed response")
            } else {
                next.run(request).await
            };
            for (name, value) in [
                ("cache-control", "no-store"),
                ("content-security-policy", AGENT_CSP),
                ("x-content-type-options", "nosniff"),
                ("referrer-policy", "no-referrer"),
                ("cross-origin-resource-policy", "same-origin"),
                ("x-frame-options", "DENY"),
            ] {
                response
                    .headers_mut()
                    .insert(name, HeaderValue::from_static(value));
            }
            response
        }
    }))
}

#[cfg(feature = "legacy-web")]
pub use legacy_web::{router, shared_router};

#[cfg(feature = "legacy-web")]
mod legacy_web {
    use crate::Shell;
    use axum::{
        Router,
        body::Body,
        body::Bytes,
        extract::{DefaultBodyLimit, Path, Request, State},
        http::{HeaderMap, HeaderValue, StatusCode},
        middleware::{self, Next},
        response::Response,
        routing::{get, post},
    };
    use std::sync::Arc;

    const CSP: &str = "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; connect-src 'self'; img-src 'self' http: https:; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

    pub fn router(shell: Shell, address: std::net::SocketAddr) -> Router {
        shared_router(Arc::new(shell), address)
    }

    pub fn shared_router(shell: Arc<Shell>, address: std::net::SocketAddr) -> Router {
        let origin = format!("http://{address}");
        let authority = address.to_string();
        let service = shell.service.clone();
        let maintenance = shell.maintenance.clone();
        let assets = Router::new()
            .route(
                "/",
                get(|| async {
                    asset(
                        "text/html; charset=utf-8",
                        include_bytes!("../../dist/index.html"),
                    )
                }),
            )
            .route(
                "/app.js",
                get(|| async {
                    asset(
                        "text/javascript; charset=utf-8",
                        include_bytes!("../../dist/app.js"),
                    )
                }),
            )
            .route(
                "/index.css",
                get(|| async {
                    asset(
                        "text/css; charset=utf-8",
                        include_bytes!("../../dist/index.css"),
                    )
                }),
            )
            .route(
                "/legal/{name}",
                get(|Path(name): Path<String>| async move {
                    let data: Option<&'static [u8]> = match name.as_str() {
                        "LICENSE.txt" => Some(include_bytes!("../../dist/legal/LICENSE.txt")),
                        "CC-BY-NC-SA-4.0.txt" => {
                            Some(include_bytes!("../../dist/legal/CC-BY-NC-SA-4.0.txt"))
                        }
                        "THIRD_PARTY_NOTICES.txt" => {
                            Some(include_bytes!("../../dist/legal/THIRD_PARTY_NOTICES.txt"))
                        }
                        "ANDROID-SERVICES.txt" => {
                            Some(include_bytes!("../../dist/legal/ANDROID-SERVICES.txt"))
                        }
                        _ => None,
                    };
                    data.map(|data| asset("text/plain; charset=utf-8", data))
                        .unwrap_or_else(|| {
                            Response::builder()
                                .status(StatusCode::NOT_FOUND)
                                .body(Body::empty())
                                .expect("fixed response")
                        })
                }),
            )
            .route("/host/session", get(session))
            .route("/host/maintenance-session", get(maintenance_session))
            .route("/host/maintenance-folder", post(maintenance_folder))
            .route("/host/devices/{operation}", post(devices))
            .route("/host/backup-folder", post(backup_folder))
            .route("/host/client-state/status", get(client_state_status))
            .route("/host/client-state/verify", post(client_state_verify))
            .route("/host/client-state/cleaned", post(client_state_cleaned))
            .route(
                "/host/client-state/unavailable",
                post(client_state_unavailable),
            )
            .route("/host/client-state/skip", post(client_state_skip))
            .route("/host/client-state/export", post(client_state_export))
            .layer(DefaultBodyLimit::max(zedone_adapters::MAX_REQUEST_BYTES))
            .with_state(shell.clone())
            .merge(
                Router::new()
                    .route("/host/client-state/import", post(client_state_import))
                    .layer(DefaultBodyLimit::max(
                        zedone_adapters::MAX_ARCHIVE_JSON_BYTES + 1024 * 1024,
                    ))
                    .with_state(shell),
            );
        let app = if let Some(maintenance) = maintenance {
            assets.merge(zedone_adapters::http::maintenance_router(
                maintenance,
                Some(origin.clone()),
            ))
        } else if let Some(service) = service {
            assets.merge(zedone_adapters::http::router_with_origin(
                service,
                Some(origin.clone()),
            ))
        } else {
            assets
        };
        app.layer(middleware::from_fn(move |request: Request, next: Next| {
            let origin = origin.clone();
            let authority = authority.clone();
            async move {
                let headers = request.headers();
                let denied = headers.get_all("host").iter().count() != 1
                    || headers.get("host").and_then(|h| h.to_str().ok())
                        != Some(authority.as_str())
                    || headers.get_all("origin").iter().count() > 1
                    || headers
                        .get("origin")
                        .is_some_and(|h| h.to_str().ok() != Some(origin.as_str()))
                    || headers
                        .get("sec-fetch-site")
                        .is_some_and(|h| h != "same-origin" && h != "none");
                let mut response = if denied {
                    Response::builder()
                        .status(StatusCode::FORBIDDEN)
                        .body(Body::empty())
                        .expect("fixed response")
                } else {
                    next.run(request).await
                };
                for (name, value) in [
                    ("cache-control", "no-store"),
                    ("content-security-policy", CSP),
                    ("x-content-type-options", "nosniff"),
                    ("referrer-policy", "no-referrer"),
                    ("cross-origin-resource-policy", "same-origin"),
                    ("x-frame-options", "DENY"),
                ] {
                    response
                        .headers_mut()
                        .insert(name, HeaderValue::from_static(value));
                }
                response
            }
        }))
    }

    async fn session(State(shell): State<Arc<Shell>>) -> axum::Json<crate::Session> {
        axum::Json(shell.session())
    }
    async fn maintenance_session(
        State(shell): State<Arc<Shell>>,
    ) -> axum::Json<Option<zedone_storage::emergency::LocalSession>> {
        axum::Json(shell.maintenance_session())
    }

    async fn maintenance_folder(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
    ) -> Result<axum::Json<Option<String>>, StatusCode> {
        if headers.get_all("authorization").iter().count() != 1 {
            return Err(StatusCode::FORBIDDEN);
        }
        let key = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(StatusCode::FORBIDDEN)?;
        shell
            .maintenance
            .as_ref()
            .ok_or(StatusCode::SERVICE_UNAVAILABLE)?
            .owner_access(key)
            .await
            .map_err(|_| StatusCode::FORBIDDEN)?;
        Ok(axum::Json(
            crate::backup_folders::select_path()
                .await
                .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?,
        ))
    }

    async fn backup_folder(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> axum::Json<zedone_core::wire::CommandResponse<serde_json::Value>> {
        use zedone_core::{
            error::{CommandError, ErrorCode},
            wire::CommandResponse,
        };
        let result = async {
            if headers.get_all("authorization").iter().count() != 1
                || headers.get_all("content-type").iter().count() != 1
                || headers.get("content-type").and_then(|h| h.to_str().ok())
                    != Some("application/json")
            {
                return Err(CommandError {
                    code: ErrorCode::InvalidRequest,
                });
            }
            let key = headers
                .get("authorization")
                .and_then(|h| h.to_str().ok())
                .and_then(|h| h.strip_prefix("Bearer "))
                .ok_or(CommandError {
                    code: ErrorCode::AccessDenied,
                })?;
            let crate::Session::Configured { credential } = shell.session() else {
                return Err(CommandError {
                    code: ErrorCode::AccessDenied,
                });
            };
            if key != credential.key {
                return Err(CommandError {
                    code: ErrorCode::AccessDenied,
                });
            }
            let selection = serde_json::from_slice(&body.map_err(|_| CommandError {
                code: ErrorCode::InvalidRequest,
            })?)
            .map_err(|_| CommandError {
                code: ErrorCode::InvalidRequest,
            })?;
            let service = shell.current_service().ok_or(CommandError {
                code: ErrorCode::Unavailable,
            })?;
            if !matches!(
                service
                    .execute(
                        [1; 16],
                        zedone_core::backup_catalog::InspectBackupFolders {},
                        key,
                    )
                    .await,
                CommandResponse::Ok(_)
            ) {
                return Err(CommandError {
                    code: ErrorCode::AccessDenied,
                });
            }
            let reply = crate::backup_folders::choose(&service, key, selection).await?;
            Ok(zedone_core::replay::Execution {
                result: serde_json::to_value(reply).map_err(|_| CommandError {
                    code: ErrorCode::Unavailable,
                })?,
                replayed: false,
            })
        }
        .await;
        axum::Json(CommandResponse::from(result))
    }
    async fn devices(
        State(shell): State<Arc<Shell>>,
        Path(operation): Path<String>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> axum::Json<zedone_core::wire::CommandResponse<serde_json::Value>> {
        use zedone_core::{
            error::{CommandError, ErrorCode},
            wire::CommandResponse,
        };
        let failure = |code| CommandResponse::from(Err(CommandError { code }));
        if headers.get_all("authorization").iter().count() != 1 {
            return axum::Json(failure(ErrorCode::AccessDenied));
        }
        let Some(key) = headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
        else {
            return axum::Json(failure(ErrorCode::AccessDenied));
        };
        if headers.get_all("content-type").iter().count() != 1
            || headers.get("content-type").and_then(|v| v.to_str().ok()) != Some("application/json")
        {
            return axum::Json(failure(ErrorCode::InvalidRequest));
        }
        let Ok(body) = body else {
            return axum::Json(failure(ErrorCode::InvalidRequest));
        };
        axum::Json(match shell.device_control() {
            Some(devices) => devices.dispatch(&operation, &body, key).await,
            None => failure(ErrorCode::Unavailable),
        })
    }
    fn asset(content_type: &'static str, bytes: &'static [u8]) -> Response {
        Response::builder()
            .header("content-type", content_type)
            .body(Body::from(bytes))
            .expect("fixed response")
    }

    fn bearer_key(headers: &HeaderMap) -> Result<&str, crate::client_state::BridgeError> {
        if headers.get_all("authorization").iter().count() != 1 {
            return Err(crate::client_state::BridgeError::AccessDenied);
        }
        headers
            .get("authorization")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .ok_or(crate::client_state::BridgeError::AccessDenied)
    }

    fn require_json_headers(headers: &HeaderMap) -> Result<&str, crate::client_state::BridgeError> {
        let key = bearer_key(headers)?;
        if headers.get_all("content-type").iter().count() != 1
            || headers.get("content-type").and_then(|h| h.to_str().ok()) != Some("application/json")
        {
            return Err(crate::client_state::BridgeError::InvalidRequest);
        }
        Ok(key)
    }

    fn bridge_status(error: crate::client_state::BridgeError) -> StatusCode {
        use crate::client_state::BridgeError;
        match error {
            BridgeError::AccessDenied => StatusCode::FORBIDDEN,
            BridgeError::InvalidRequest
            | BridgeError::InvalidScope
            | BridgeError::CorruptData
            | BridgeError::InvalidDraft
            | BridgeError::InvalidIntention => StatusCode::BAD_REQUEST,
            BridgeError::ScopeMismatch
            | BridgeError::IdentityChanged
            | BridgeError::IntentionMismatch
            | BridgeError::DraftConflict
            | BridgeError::DraftLocked
            | BridgeError::PendingIntentionsExist
            | BridgeError::ImportNotVerified => StatusCode::CONFLICT,
            BridgeError::NotFound => StatusCode::NOT_FOUND,
            BridgeError::InsufficientSpace => StatusCode::INSUFFICIENT_STORAGE,
            BridgeError::Interrupted | BridgeError::Unavailable => StatusCode::SERVICE_UNAVAILABLE,
        }
    }

    fn bridge_response<T: serde::Serialize>(
        result: Result<T, crate::client_state::BridgeError>,
    ) -> (StatusCode, axum::Json<crate::client_state::BridgeReply<T>>) {
        match result {
            Ok(value) => (
                StatusCode::OK,
                axum::Json(crate::client_state::BridgeReply::Ok { result: value }),
            ),
            Err(code) => (
                bridge_status(code),
                axum::Json(crate::client_state::BridgeReply::Error { code }),
            ),
        }
    }

    async fn client_state_status(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
    ) -> (
        StatusCode,
        axum::Json<crate::client_state::BridgeReply<crate::client_state::StatusReply>>,
    ) {
        let result = match bearer_key(&headers) {
            Ok(key) => shell.client_state_status(key).await,
            Err(error) => Err(error),
        };
        bridge_response(result)
    }

    async fn client_state_import(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> (
        StatusCode,
        axum::Json<crate::client_state::BridgeReply<zedone_storage::client_state::ImportReceipt>>,
    ) {
        let result = async {
            let key = require_json_headers(&headers)?;
            let bytes = body.map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            shell.client_state_import(key, bytes.to_vec()).await
        }
        .await;
        bridge_response(result)
    }

    async fn client_state_verify(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> (
        StatusCode,
        axum::Json<
            crate::client_state::BridgeReply<zedone_storage::client_state::ImportVerification>,
        >,
    ) {
        let result = async {
            let key = require_json_headers(&headers)?;
            let bytes = body.map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            let request: crate::client_state::VerifyRequest = serde_json::from_slice(&bytes)
                .map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            shell.client_state_verify(key, request).await
        }
        .await;
        bridge_response(result)
    }

    async fn client_state_cleaned(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> (
        StatusCode,
        axum::Json<
            crate::client_state::BridgeReply<zedone_storage::client_state::ImportVerification>,
        >,
    ) {
        let result = async {
            let key = require_json_headers(&headers)?;
            let bytes = body.map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            let request: crate::client_state::VerifyRequest = serde_json::from_slice(&bytes)
                .map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            shell.client_state_mark_cleaned(key, request).await
        }
        .await;
        bridge_response(result)
    }

    async fn client_state_unavailable(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> (
        StatusCode,
        axum::Json<crate::client_state::BridgeReply<zedone_storage::client_state::HandoffStatus>>,
    ) {
        let result = async {
            let key = require_json_headers(&headers)?;
            let bytes = body.map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            let request: crate::client_state::UnavailableRequest =
                serde_json::from_slice(&bytes)
                    .map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            shell.client_state_record_unavailable(key, request).await
        }
        .await;
        bridge_response(result)
    }

    async fn client_state_skip(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> (
        StatusCode,
        axum::Json<crate::client_state::BridgeReply<zedone_storage::client_state::HandoffStatus>>,
    ) {
        let result = async {
            let key = require_json_headers(&headers)?;
            let bytes = body.map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            let request: crate::client_state::SkipRequest = serde_json::from_slice(&bytes)
                .map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            shell.client_state_record_skip(key, request).await
        }
        .await;
        bridge_response(result)
    }

    async fn client_state_export(
        State(shell): State<Arc<Shell>>,
        headers: HeaderMap,
        body: Result<Bytes, axum::extract::rejection::BytesRejection>,
    ) -> (
        StatusCode,
        axum::Json<
            crate::client_state::BridgeReply<zedone_storage::client_state::ClientStateBundle>,
        >,
    ) {
        let result = async {
            let key = require_json_headers(&headers)?;
            let bytes = body.map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            let request: crate::client_state::ExportRequest = serde_json::from_slice(&bytes)
                .map_err(|_| crate::client_state::BridgeError::InvalidRequest)?;
            shell.client_state_export(key, request).await
        }
        .await;
        bridge_response(result)
    }
}
