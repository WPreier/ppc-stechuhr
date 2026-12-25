// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Time-based one-time codes (TOTP, RFC 6238) with HMAC-SHA1, 6 digits, 30 seconds.
//!
//! SHA-1 is prescribed here by RFC 6238 and the common authenticator apps;
//! as an HMAC it is not affected by the collision attacks on SHA-1.

use ring::hmac;

use crate::crypto::{self, CryptoError};

pub const DIGITS: u32 = 6;
pub const PERIOD_SECS: u64 = 30;
pub const SECRET_LEN: usize = 20;
/// Allowed deviation in time steps (±30 s clock drift).
pub const SKEW: u64 = 1;

/// New secret (160 bits, RFC 4226 section 4).
pub fn new_secret() -> Result<[u8; SECRET_LEN], CryptoError> {
    crypto::random::<SECRET_LEN>()
}

/// Time step for Unix seconds.
#[must_use]
pub fn step(unix_secs: u64) -> u64 {
    unix_secs / PERIOD_SECS
}

/// HOTP value (RFC 4226) for a counter.
#[must_use]
pub fn code(secret: &[u8], counter: u64) -> u32 {
    let key = hmac::Key::new(hmac::HMAC_SHA1_FOR_LEGACY_USE_ONLY, secret);
    let tag = hmac::sign(&key, &counter.to_be_bytes());
    let h = tag.as_ref();
    let off = usize::from(h[h.len() - 1] & 0x0f);
    let bin = u32::from_be_bytes([h[off] & 0x7f, h[off + 1], h[off + 2], h[off + 3]]);
    bin % 10u32.pow(DIGITS)
}

/// Checks an entered code. Returns the matching time step so that the
/// caller can store it and reject reuse (replay):
/// only steps greater than `last_used` are accepted.
#[must_use]
pub fn verify(secret: &[u8], input: &str, unix_secs: u64, last_used: Option<u64>) -> Option<u64> {
    let input = input.trim();
    if input.len() != DIGITS as usize || !input.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let given: u32 = input.parse().ok()?;
    let now = step(unix_secs);
    let mut hit = None;
    // Check all candidates (no early return), comparison without branching on digits.
    for s in now.saturating_sub(SKEW)..=now + SKEW {
        let ok = crypto::constant_time_eq(&code(secret, s).to_be_bytes(), &given.to_be_bytes());
        if ok && last_used.is_none_or(|l| s > l) {
            hit = Some(s);
        }
    }
    hit
}

/// `otpauth://` URI for QR codes in authenticator apps.
#[must_use]
pub fn otpauth_uri(issuer: &str, account: &str, secret: &[u8]) -> String {
    format!(
        "otpauth://totp/{}:{}?secret={}&issuer={}&algorithm=SHA1&digits={DIGITS}&period={PERIOD_SECS}",
        pct(issuer),
        pct(account),
        crypto::b32_encode(secret),
        pct(issuer)
    )
}

fn pct(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'@') {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RFC_SECRET: &[u8] = b"12345678901234567890";

    #[test]
    fn rfc4226_hotp_vectors() {
        let expected = [755_224, 287_082, 359_152, 969_429, 338_314, 254_676, 287_922, 162_583, 399_871, 520_489];
        for (i, e) in expected.iter().enumerate() {
            assert_eq!(code(RFC_SECRET, i as u64), *e);
        }
    }

    #[test]
    fn rfc6238_totp_vectors_sha1() {
        // RFC 6238 appendix B (8 digits), here the last 6 digits.
        for (t, e) in [(59u64, 287_082), (1_111_111_109, 81_804), (1_234_567_890, 5_924), (2_000_000_000, 279_037)] {
            assert_eq!(code(RFC_SECRET, step(t)), e, "t={t}");
        }
    }

    #[test]
    fn verify_window_and_replay() {
        let t = 1_234_567_890;
        let c = format!("{:06}", code(RFC_SECRET, step(t)));
        assert_eq!(verify(RFC_SECRET, &c, t, None), Some(step(t)));
        assert_eq!(verify(RFC_SECRET, &c, t + 30, None), Some(step(t)), "one step of drift");
        assert_eq!(verify(RFC_SECRET, &c, t + 90, None), None, "too old");
        assert_eq!(verify(RFC_SECRET, &c, t, Some(step(t))), None, "Replay");
        assert_eq!(verify(RFC_SECRET, "12345", t, None), None);
        assert_eq!(verify(RFC_SECRET, "12a456", t, None), None);
    }

    #[test]
    fn uri_is_encoded() {
        let u = otpauth_uri("PPC-Time", "a b@ppc.at", b"foo");
        assert!(u.starts_with("otpauth://totp/PPC-Time:a%20b@ppc.at?secret=MZXW6&issuer=PPC-Time"));
    }
}
