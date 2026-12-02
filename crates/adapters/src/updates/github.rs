use super::*;
use axum::body::Bytes;
use http_body_util::{BodyExt, Empty, Limited};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use zedone_storage::updates::UpdateFeed;

const ENDPOINT: &str = "/repos/Zeyafix/zedone/releases?per_page=100";
const MAX_BYTES: usize = 1024 * 1024;
const MAX_PAGES: usize = 10;

pub struct GitHub;
#[derive(Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
}

fn failed() -> (UpdateFailure, u64) {
    (UpdateFailure::InvalidFeed, 0)
}
fn network() -> (UpdateFailure, u64) {
    (UpdateFailure::Network, 0)
}

pub fn select(bytes: &[u8], feed: &mut UpdateFeed) -> Result<usize, (UpdateFailure, u64)> {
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
            });
        }
    }
    Ok(count)
}

async fn request(
    path: &str,
    etag: Option<&str>,
) -> Result<(hyper::HeaderMap, hyper::StatusCode, Bytes), (UpdateFailure, u64)> {
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| network())?
    .with_root_certificates(roots)
    .with_no_client_auth();
    let tcp = tokio::net::TcpStream::connect(("api.github.com", 443))
        .await
        .map_err(|_| network())?;
    let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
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
