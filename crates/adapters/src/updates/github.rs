use super::*;
use axum::body::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::io::Write;
use zedone_storage::updates::UpdateFeed;

const ENDPOINT: &str = "/repos/Zeyafix/zedone/releases?per_page=100";
const MAX_BYTES: usize = 1024 * 1024;
const MAX_PAGES: usize = 10;
const MAX_REDIRECTS: usize = 5;
const ALLOWED_DOWNLOAD_HOSTS: &[&str] = &[
    "github.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

pub struct GitHub;

#[derive(Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
    #[serde(default)]
    assets: Vec<Asset>,
}

fn failed() -> (UpdateFailure, u64) {
    (UpdateFailure::InvalidFeed, 0)
}
fn network() -> (UpdateFailure, u64) {
    (UpdateFailure::Network, 0)
}

pub(crate) fn parse_allowed_https_url(url: &str) -> Result<(String, String), UpdateFailure> {
    let rest = url
        .strip_prefix("https://")
        .ok_or(UpdateFailure::InvalidFeed)?;
    let (authority, path_and_query) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx..]),
        None => (rest, "/"),
    };
    if authority.is_empty()
        || authority.contains(['@', ':', ' ', '\r', '\n'])
        || path_and_query.contains([' ', '\r', '\n'])
    {
        return Err(UpdateFailure::InvalidFeed);
    }
    let host = authority.to_ascii_lowercase();
    if !ALLOWED_DOWNLOAD_HOSTS.contains(&host.as_str()) {
        return Err(UpdateFailure::InvalidFeed);
    }
    Ok((host, path_and_query.to_owned()))
}

fn canonical_asset_url(tag: &str, name: &str) -> String {
    format!("https://github.com/Zeyafix/zedone/releases/download/{tag}/{name}")
}

pub fn select(bytes: &[u8], feed: &mut UpdateFeed) -> Result<usize, (UpdateFailure, u64)> {
    select_for_target(bytes, feed, UpdateTarget::current_platform())
}

pub fn select_for_target(
    bytes: &[u8],
    feed: &mut UpdateFeed,
    target: Option<UpdateTarget>,
) -> Result<usize, (UpdateFailure, u64)> {
    let releases: Vec<Release> = serde_json::from_slice(bytes).map_err(|_| failed())?;
    if releases.len() > 100 {
        return Err(failed());
    }
    let count = releases.len();
    for r in releases {
        if r.draft {
            continue;
        }
        let (number, channel) = if let Some(v) = r.tag_name.strip_prefix("nightly-v") {
            if !r.prerelease {
                continue;
            }
            (v, UpdateChannel::Nightly)
        } else if let Some(v) = r.tag_name.strip_prefix('v') {
            if r.prerelease {
                continue;
            }
            (v, UpdateChannel::Stable)
        } else {
            continue;
        };
        let number = if channel == UpdateChannel::Stable && number.split('.').count() == 3 {
            format!("{number}.0")
        } else {
            number.to_owned()
        };
        let Some(version) = parse_version(&number) else {
            continue;
        };
        if r.html_url
            != format!(
                "https://github.com/Zeyafix/zedone/releases/tag/{}",
                r.tag_name
            )
        {
            return Err(failed());
        }
        let mut manifest_url = None;
        let mut signature_url = None;
        let mut package_url = None;
        let mut package_name = None;
        let mut package_bytes = None;
        let expected_pkg = target.map(|t| t.package_filename(channel, &number));
        for asset in &r.assets {
            if asset.name == "update-manifest.json" {
                let expected = canonical_asset_url(&r.tag_name, "update-manifest.json");
                if asset.browser_download_url == expected {
                    manifest_url = Some(expected);
                }
            } else if asset.name == "update-manifest.sig" {
                let expected = canonical_asset_url(&r.tag_name, "update-manifest.sig");
                if asset.browser_download_url == expected {
                    signature_url = Some(expected);
                }
            } else if let Some(pkg_file) = expected_pkg.as_deref()
                && asset.name == pkg_file
            {
                let expected = canonical_asset_url(&r.tag_name, pkg_file);
                if asset.browser_download_url == expected
                    && asset.size > 0
                    && asset.size <= MAX_PACKAGE_BYTES
                {
                    package_url = Some(expected);
                    package_name = Some(asset.name.clone());
                    package_bytes = Some(asset.size);
                }
            }
        }
        let slot = if channel == UpdateChannel::Stable {
            &mut feed.stable
        } else {
            &mut feed.nightly
        };
        if slot
            .as_ref()
            .is_none_or(|v| parse_version(&v.version).is_some_and(|old| version > old))
        {
            *slot = Some(UpdateRelease {
                version: number,
                channel,
                url: r.html_url,
                manifest_url,
                signature_url,
                package_url,
                package_name,
                package_bytes,
            });
        }
    }
    Ok(count)
}

fn tls_client_config() -> Result<Arc<rustls::ClientConfig>, UpdateFailure> {
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config =
        rustls::ClientConfig::builder_with_provider(Arc::new(crate::channel::crypto_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| UpdateFailure::Network)?
            .with_root_certificates(roots)
            .with_no_client_auth();
    Ok(Arc::new(config))
}

async fn request(
    path: &str,
    etag: Option<&str>,
) -> Result<(hyper::HeaderMap, hyper::StatusCode, Bytes), (UpdateFailure, u64)> {
    let config = tls_client_config().map_err(|_| network())?;
    let tcp = tokio::net::TcpStream::connect(("api.github.com", 443))
        .await
        .map_err(|_| network())?;
    let tls = tokio_rustls::TlsConnector::from(config)
        .connect("api.github.com".try_into().map_err(|_| network())?, tcp)
        .await
        .map_err(|_| network())?;
    let mut request = hyper::Request::builder()
        .uri(path)
        .header("host", "api.github.com")
        .header("user-agent", "ZeDone-update-check/1")
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2026-03-10")
        .header("connection", "close");
    if let Some(etag) = etag {
        request = request.header("if-none-match", etag);
    }
    let request = request.body(Empty::<Bytes>::new()).map_err(|_| failed())?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .map_err(|_| network())?;
    let send = async {
        let response = sender.send_request(request).await.map_err(|_| network())?;
        let status = response.status();
        let headers = response.headers().clone();
        let bytes = Limited::new(response.into_body(), MAX_BYTES)
            .collect()
            .await
            .map_err(|_| failed())?
            .to_bytes();
        Ok((headers, status, bytes))
    };
    let (result, _) = tokio::join!(send, connection);
    result
}

async fn download_small_https(url: &str, max_bytes: usize) -> Result<Vec<u8>, UpdateFailure> {
    let mut current_url = url.to_owned();
    let config = tls_client_config()?;
    for _ in 0..=MAX_REDIRECTS {
        let (host, path) = parse_allowed_https_url(&current_url)?;
        let tcp = tokio::net::TcpStream::connect((host.as_str(), 443))
            .await
            .map_err(|_| UpdateFailure::Network)?;
        let server_name = rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|_| UpdateFailure::Network)?;
        let tls = tokio_rustls::TlsConnector::from(config.clone())
            .connect(server_name, tcp)
            .await
            .map_err(|_| UpdateFailure::Network)?;
        let request = hyper::Request::builder()
            .uri(&path)
            .header("host", &host)
            .header("user-agent", "ZeDone-update-download/1")
            .header("accept", "application/octet-stream")
            .header("connection", "close")
            .body(Empty::<Bytes>::new())
            .map_err(|_| UpdateFailure::InvalidFeed)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|_| UpdateFailure::Network)?;
        let send = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| UpdateFailure::Network)?;
            let status = response.status();
            if status.is_redirection() {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or(UpdateFailure::InvalidFeed)?;
                return Ok(Err(location.to_owned()));
            }
            if status == hyper::StatusCode::TOO_MANY_REQUESTS
                || status == hyper::StatusCode::FORBIDDEN
            {
                return Err(UpdateFailure::RateLimited);
            }
            if status != hyper::StatusCode::OK {
                return Err(UpdateFailure::Network);
            }
            let bytes = Limited::new(response.into_body(), max_bytes)
                .collect()
                .await
                .map_err(|_| UpdateFailure::InvalidFeed)?
                .to_bytes();
            Ok(Ok(bytes.to_vec()))
        };
        let (result, _) = tokio::join!(send, connection);
        match result? {
            Ok(bytes) => return Ok(bytes),
            Err(next_url) => current_url = next_url,
        }
    }
    Err(UpdateFailure::InvalidFeed)
}

async fn download_package_https(
    url: &str,
    destination: &std::path::Path,
    expected_bytes: u64,
    mut cancel: watch::Receiver<u64>,
    cancel_at_or_above: u64,
    on_progress: &Arc<dyn Fn(u64, Option<u64>) + Send + Sync>,
) -> Result<(u64, [u8; 32]), UpdateFailure> {
    let mut current_url = url.to_owned();
    let config = tls_client_config()?;
    for _ in 0..=MAX_REDIRECTS {
        if *cancel.borrow() >= cancel_at_or_above {
            return Err(UpdateFailure::Cancelled);
        }
        let (host, path) = parse_allowed_https_url(&current_url)?;
        let tcp = tokio::net::TcpStream::connect((host.as_str(), 443))
            .await
            .map_err(|_| UpdateFailure::Network)?;
        let server_name = rustls::pki_types::ServerName::try_from(host.clone())
            .map_err(|_| UpdateFailure::Network)?;
        let tls = tokio_rustls::TlsConnector::from(config.clone())
            .connect(server_name, tcp)
            .await
            .map_err(|_| UpdateFailure::Network)?;
        let request = hyper::Request::builder()
            .uri(&path)
            .header("host", &host)
            .header("user-agent", "ZeDone-update-download/1")
            .header("accept", "application/octet-stream")
            .header("connection", "close")
            .body(Empty::<Bytes>::new())
            .map_err(|_| UpdateFailure::InvalidFeed)?;
        let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
            .await
            .map_err(|_| UpdateFailure::Network)?;
        let send = async {
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| UpdateFailure::Network)?;
            let status = response.status();
            if status.is_redirection() {
                let location = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .ok_or(UpdateFailure::InvalidFeed)?;
                return Ok(Err(location.to_owned()));
            }
            if status == hyper::StatusCode::TOO_MANY_REQUESTS
                || status == hyper::StatusCode::FORBIDDEN
            {
                return Err(UpdateFailure::RateLimited);
            }
            if status != hyper::StatusCode::OK {
                return Err(UpdateFailure::Network);
            }
            let content_len = response
                .headers()
                .get("content-length")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            if let Some(len) = content_len
                && len != expected_bytes
            {
                return Err(UpdateFailure::ChecksumMismatch);
            }

            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(destination)
                .map_err(|_| UpdateFailure::InstallFailed)?;
            let mut body = response.into_body();
            let mut hasher = Sha256::new();
            let mut downloaded: u64 = 0;
            let mut last_report: u64 = 0;
            loop {
                let next_frame = tokio::select! {
                    _ = cancel.changed() => {
                        if *cancel.borrow() >= cancel_at_or_above {
                            return Err(UpdateFailure::Cancelled);
                        }
                        continue;
                    }
                    next = body.frame() => next,
                };
                let Some(frame_res) = next_frame else {
                    break;
                };
                if *cancel.borrow() >= cancel_at_or_above {
                    return Err(UpdateFailure::Cancelled);
                }
                let frame = frame_res.map_err(|_| UpdateFailure::Network)?;
                if let Some(chunk) = frame.data_ref() {
                    downloaded = downloaded.saturating_add(chunk.len() as u64);
                    if downloaded > expected_bytes || downloaded > MAX_PACKAGE_BYTES {
                        return Err(UpdateFailure::ChecksumMismatch);
                    }
                    file.write_all(chunk)
                        .map_err(|_| UpdateFailure::InstallFailed)?;
                    hasher.update(chunk);
                    if downloaded.saturating_sub(last_report) >= 256 * 1024
                        || downloaded == expected_bytes
                    {
                        last_report = downloaded;
                        on_progress(downloaded, Some(expected_bytes));
                    }
                }
            }
            file.sync_all().map_err(|_| UpdateFailure::InstallFailed)?;
            if downloaded != expected_bytes {
                return Err(UpdateFailure::ChecksumMismatch);
            }
            let digest: [u8; 32] = hasher.finalize().into();
            Ok(Ok((downloaded, digest)))
        };
        let (result, _) = tokio::join!(send, connection);
        match result? {
            Ok(done) => return Ok(done),
            Err(next_url) => current_url = next_url,
        }
    }
    Err(UpdateFailure::InvalidFeed)
}

pub(super) fn next_page(
    headers: &hyper::HeaderMap,
) -> Result<Option<String>, (UpdateFailure, u64)> {
    let Some(link) = headers.get("link") else {
        return Ok(None);
    };
    let link = link.to_str().map_err(|_| failed())?;
    if link.len() > 8192 {
        return Err(failed());
    }
    for part in link.split(',') {
        let Some((url, relations)) = part.trim().split_once('>') else {
            return Err(failed());
        };
        if !relations.split(';').any(|s| s.trim() == "rel=\"next\"") {
            continue;
        }
        let path = url
            .strip_prefix("<https://api.github.com")
            .ok_or_else(failed)?;
        if !path.starts_with(&format!("{ENDPOINT}&page="))
            || path[ENDPOINT.len() + 6..].parse::<usize>().is_err()
        {
            return Err(failed());
        }
        return Ok(Some(path.into()));
    }
    Ok(None)
}

pub(super) async fn fetch_pages<F, Fut>(etag: Option<String>, request: F) -> FeedResult
where
    F: Fn(String, Option<String>) -> Fut,
    Fut:
        Future<Output = Result<(hyper::HeaderMap, hyper::StatusCode, Bytes), (UpdateFailure, u64)>>,
{
    let mut path = ENDPOINT.to_owned();
    let mut feed = UpdateFeed {
        stable: None,
        nightly: None,
        etag: None,
        unchanged: false,
    };
    let mut visited = std::collections::BTreeSet::new();
    for page in 0..MAX_PAGES {
        if !visited.insert(path.clone()) {
            return Err(failed());
        }
        let (headers, status, bytes) =
            request(path.clone(), if page == 0 { etag.clone() } else { None }).await?;
        if status == hyper::StatusCode::NOT_MODIFIED && page == 0 && etag.is_some() {
            feed.unchanged = true;
            return Ok(feed);
        }
        if status == hyper::StatusCode::FORBIDDEN || status == hyper::StatusCode::TOO_MANY_REQUESTS
        {
            let retry = headers
                .get("retry-after")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(60)
                .saturating_mul(1000);
            let reset = headers
                .get("x-ratelimit-reset")
                .and_then(|h| h.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0)
                .saturating_mul(1000);
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |t| t.as_millis() as u64);
            return Err((
                UpdateFailure::RateLimited,
                retry.max(reset.saturating_sub(now)).max(MANUAL_DELAY_MS),
            ));
        }
        if status != hyper::StatusCode::OK {
            return Err(network());
        }
        let count = select(&bytes, &mut feed)?;
        let next = next_page(&headers)?;
        if page == 0 && next.is_none() && count < 100 {
            feed.etag = headers
                .get("etag")
                .and_then(|h| h.to_str().ok())
                .filter(|s| s.len() <= 256)
                .map(str::to_owned);
        }
        match next {
            Some(next) => path = next,
            None => return Ok(feed),
        }
    }
    Err(failed())
}

impl UpdateSource for GitHub {
    fn fetch(&self, etag: Option<String>) -> Pin<Box<dyn Future<Output = FeedResult> + Send + '_>> {
        Box::pin(fetch_pages(etag, |path, etag| async move {
            request(&path, etag.as_deref()).await
        }))
    }
}

impl UpdateDownloader for GitHub {
    fn fetch_bytes(
        &self,
        url: String,
        max_bytes: usize,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, UpdateFailure>> + Send + '_>> {
        Box::pin(async move { download_small_https(&url, max_bytes).await })
    }

    fn download_to_file(
        &self,
        url: String,
        destination: std::path::PathBuf,
        expected_bytes: u64,
        cancel: watch::Receiver<u64>,
        cancel_generation: u64,
        on_progress: Arc<dyn Fn(u64, Option<u64>) + Send + Sync>,
    ) -> Pin<Box<dyn Future<Output = DownloadResult> + Send + '_>> {
        Box::pin(async move {
            download_package_https(
                &url,
                &destination,
                expected_bytes,
                cancel,
                cancel_generation,
                &on_progress,
            )
            .await
        })
    }
}
