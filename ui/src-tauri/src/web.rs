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
