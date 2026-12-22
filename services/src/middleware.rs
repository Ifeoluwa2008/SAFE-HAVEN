/// Middleware for DDoS protection (issue #1124).
///
/// Client-IP extraction only honors `X-Forwarded-For` / `CF-Connecting-IP`
/// when `TRUST_PROXY_HEADERS=true`: those headers are caller-controlled, so
/// trusting them unconditionally let any client mint a fresh identity per
/// request and walk straight past the per-IP limit. Deployments behind a
/// proxy that strips/sets these headers opt in explicitly.
///
/// Rejections are `429` with `Retry-After` and `X-RateLimit-Remaining`
/// headers so well-behaved clients can back off instead of hammering.
use axum::{
    body::Body,
    extract::{ConnectInfo, State},
    http::{header, HeaderValue, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;

use crate::config::IpRateLimitConfig;
use crate::ddos_protection::DdosProtectionState;
use crate::models::UserTier;
use serde_json;

/// Whether forwarding headers may be trusted for client-IP extraction.
pub fn trust_proxy_headers() -> bool {
    std::env::var("TRUST_PROXY_HEADERS")
        .map(|v| v.eq_ignore_ascii_case("true") || v == "1")
        .unwrap_or(false)
}

/// Extract client IP from request.
fn extract_client_ip<B>(req: &Request<B>, trust_proxy: bool) -> Option<IpAddr> {
    if trust_proxy {
        if let Some(forwarded) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|h| h.to_str().ok())
        {
            if let Some(ip_str) = forwarded.split(',').next() {
                if let Ok(ip) = ip_str.trim().parse::<IpAddr>() {
                    return Some(ip);
                }
            }
        }
        if let Some(cf_ip) = req
            .headers()
            .get("cf-connecting-ip")
            .and_then(|h| h.to_str().ok())
        {
            if let Ok(ip) = cf_ip.parse::<IpAddr>() {
                return Some(ip);
            }
        }
        if let Some(real_ip) = req.headers().get("x-real-ip").and_then(|h| h.to_str().ok()) {
            if let Ok(ip) = real_ip.parse::<IpAddr>() {
                return Some(ip);
            }
        }
    }
    // Socket address: the one identity the caller cannot spoof.
    req.extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|info| info.0.ip())
}

/// Get user tier from request headers.
fn get_user_tier(req: &Request<Body>) -> UserTier {
    req.headers()
        .get("x-user-tier")
        .and_then(|h| h.to_str().ok())
        .and_then(|s| match s {
            "premium" => Some(UserTier::Premium),
            "authenticated" => Some(UserTier::Authenticated),
            _ => None,
        })
        .unwrap_or(UserTier::Free)
}

/// DDoS protection middleware.
pub async fn ddos_protection(
    State(state): State<Arc<DdosProtectionState>>,
    req: Request<Body>,
    next: Next,
) -> Response {
    if !state.config.enable_ip_rate_limiting {
        return next.run(req).await;
    }
    let ip = match extract_client_ip(&req, trust_proxy_headers()) {
        Some(ip) => ip,
        None => {
            return (
                StatusCode::BAD_REQUEST,
                "Could not extract client IP".to_string(),
            )
                .into_response()
        }
    };
    let _endpoint = req.uri().path().to_string();
    let _user_tier = get_user_tier(&req);
    let limit = state.rate_limiter.ip_config.default_requests_per_minute;
    let decision = state.rate_limiter.check_limit_detailed(ip, limit);
    if decision.allowed {
        if state.config.log_violations {
            tracing::debug!("Rate limit check passed for IP: {}", ip);
        }
        let mut response = next.run(req).await;
        if let Ok(value) = HeaderValue::from_str(&decision.remaining.to_string()) {
            response
                .headers_mut()
                .insert("x-ratelimit-remaining", value);
        }
        response
    } else {
        if state.config.log_violations {
            tracing::warn!("Rate limit violation for IP {}: {:?}", ip, decision.reason);
        }
        let body = serde_json::json!({
            "error": "rate_limit_exceeded",
            "message": decision.reason.clone().unwrap_or_else(|| "Rate limit exceeded".to_string())
        })
        .to_string();
        let mut response = (StatusCode::TOO_MANY_REQUESTS, body).into_response();
        if let Some(retry_after) = decision.retry_after {
            let secs = retry_after.as_secs().max(1);
            if let Ok(value) = HeaderValue::from_str(&secs.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
        }
        response
            .headers_mut()
            .insert("x-ratelimit-remaining", HeaderValue::from_static("0"));
        response
    }
}

impl IpRateLimitConfig {
    pub fn default_requests_per_minute(&self) -> u32 {
        self.default_requests_per_minute
    }
    pub fn authenticated_requests_per_minute(&self) -> u32 {
        self.authenticated_requests_per_minute
    }
    pub fn premium_requests_per_minute(&self) -> u32 {
        self.premium_requests_per_minute
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Request as HttpRequest;
    use std::net::SocketAddr;

    #[test]
    fn forwarded_for_is_ignored_unless_proxy_is_trusted() {
        let mut req = HttpRequest::builder()
            .uri("/api/status")
            .header("x-forwarded-for", "203.0.113.99")
            .body(Body::empty())
            .unwrap();
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([198, 51, 100, 7], 12345))));
        assert_eq!(
            extract_client_ip(&req, false),
            Some(IpAddr::from([198, 51, 100, 7]))
        );
        assert_eq!(
            extract_client_ip(&req, true),
            Some(IpAddr::from([203, 0, 113, 99]))
        );
    }
}
