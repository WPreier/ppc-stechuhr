// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Hilfen für Anmeldung und Sessions: Tokens, Cookies, Sperrdauer, Ratenbegrenzung.
//!
//! Die eigentlichen Abläufe (Anmeldung, Prüfung der Session) stehen in `api.rs`,
//! weil sie Datenbank und HTTP verbinden.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use http::{HeaderMap, HeaderValue, header};

use crate::crypto::{self, CryptoError};

/// Cookie für Browser-Sessions. Das Präfix `__Host-` erzwingt im Browser `Secure`,
/// `Path=/` und keinen `Domain`-Wert (kein Teilen mit Subdomains).
pub const COOKIE: &str = "__Host-stechuhr_session";
/// Header, in dem Browser-Clients das CSRF-Token mitschicken.
pub const CSRF_HEADER: &str = "x-csrf-token";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Browser: Token im Cookie, zusätzlich CSRF-Token bei ändernden Anfragen.
    Web,
    /// Mobile App: Token im `Authorization: Bearer`-Header.
    App,
}

impl Kind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Web => "web",
            Self::App => "app",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "web" => Some(Self::Web),
            "app" => Some(Self::App),
            _ => None,
        }
    }
}

/// Neues zufälliges Token (256 Bit, hex).
pub fn new_token() -> Result<String, CryptoError> {
    Ok(crypto::hex_encode(&crypto::random::<32>()?))
}

/// Gültiges Token-Format: genau 64 Hex-Zeichen (Kleinbuchstaben).
#[must_use]
pub fn is_token(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Liefert das vorgelegte Token und woher es kam. Bearer hat Vorrang vor dem Cookie.
#[must_use]
pub fn presented_token(headers: &HeaderMap) -> Option<(String, Kind)> {
    if let Some(v) = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        return v.strip_prefix("Bearer ").map(|t| (t.trim().to_owned(), Kind::App));
    }
    for v in headers.get_all(header::COOKIE) {
        let Ok(v) = v.to_str() else { continue };
        for part in v.split(';') {
            if let Some(t) = part.trim().strip_prefix(COOKIE).and_then(|r| r.strip_prefix('=')) {
                return Some((t.to_owned(), Kind::Web));
            }
        }
    }
    None
}

#[must_use]
pub fn set_cookie(token: &str, max_age_secs: i64) -> Option<HeaderValue> {
    HeaderValue::from_str(&format!(
        "{COOKIE}={token}; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age={max_age_secs}"
    ))
    .ok()
}

#[must_use]
pub fn clear_cookie() -> HeaderValue {
    HeaderValue::from_static("__Host-stechuhr_session=; Path=/; Secure; HttpOnly; SameSite=Strict; Max-Age=0")
}

/// Sperrdauer in Sekunden nach `failures` Fehlversuchen, oder `None` (noch keine Sperre).
/// Ab `max` Fehlversuchen `base_minutes`, danach je Fehlversuch doppelt, höchstens 24 h.
#[must_use]
pub fn lockout_secs(failures: u32, max: u32, base_minutes: u32) -> Option<i64> {
    let over = failures.checked_sub(max)?;
    let base = i64::from(base_minutes) * 60;
    Some(base.saturating_mul(1i64 << over.min(16)).min(86_400))
}

/// Einfache Ratenbegrenzung je Client-IP mit festem Minutenfenster (im Speicher).
#[derive(Debug, Default)]
pub struct RateLimiter {
    slots: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

const WINDOW: Duration = Duration::from_secs(60);
const MAX_TRACKED: usize = 100_000;

impl RateLimiter {
    /// `true`, wenn der Versuch erlaubt ist (und zählt ihn).
    pub fn check(&self, ip: IpAddr, limit: u32) -> bool {
        let now = Instant::now();
        let Ok(mut map) = self.slots.lock() else { return false };
        if map.len() >= MAX_TRACKED {
            map.retain(|_, (start, _)| now.duration_since(*start) < WINDOW);
            if map.len() >= MAX_TRACKED {
                // Überlauf (z. B. verteilter Angriff): fail-closed für neue Adressen.
                return map.get(&ip).is_some_and(|(_, n)| *n < limit);
            }
        }
        let slot = map.entry(ip).or_insert((now, 0));
        if now.duration_since(slot.0) >= WINDOW {
            *slot = (now, 0);
        }
        if slot.1 >= limit {
            return false;
        }
        slot.1 += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        let t = new_token().unwrap();
        assert!(is_token(&t));
        assert!(!is_token(&t.to_uppercase()));
        assert!(!is_token(&t[1..]));
        assert_ne!(t, new_token().unwrap());
    }

    #[test]
    fn token_sources() {
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("a=b; __Host-stechuhr_session=abc; c=d"));
        assert_eq!(presented_token(&h), Some(("abc".into(), Kind::Web)));
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Bearer xyz"));
        assert_eq!(presented_token(&h), Some(("xyz".into(), Kind::App)));
        h.insert(header::AUTHORIZATION, HeaderValue::from_static("Basic xyz"));
        assert_eq!(presented_token(&h), None, "falsches Schema wird nicht auf das Cookie umgelenkt");
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, HeaderValue::from_static("stechuhr_session=abc"));
        assert_eq!(presented_token(&h), None);
    }

    #[test]
    fn lockout() {
        assert_eq!(lockout_secs(4, 5, 15), None);
        assert_eq!(lockout_secs(5, 5, 15), Some(900));
        assert_eq!(lockout_secs(6, 5, 15), Some(1800));
        assert_eq!(lockout_secs(40, 5, 15), Some(86_400));
    }

    #[test]
    fn rate_limiter() {
        let r = RateLimiter::default();
        let ip: IpAddr = "203.0.113.1".parse().unwrap();
        assert!((0..3).all(|_| r.check(ip, 3)));
        assert!(!r.check(ip, 3));
        assert!(r.check("203.0.113.2".parse().unwrap(), 3));
    }

    #[test]
    fn cookie_attributes() {
        let c = set_cookie("abc", 60).unwrap();
        let c = c.to_str().unwrap();
        for attr in ["Secure", "HttpOnly", "SameSite=Strict", "Path=/", "Max-Age=60"] {
            assert!(c.contains(attr), "{c}");
        }
        assert!(!c.contains("Domain"));
    }
}
