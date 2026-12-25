// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Password hashing with Argon2id (RFC 9106, OWASP recommendation).
//!
//! Stored as a PHC string `$argon2id$v=19$m=…,t=…,p=…$<salt>$<hash>`.
//! The parser accepts exactly this format only (fail-closed).

use argon2::{Algorithm, Argon2, Params, Version};

use crate::crypto::{self, CryptoError};
use crate::i18n::op;

/// Parameters from RFC 9106, section 4, second recommendation: 64 MiB, 3 passes, 1 lane
/// (stronger than the OWASP minimum of 19 MiB/2). A change leads to a rehash at the next sign-in.
pub const M_COST_KIB: u32 = 65_536;
pub const T_COST: u32 = 3;
pub const P_COST: u32 = 1;
const SALT_LEN: usize = 16;
const HASH_LEN: usize = 32;

/// Limits for new passwords (characters and bytes respectively).
pub const MIN_LEN: usize = 12;
pub const MAX_BYTES: usize = 1024;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum PasswordError {
    #[error("{}", op("err.password_too_short", &[("min", &MIN_LEN)]))]
    TooShort,
    #[error("{}", op("err.password_too_long", &[("max", &MAX_BYTES)]))]
    TooLong,
    #[error("{}", op("err.password_contains_email", &[]))]
    ContainsEmail,
    #[error("{}", op("err.password_format", &[]))]
    Format,
    #[error("Argon2: {0}")]
    Argon2(String),
    #[error(transparent)]
    Crypto(#[from] CryptoError),
}

fn hasher(m: u32, t: u32, p: u32) -> Result<Argon2<'static>, PasswordError> {
    let params = Params::new(m, t, p, Some(HASH_LEN)).map_err(|e| PasswordError::Argon2(e.to_string()))?;
    Ok(Argon2::new(Algorithm::Argon2id, Version::V0x13, params))
}

/// Checks a new password against the policy.
pub fn check_policy(password: &str, email: &str) -> Result<(), PasswordError> {
    if password.len() > MAX_BYTES {
        return Err(PasswordError::TooLong);
    }
    if password.chars().count() < MIN_LEN {
        return Err(PasswordError::TooShort);
    }
    let local = email.split('@').next().unwrap_or_default().to_lowercase();
    let lower = password.to_lowercase();
    if lower.contains(&email.to_lowercase()) || (local.len() >= 4 && lower.contains(&local)) {
        return Err(PasswordError::ContainsEmail);
    }
    Ok(())
}

/// Creates a PHC string with a fresh salt. CPU- and memory-intensive:
/// in the service call it only through `spawn_blocking`.
pub fn hash(password: &str) -> Result<String, PasswordError> {
    if password.len() > MAX_BYTES {
        return Err(PasswordError::TooLong);
    }
    let salt = crypto::random::<SALT_LEN>()?;
    let mut out = [0u8; HASH_LEN];
    hasher(M_COST_KIB, T_COST, P_COST)?
        .hash_password_into(password.as_bytes(), &salt, &mut out)
        .map_err(|e| PasswordError::Argon2(e.to_string()))?;
    Ok(format!(
        "$argon2id$v=19$m={M_COST_KIB},t={T_COST},p={P_COST}${}${}",
        crypto::b64_encode(&salt),
        crypto::b64_encode(&out)
    ))
}

struct Parsed {
    m: u32,
    t: u32,
    p: u32,
    salt: Vec<u8>,
    hash: Vec<u8>,
}

fn parse(phc: &str) -> Result<Parsed, PasswordError> {
    let parts: Vec<&str> = phc.split('$').collect();
    let ["", "argon2id", "v=19", params, salt, hash] = parts.as_slice() else {
        return Err(PasswordError::Format);
    };
    let mut it = params.split(',');
    let mut num = |prefix: &str| -> Result<u32, PasswordError> {
        it.next().and_then(|kv| kv.strip_prefix(prefix)).and_then(|v| v.parse().ok()).ok_or(PasswordError::Format)
    };
    let (m, t, p) = (num("m=")?, num("t=")?, num("p=")?);
    if it.next().is_some() || !(8..=4_194_304).contains(&m) || !(1..=16).contains(&t) || !(1..=16).contains(&p) {
        return Err(PasswordError::Format);
    }
    let salt = crypto::b64_decode(salt).map_err(|_| PasswordError::Format)?;
    let hash = crypto::b64_decode(hash).map_err(|_| PasswordError::Format)?;
    if salt.len() < 8 || hash.len() != HASH_LEN {
        return Err(PasswordError::Format);
    }
    Ok(Parsed { m, t, p, salt, hash })
}

/// Checks a password against a stored PHC string (constant-time comparison).
pub fn verify(password: &str, phc: &str) -> Result<bool, PasswordError> {
    if password.len() > MAX_BYTES {
        return Ok(false);
    }
    let p = parse(phc)?;
    let mut out = [0u8; HASH_LEN];
    hasher(p.m, p.t, p.p)?
        .hash_password_into(password.as_bytes(), &p.salt, &mut out)
        .map_err(|e| PasswordError::Argon2(e.to_string()))?;
    Ok(crypto::constant_time_eq(&out, &p.hash))
}

/// `true` if the hash was created with older parameters and should be computed again.
#[must_use]
pub fn needs_rehash(phc: &str) -> bool {
    parse(phc).map_or(true, |p| (p.m, p.t, p.p) != (M_COST_KIB, T_COST, P_COST) || p.salt.len() != SALT_LEN)
}

/// Fixed hash for unknown accounts: the check takes equally long, so the
/// response time does not reveal whether an email address exists.
/// Created from a discarded random password; current parameters, hence no rehash.
pub const DUMMY_HASH: &str =
    "$argon2id$v=19$m=65536,t=3,p=1$qLUQqW0DMS9NiywBHN44bQ$0G5GrW4cgGYjlKz9jSF6q1hkQq6vWD7lxXn0awXA00Q";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let h = hash("properly-long-password").unwrap();
        assert!(h.starts_with("$argon2id$v=19$m=65536,t=3,p=1$"));
        assert!(verify("properly-long-password", &h).unwrap());
        assert!(!verify("falsches-langes-passwort", &h).unwrap());
        assert!(!needs_rehash(&h));
        assert_ne!(h, hash("properly-long-password").unwrap(), "fresh salt");
    }

    #[test]
    fn dummy_hash_is_valid() {
        assert!(parse(DUMMY_HASH).is_ok());
        assert!(!needs_rehash(DUMMY_HASH));
        assert!(!verify("", DUMMY_HASH).unwrap());
    }

    #[test]
    fn parser_is_strict() {
        for bad in [
            "",
            "$argon2i$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$AAAA",
            "$argon2id$v=16$m=19456,t=2,p=1$c2FsdHNhbHQ$AAAA",
            "$argon2id$v=19$t=2,m=19456,p=1$c2FsdHNhbHQ$AAAA",
            "$argon2id$v=19$m=19456,t=2,p=1,x=1$c2FsdHNhbHQ$AAAA",
            "$argon2id$v=19$m=19456,t=2,p=1$c2FsdHNhbHQ$AAAA",
            "$argon2id$v=19$m=1,t=2,p=1$c2FsdHNhbHQ$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ] {
            assert_eq!(verify("x", bad), Err(PasswordError::Format), "{bad}");
            assert!(needs_rehash(bad));
        }
    }

    #[test]
    fn policy() {
        assert_eq!(check_policy("short", "a@b.at"), Err(PasswordError::TooShort));
        assert_eq!(check_policy(&"x".repeat(1025), "a@b.at"), Err(PasswordError::TooLong));
        assert_eq!(check_policy("Wolfgang-2026-xyz", "wolfgang@ppc.at"), Err(PasswordError::ContainsEmail));
        assert!(check_policy("long enough and good", "wolfgang@ppc.at").is_ok());
        assert!(check_policy("ääääääääääää", "a@b.at").is_ok(), "characters, not bytes");
    }
}
