//! LX1 authentication for the playback and management APIs.
use crate::{
    database::Database,
    error::{ApiError, Result},
    providers::epoch,
    request_context::single_header,
};
use axum::{extract::Request, http::StatusCode};
use ring::{digest, hmac};
use rusqlite::{Connection, params};

const WINDOW: u64 = 60;

pub(crate) fn denied() -> ApiError {
    ApiError::new(
        StatusCode::FORBIDDEN,
        "请求签名无效、已过期或已使用，请检查密钥和设备时间",
    )
}

pub(crate) struct Proof {
    pub valid: bool,
    nonce: [u8; 16],
    timestamp: u64,
}

// None means missing or malformed headers. Only a well-formed wrong MAC counts
// as a failed admin login. Sign the exact request target, before query decoding.
pub(crate) fn verify(req: &Request, body: &[u8], keys: &[String]) -> Option<Proof> {
    let headers = req.headers();
    let field = |name: &'static str| {
        single_header(headers, name).or_else(|| {
            tracing::debug!(
                field = name,
                header_present = headers.contains_key(name),
                "Signature rejected"
            );
            None
        })
    };
    let time = field("x-lx-timestamp")?;
    let Some(timestamp) = time.parse::<u64>().ok().filter(|t| time == t.to_string()) else {
        tracing::debug!(
            field = "x-lx-timestamp",
            bytes = time.len(),
            "Signature rejected"
        );
        return None;
    };
    let skew_secs = timestamp.abs_diff(epoch());
    if skew_secs > WINDOW {
        tracing::debug!(skew_secs, window_secs = WINDOW, "Signature rejected");
        return None;
    }
    let random = field("x-lx-nonce")?;
    let mut nonce = [0; 16];
    if hex::decode_to_slice(random, &mut nonce).is_err() {
        tracing::debug!(
            field = "x-lx-nonce",
            bytes = random.len(),
            "Signature rejected"
        );
        return None;
    }
    let mut tag = [0; 32];
    let signature = field("x-lx-signature")?;
    if hex::decode_to_slice(signature, &mut tag).is_err() {
        tracing::debug!(
            field = "x-lx-signature",
            bytes = signature.len(),
            "Signature rejected"
        );
        return None;
    }
    let target = req.uri().path_and_query()?.as_str();
    let hash = hex::encode(digest::digest(&digest::SHA256, body));
    let message = format!("LX1\n{}\n{target}\n{time}\n{random}\n{hash}", req.method());
    let valid = keys.iter().any(|secret| {
        let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
        hmac::verify(&key, message.as_bytes(), &tag).is_ok()
    });
    if !valid {
        tracing::debug!(valid, signing_keys = keys.len(), "Signature rejected");
    }
    Some(Proof {
        valid,
        nonce,
        timestamp,
    })
}

impl Proof {
    // Store only verified nonces. A unique insert arbitrates concurrent requests
    // and survives a restart, even for a client clock ahead of the server.
    pub fn claim(&self, db: &Connection, now: u64) -> rusqlite::Result<bool> {
        if !self.valid || now.abs_diff(self.timestamp) > WINDOW {
            tracing::debug!(
                valid = self.valid,
                skew_secs = now.abs_diff(self.timestamp),
                window_secs = WINDOW,
                "Signature rejected"
            );
            return Ok(false);
        }
        db.execute("DELETE FROM api_nonces WHERE expires_at < ?1", [now])?;
        let inserted = db.execute(
            "INSERT OR IGNORE INTO api_nonces(nonce, expires_at) VALUES(?1,?2)",
            params![self.nonce, self.timestamp + WINDOW],
        )? == 1;
        if !inserted {
            tracing::debug!(nonce_inserted = inserted, "Signature rejected");
        }
        Ok(inserted)
    }

    pub async fn consume(self, database: &Database) -> Result<()> {
        if !self.valid {
            return Err(denied());
        }
        let accepted = database
            .run(move |db| {
                let tx = db.transaction()?;
                let accepted = self.claim(&tx, epoch())?;
                tx.commit()?;
                Ok(accepted)
            })
            .await?;
        if accepted { Ok(()) } else { Err(denied()) }
    }
}
