use crate::Shell;
use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, State},
    http::HeaderMap,
    routing::post,
};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use zedone_core::{
    error::{CommandError, ErrorCode},
    replay::Execution,
    wire::CommandResponse,
};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Status,
    Open,
    Stop,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub action: Action,
}

pub trait Browser: Send + Sync {
    fn open(&self, url: &str) -> std::io::Result<()>;
}
pub struct SystemBrowser;
impl Browser for SystemBrowser {
    #[cfg(not(windows))]
    fn open(&self, url: &str) -> std::io::Result<()> {
        open::that(url)
    }

    #[cfg(windows)]
    fn open(&self, _url: &str) -> std::io::Result<()> {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "implicit browser launch is disabled on Windows; use the native window host",
        ))
    }
}

pub struct Application {
    pub shell: Arc<Shell>,
    url: String,
    browser: Arc<dyn Browser>,
    stop: tokio::sync::watch::Sender<bool>,
    actions: tokio::sync::Mutex<()>,
}
impl Application {
    pub fn new(
        shell: Arc<Shell>,
        address: std::net::SocketAddr,
        browser: Arc<dyn Browser>,
    ) -> Arc<Self> {
        let (stop, _) = tokio::sync::watch::channel(false);
        Arc::new(Self {
            shell,
            url: format!("http://{address}"),
            browser,
            stop,
            actions: tokio::sync::Mutex::new(()),
        })
    }
    pub async fn stopped(&self) {
        let mut receiver = self.stop.subscribe();
        while !*receiver.borrow_and_update() {
            if receiver.changed().await.is_err() {
                break;
            }
        }
    }
    pub fn begin_shutdown(&self) {
        self.stop.send_replace(true);
    }
    pub async fn execute(
        &self,
        action: Action,
        key: &str,
    ) -> Result<serde_json::Value, CommandError> {
        let _guard = self.actions.lock().await;
        self.shell
            .maintenance
            .as_ref()
            .ok_or(CommandError {
                code: ErrorCode::Unavailable,
            })?
            .owner_access(key)
            .await?;
        if *self.stop.borrow() {
            return Err(CommandError {
                code: ErrorCode::Unavailable,
            });
        }
        match action {
            Action::Status => (),
            Action::Open => {
                let browser = self.browser.clone();
                let url = self.url.clone();
                tokio::task::spawn_blocking(move || browser.open(&url))
                    .await
                    .map_err(|_| CommandError {
                        code: ErrorCode::Unavailable,
                    })?
                    .map_err(|_| CommandError {
                        code: ErrorCode::Unavailable,
                    })?;
            }
            Action::Stop => self.begin_shutdown(),
        }
        Ok(serde_json::json!({"url":self.url,"stopping":*self.stop.borrow()}))
    }
    pub fn router(self: &Arc<Self>) -> Router {
        Router::new()
            .route("/v1/application", post(dispatch))
            .layer(DefaultBodyLimit::max(1024))
            .with_state(self.clone())
    }
}
async fn dispatch(
    State(application): State<Arc<Application>>,
    headers: HeaderMap,
    body: Result<Bytes, axum::extract::rejection::BytesRejection>,
) -> (
    [(&'static str, &'static str); 2],
    Json<CommandResponse<serde_json::Value>>,
) {
    let result = async {
        zedone_adapters::http::validate_origin(&headers, None)?;
        if headers.contains_key("sec-fetch-site")
            || headers.get_all("host").iter().count() != 1
            || headers.get("host").and_then(|h| h.to_str().ok()) != Some("zedone.invalid")
        {
            return Err(CommandError::new(ErrorCode::AccessDenied));
        }
        let key = zedone_adapters::http::extract_authorization(&headers, "Bearer ")?;
        zedone_adapters::http::require_json_content_type(&headers, false)?;
        let request: Request = serde_json::from_slice(&body.map_err(|_| CommandError::invalid())?)
            .map_err(|_| CommandError::invalid())?;
        application
            .execute(request.action, key)
            .await
            .map(|result| Execution {
                result,
                replayed: false,
            })
    }
    .await;
    (zedone_adapters::http::SECURITY_HEADERS, Json(result.into()))
}
