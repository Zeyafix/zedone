use crate::{
    channel::{self, Fingerprint, Identity},
    secrets::Secret,
};
use axum::{Router, body::Bytes};
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::Incoming,
    service::{Service as _, service_fn},
};
use hyper_util::{rt::TokioIo, service::TowerToHyperService};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Notify, oneshot},
    task::{JoinHandle, JoinSet},
    time::{Instant, timeout, timeout_at},
};
use tokio_rustls::TlsAcceptor;
use zedone_core::{
    command::Command,
    error::ErrorCode,
    snapshots::ImportSpace,
    spaces::{ListSpaces, RestoreSpace, TrashSpace},
    wire::CommandResponse,
};

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(15);
const COMMAND_RESPONSE_TIMEOUT: Duration = Duration::from_secs(10);
const EXTENDED_RESPONSE_TIMEOUT: Duration = Duration::from_secs(60);

pub(crate) fn has_extended_response_timeout(operation: &str) -> bool {
    matches!(
        operation,
        ImportSpace::NAME | ListSpaces::NAME | RestoreSpace::NAME | TrashSpace::NAME
    )
}

#[derive(Clone, Default)]
pub(crate) struct ExtendedResponseBodyReceived(Arc<Notify>);

impl ExtendedResponseBodyReceived {
    pub(crate) fn notify(&self) {
        self.0.notify_one();
    }
}

pub async fn connect(address: SocketAddr) -> Result<TcpStream, ErrorCode> {
    tokio::time::timeout(Duration::from_secs(5), TcpStream::connect(address))
        .await
        .map_err(|_| ErrorCode::Unavailable)?
        .map_err(|_| ErrorCode::Unavailable)
}

pub async fn local_command(
    endpoint: &str,
    key: &str,
    body: &[u8],
) -> Result<CommandResponse<serde_json::Value>, ErrorCode> {
    local_command_for(endpoint, "maintenance.execute", key, body).await
}

pub async fn local_command_for(
    endpoint: &str,
    operation: &str,
    key: &str,
    body: &[u8],
) -> Result<CommandResponse<serde_json::Value>, ErrorCode> {
    if !matches!(
        operation,
        "maintenance.execute" | "installation.cleanup" | "installation.setup"
    ) {
        return Err(ErrorCode::InvalidRequest);
    }
    let address: SocketAddr = endpoint
        .strip_prefix("http://")
        .ok_or(ErrorCode::InvalidRequest)?
        .parse()
        .map_err(|_| ErrorCode::InvalidRequest)?;
    if !address.ip().is_loopback()
        || body.len() > crate::MAX_REQUEST_BYTES
        || key.len() != 64
        || !key.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(ErrorCode::InvalidRequest);
    }
    let mut authorization = hyper::header::HeaderValue::from_str(&format!("Bearer {key}"))
        .map_err(|_| ErrorCode::InvalidRequest)?;
    authorization.set_sensitive(true);
    let request = hyper::Request::builder()
        .method("POST")
        .uri(format!("/v1/commands/{operation}"))
        .header("host", address.to_string())
        .header("authorization", authorization)
        .header("content-type", "application/json")
        .header("connection", "close")
        .body(Full::new(Bytes::copy_from_slice(body)))
        .map_err(|_| ErrorCode::InvalidRequest)?;
    let tcp = connect(address).await?;
    tokio::time::timeout(Duration::from_secs(10), async {
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tcp))
            .await
            .map_err(|_| ErrorCode::OutcomeUnknown)?;
        let send = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| ErrorCode::OutcomeUnknown)?;
            if response.status() != hyper::StatusCode::OK {
                return Err(ErrorCode::OutcomeUnknown);
            }
            let bytes = Limited::new(response.into_body(), crate::MAX_EXCHANGE_BYTES)
                .collect()
                .await
                .map_err(|_| ErrorCode::OutcomeUnknown)?
                .to_bytes();
            serde_json::from_slice(&bytes).map_err(|_| ErrorCode::OutcomeUnknown)
        };
        let (result, _) = tokio::join!(send, connection);
        result
    })
    .await
    .map_err(|_| ErrorCode::OutcomeUnknown)?
}

pub async fn command(
    address: SocketAddr,
    pin: Fingerprint,
    path: &str,
    key: &[u8],
    body: &[u8],
) -> Result<CommandResponse<serde_json::Value>, ErrorCode> {
    let operation = path.strip_prefix("/v1/commands/").unwrap_or("");
    if body.len() > crate::request_limit(operation)
        || !path.starts_with("/v1/")
        || path.contains(['\r', '\n', '?', '#'])
    {
        return Err(ErrorCode::InvalidRequest);
    }
    let tls = channel::connect(connect(address).await?, pin)
        .await
        .map_err(|_| ErrorCode::AccessDenied)?;
    let key = Secret::new(
        key.iter()
            .flat_map(|b| format!("{b:02x}").into_bytes())
            .collect(),
    );
    let mut authorization =
        hyper::header::HeaderValue::from_bytes(&[b"Bearer ".as_slice(), key.as_slice()].concat())
            .map_err(|_| ErrorCode::InvalidRequest)?;
    authorization.set_sensitive(true);
    let request = hyper::Request::builder()
        .method("POST")
        .uri(path)
        .header("host", "zedone.invalid")
        .header("authorization", authorization)
        .header("content-type", "application/json")
        .header("connection", "close")
        .body(Full::new(Bytes::copy_from_slice(body)))
        .map_err(|_| ErrorCode::InvalidRequest)?;
    let response_timeout = if has_extended_response_timeout(operation) {
        EXTENDED_RESPONSE_TIMEOUT
    } else {
        COMMAND_RESPONSE_TIMEOUT
    };
    timeout(response_timeout, async {
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|_| ErrorCode::OutcomeUnknown)?;
        let send = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| ErrorCode::OutcomeUnknown)?;
            if response.status() != hyper::StatusCode::OK {
                return Err(ErrorCode::OutcomeUnknown);
            }
            let bytes = Limited::new(response.into_body(), crate::response_limit(operation))
                .collect()
                .await
                .map_err(|_| ErrorCode::OutcomeUnknown)?
                .to_bytes();
            serde_json::from_slice(&bytes).map_err(|_| ErrorCode::OutcomeUnknown)
        };
        let (result, _) = tokio::join!(send, connection);
        result
    })
    .await
    .map_err(|_| ErrorCode::OutcomeUnknown)?
}

pub struct SecureListener {
    pub address: SocketAddr,
    stop: Option<oneshot::Sender<()>>,
    task: Option<JoinHandle<()>>,
}
impl SecureListener {
    pub async fn start(
        address: SocketAddr,
        identity: Arc<Identity>,
        router: Router,
    ) -> Result<Self, ErrorCode> {
        let acceptor = identity.acceptor().map_err(|_| ErrorCode::Unavailable)?;
        let listener = TcpListener::bind(address)
            .await
            .map_err(|_| ErrorCode::Unavailable)?;
        let address = listener.local_addr().map_err(|_| ErrorCode::Unavailable)?;
        let (stop, mut stopping) = oneshot::channel();
        let task = tokio::spawn(async move {
            let mut tasks = JoinSet::new();
            loop {
                tokio::select! {
                    _ = &mut stopping => break,
                    _ = tasks.join_next(), if !tasks.is_empty() => (),
                    accepted = listener.accept() => {
                        let Ok((stream, _)) = accepted else { break };
                        if tasks.len() >= 8 { continue; }
                        tasks.spawn(serve_connection(stream, acceptor.clone(), router.clone()));
                    }
                }
            }
            while tasks.join_next().await.is_some() {}
        });
        Ok(Self {
            address,
            stop: Some(stop),
            task: Some(task),
        })
    }
    pub async fn shutdown(mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(task) = self.task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for SecureListener {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

async fn serve_connection(stream: TcpStream, acceptor: TlsAcceptor, router: Router) {
    let deadline = Instant::now() + CONNECTION_TIMEOUT;
    let Ok(Ok(tls)) = timeout_at(deadline, channel::accept(&acceptor, stream)).await else {
        return;
    };
    let extended_body = ExtendedResponseBodyReceived::default();
    let router = TowerToHyperService::new(router);
    let service = service_fn(|mut request: hyper::Request<Incoming>| {
        request.extensions_mut().insert(extended_body.clone());
        router.call(request)
    });
    let connection = hyper::server::conn::http1::Builder::new()
        .keep_alive(false)
        .max_buf_size(8192)
        .serve_connection(TokioIo::new(tls), service);
    tokio::pin!(connection);
    let body_received = timeout_at(deadline, async {
        tokio::select! {
            _ = extended_body.0.notified() => true,
            _ = &mut connection => false,
        }
    })
    .await;
    if matches!(body_received, Ok(true)) {
        let _ = timeout(EXTENDED_RESPONSE_TIMEOUT, connection).await;
    }
}
