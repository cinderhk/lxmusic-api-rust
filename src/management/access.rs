use crate::{
    app::AppState,
    error::{ApiError, Result},
    providers::epoch,
};
use axum::{
    body::{Body, to_bytes},
    extract::{ConnectInfo, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::Next,
    response::{Html, IntoResponse, Response},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::net::{IpAddr, SocketAddr};

const LIMIT: u8 = 3;
const DAY: u64 = 24 * 60 * 60;
const PAGE: &str = include_str!("../../web/dist/index.html");

enum Access {
    Allowed,
    Denied,
    Replayed,
    Locked(u64),
}

fn record(db: &Connection, ip: &str, now: u64) -> rusqlite::Result<Option<(u8, u64)>> {
    db.query_row(
        "SELECT failures,expires_at FROM admin_attempts WHERE ip=?1 AND expires_at>?2",
        params![ip, now],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )
    .optional()
}

fn check(
    db: &mut Connection,
    ip: &str,
    proof: Option<&crate::signature::Proof>,
    now: u64,
) -> rusqlite::Result<Access> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let previous = record(&tx, ip, now)?;
    let result = match (previous, proof) {
        (Some((LIMIT, until)), _) => Access::Locked(until - now),
        (_, None) => Access::Denied,
        (_, Some(p)) if p.valid => {
            if !p.claim(&tx, now)? {
                return Ok(Access::Replayed);
            }
            if previous.is_some() {
                tx.execute("DELETE FROM admin_attempts WHERE ip=?1", [ip])?;
            }
            Access::Allowed
        }
        (_, Some(_)) => {
            let count = previous.map_or(1, |(n, _)| n + 1);
            tx.execute("DELETE FROM admin_attempts WHERE expires_at<=?1", [now])?;
            tx.execute("INSERT INTO admin_attempts(ip,failures,expires_at) VALUES(?1,?2,?3)
                ON CONFLICT(ip) DO UPDATE SET failures=excluded.failures,expires_at=excluded.expires_at",
                params![ip,count,now+DAY])?;
            if count == LIMIT {
                Access::Locked(DAY)
            } else {
                Access::Denied
            }
        }
    };
    tx.commit()?;
    Ok(result)
}

fn client_ip(peer: SocketAddr, headers: &HeaderMap, trusted: &[IpAddr]) -> IpAddr {
    let mut ip = peer.ip().to_canonical();
    // Only walk the chain while the hop supplying the next address is trusted.
    for field in headers.get_all("x-forwarded-for").iter().rev() {
        let Ok(text) = field.to_str() else { break };
        for value in text.rsplit(',') {
            if !trusted.iter().any(|addr| addr.to_canonical() == ip) {
                return ip;
            }
            let Ok(next) = value.trim().parse::<IpAddr>() else {
                return ip;
            };
            ip = next.to_canonical();
        }
    }
    ip
}

pub(super) async fn page(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Response> {
    let ip = client_ip(peer, &headers, &state.config.accounts.trusted_proxies).to_string();
    let wait = state
        .database
        .run(move |db| {
            let now = epoch();
            Ok(match record(db, &ip, now)? {
                Some((LIMIT, until)) => Some(until - now),
                _ => None,
            })
        })
        .await?;
    Ok(match wait {
        Some(seconds) => {
            Html(PAGE.replacen("data-wait=\"0\"", &format!("data-wait=\"{seconds}\""), 1))
                .into_response()
        }
        None => Html(PAGE).into_response(),
    })
}

pub(super) async fn authenticate(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Result<Response> {
    let settings = &state.config.accounts;
    let ip = client_ip(peer, req.headers(), &settings.trusted_proxies);
    let (parts, body) = req.into_parts();
    let bytes = to_bytes(body, 64 * 1024)
        .await
        .map_err(|err| ApiError::bad("无法读取管理请求或请求过大").caused_by(&err))?;
    let mut req = Request::from_parts(parts, Body::empty());
    let proof = crate::signature::verify(&req, &bytes, std::slice::from_ref(&settings.admin_key));
    *req.body_mut() = Body::from(bytes);
    let valid = proof.as_ref().map(|v| v.valid);
    let decision = state
        .database
        .run(move |db| check(db, &ip.to_string(), proof.as_ref(), epoch()))
        .await?;
    let mut response = match decision {
        Access::Allowed => return Ok(next.run(req).await),
        Access::Replayed => return Err(crate::signature::denied()),
        Access::Denied if valid.is_none() => crate::signature::denied().into_response(),
        Access::Denied => ApiError::new(StatusCode::FORBIDDEN, "管理密钥无效").into_response(),
        Access::Locked(seconds) => {
            tracing::debug!(retry_after_secs = seconds, "Admin access locked");
            let mut response =
                ApiError::new(StatusCode::TOO_MANY_REQUESTS, "此 IP 的后台登录已锁定")
                    .into_response();
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
            response
        }
    };
    response
        .headers_mut()
        .insert("x-admin-auth", HeaderValue::from_static("denied"));
    Ok(response)
}
