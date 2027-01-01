use axum::extract::{ConnectInfo, Request};
use axum::http::{header, Extensions, HeaderMap, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

use crate::error::AppError;

/// Bounded in-memory fixed-window rate limiter keyed by (bucket, ip).
#[derive(Clone)]
pub struct RateLimiter {
    inner: Arc<Mutex<HashMap<(String, IpAddr), WindowState>>>,
    max_entries: usize,
}

struct WindowState {
    count: u32,
    window_start: Instant,
}

impl RateLimiter {
    pub fn new(max_entries: usize) -> Self {
        Self {
            inner: Arc::new(Mutex::new(HashMap::new())),
            max_entries,
        }
    }

    pub async fn check(&self, bucket: &str, ip: IpAddr, limit: u32, window: Duration) -> Result<(), AppError> {
        let now = Instant::now();
        let mut guard = self.inner.lock().await;

        if guard.len() >= self.max_entries {
            guard.retain(|_, v| now.duration_since(v.window_start) < window);
            if guard.len() >= self.max_entries {
                return Err(AppError::TooManyRequests(
                    "Server sedang sibuk. Silakan coba lagi sebentar.".to_string(),
                ));
            }
        }

        let key = (bucket.to_string(), ip);
        let entry = guard.entry(key).or_insert(WindowState {
            count: 0,
            window_start: now,
        });

        if now.duration_since(entry.window_start) >= window {
            entry.count = 0;
            entry.window_start = now;
        }

        if entry.count >= limit {
            return Err(AppError::TooManyRequests(
                "Terlalu banyak percobaan. Silakan tunggu beberapa saat.".to_string(),
            ));
        }

        entry.count += 1;
        Ok(())
    }
}

pub fn extract_client_ip(headers: &HeaderMap, extensions: &Extensions) -> IpAddr {
    // Only trust proxy header if explicitly terminated by your reverse proxy in production.
    if let Some(ip) = headers
        .get("x-forwarded-for")
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| raw.split(',').next())
        .and_then(|first| first.trim().parse::<IpAddr>().ok())
    {
        return ip;
    }

    extensions
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ci| ci.0.ip())
        .unwrap_or_else(|| IpAddr::from([127, 0, 0, 1]))
}

pub async fn security_headers(req: Request, next: Next) -> Response {
    let mut res = next.run(req).await;
    let headers = res.headers_mut();
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::X_FRAME_OPTIONS,
        HeaderValue::from_static("DENY"),
    );
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'self'; img-src 'self' data: blob:; style-src 'self' 'unsafe-inline'; script-src 'self'; frame-ancestors 'none'; base-uri 'self'",
        ),
    );
    headers.insert(
        header::STRICT_TRANSPORT_SECURITY,
        HeaderValue::from_static("max-age=63072000; includeSubDomains"),
    );
    res
}
