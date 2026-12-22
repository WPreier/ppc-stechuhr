// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Kleine Krypto- und Kodierhilfen auf Basis von `ring` (ADR-0004).
//!
//! Hex, Base64 (ohne Padding, für PHC-Strings) und Base32 (RFC 4648, für TOTP)
//! sind bewusst selbst implementiert: wenige Zeilen, vollständig getestet,
//! keine zusätzliche Abhängigkeit.

use std::fmt::Write as _;

use ring::aead::{self, Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};

use crate::i18n::op;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum CryptoError {
    #[error("{}", op("err.random", &[]))]
    Random,
    #[error("{}", op("err.encoding", &[]))]
    Encoding,
    #[error("{}", op("err.decrypt", &[]))]
    Decrypt,
}

/// Füllt `N` Bytes aus der Zufallsquelle des Betriebssystems.
pub fn random<const N: usize>() -> Result<[u8; N], CryptoError> {
    let mut b = [0u8; N];
    SystemRandom::new().fill(&mut b).map_err(|_| CryptoError::Random)?;
    Ok(b)
}

#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
    let d = digest::digest(&digest::SHA256, data);
    let mut out = [0u8; 32];
    out.copy_from_slice(d.as_ref());
    out
}

#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    hex_encode(&sha256(data))
}

/// Konstantzeit-Vergleich über SHA-256-Digests (unabhängig von der Eingabelänge).
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    let (da, db) = (sha256(a), sha256(b));
    da.iter().zip(db.iter()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[must_use]
pub fn hex_encode(data: &[u8]) -> String {
    data.iter().fold(String::with_capacity(data.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

pub fn hex_decode(s: &str) -> Result<Vec<u8>, CryptoError> {
    if !s.len().is_multiple_of(2) {
        return Err(CryptoError::Encoding);
    }
    s.as_bytes()
        .chunks(2)
        .map(|p| {
            let hi = hex_val(p[0])?;
            let lo = hex_val(p[1])?;
            Ok(hi << 4 | lo)
        })
        .collect()
}

fn hex_val(c: u8) -> Result<u8, CryptoError> {
    match c {
        b'0'..=b'9' => Ok(c - b'0'),
        b'a'..=b'f' => Ok(c - b'a' + 10),
        b'A'..=b'F' => Ok(c - b'A' + 10),
        _ => Err(CryptoError::Encoding),
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Base64 (Standardalphabet) ohne Padding, wie in PHC-Strings.
#[must_use]
pub fn b64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |acc, (i, &b)| acc | u32::from(b) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(char::from(B64[(n >> (18 - 6 * i) & 63) as usize]));
        }
    }
    out
}

pub fn b64_decode(s: &str) -> Result<Vec<u8>, CryptoError> {
    if s.len() % 4 == 1 {
        return Err(CryptoError::Encoding);
    }
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    for chunk in s.as_bytes().chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            let v = B64.iter().position(|&x| x == c).ok_or(CryptoError::Encoding)?;
            n |= u32::try_from(v).map_err(|_| CryptoError::Encoding)? << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        let take = chunk.len() - 1;
        // Nicht-kanonische Restbits ablehnen (jede Kodierung hat genau eine Darstellung).
        if bytes[1 + take..].iter().any(|&b| b != 0) {
            return Err(CryptoError::Encoding);
        }
        out.extend_from_slice(&bytes[1..=take]);
    }
    Ok(out)
}

const B32: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

/// Base32 nach RFC 4648 ohne Padding (für TOTP-Secrets).
#[must_use]
pub fn b32_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(5) * 8);
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in data {
        buf = buf << 8 | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(B32[(buf >> bits & 31) as usize]));
        }
        buf &= (1 << bits) - 1;
    }
    if bits > 0 {
        out.push(char::from(B32[(buf << (5 - bits) & 31) as usize]));
    }
    out
}

pub fn b32_decode(s: &str) -> Result<Vec<u8>, CryptoError> {
    let mut out = Vec::with_capacity(s.len() * 5 / 8);
    let (mut buf, mut bits) = (0u32, 0u32);
    for c in s.bytes().filter(|&c| c != b' ' && c != b'=') {
        let c = c.to_ascii_uppercase();
        let v = B32.iter().position(|&x| x == c).ok_or(CryptoError::Encoding)?;
        buf = buf << 5 | u32::try_from(v).map_err(|_| CryptoError::Encoding)?;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from(buf >> bits & 0xff).map_err(|_| CryptoError::Encoding)?);
        }
        buf &= (1 << bits) - 1;
    }
    Ok(out)
}

/// Schlüssel für Daten, die verschlüsselt in der Datenbank liegen (z. B. TOTP-Secrets).
/// ChaCha20-Poly1305; Format: 12 Byte Nonce ‖ Chiffrat ‖ 16 Byte Tag.
pub struct DataKey([u8; 32]);

impl std::fmt::Debug for DataKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("DataKey(<redacted>)")
    }
}

impl Clone for DataKey {
    fn clone(&self) -> Self {
        Self(self.0)
    }
}

impl DataKey {
    #[must_use]
    pub fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    fn key(&self) -> Result<LessSafeKey, CryptoError> {
        UnboundKey::new(&CHACHA20_POLY1305, &self.0).map(LessSafeKey::new).map_err(|_| CryptoError::Decrypt)
    }

    /// Verschlüsselt `plain`; `context` (z. B. die Benutzer-ID) wird authentifiziert,
    /// damit ein Chiffrat nicht in eine andere Zeile kopiert werden kann.
    pub fn seal(&self, plain: &[u8], context: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let nonce = random::<12>()?;
        let mut buf = plain.to_vec();
        self.key()?
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(context), &mut buf)
            .map_err(|_| CryptoError::Decrypt)?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&buf);
        Ok(out)
    }

    pub fn open(&self, sealed: &[u8], context: &[u8]) -> Result<Vec<u8>, CryptoError> {
        if sealed.len() < 12 + aead::MAX_TAG_LEN {
            return Err(CryptoError::Decrypt);
        }
        let (nonce, ct) = sealed.split_at(12);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| CryptoError::Decrypt)?;
        let mut buf = ct.to_vec();
        let plain = self.key()?.open_in_place(nonce, Aad::from(context), &mut buf).map_err(|_| CryptoError::Decrypt)?;
        Ok(plain.to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_roundtrip() {
        assert_eq!(hex_encode(&[0, 0xab, 0xff]), "00abff");
        assert_eq!(hex_decode("00ABff").unwrap(), vec![0, 0xab, 0xff]);
        assert!(hex_decode("0").is_err());
        assert!(hex_decode("zz").is_err());
    }

    #[test]
    fn base64_rfc4648_vectors() {
        for (plain, enc) in
            [("", ""), ("f", "Zg"), ("fo", "Zm8"), ("foo", "Zm9v"), ("foob", "Zm9vYg"), ("fooba", "Zm9vYmE")]
        {
            assert_eq!(b64_encode(plain.as_bytes()), enc);
            assert_eq!(b64_decode(enc).unwrap(), plain.as_bytes());
        }
        assert!(b64_decode("Zh").is_err(), "nicht-kanonische Restbits");
        assert!(b64_decode("Z").is_err());
        assert!(b64_decode("Zm9v!").is_err());
    }

    #[test]
    fn base32_rfc4648_vectors() {
        for (plain, enc) in [("", ""), ("f", "MY"), ("fo", "MZXQ"), ("foo", "MZXW6"), ("foobar", "MZXW6YTBOI")] {
            assert_eq!(b32_encode(plain.as_bytes()), enc);
            assert_eq!(b32_decode(enc).unwrap(), plain.as_bytes());
        }
        assert_eq!(b32_decode("mzxw 6ytb oi==").unwrap(), b"foobar");
        assert!(b32_decode("MZ1").is_err());
    }

    #[test]
    fn data_key_seal_open() {
        let k = DataKey::new([7u8; 32]);
        let s = k.seal(b"geheim", b"user-1").unwrap();
        assert_eq!(k.open(&s, b"user-1").unwrap(), b"geheim");
        assert_eq!(k.open(&s, b"user-2"), Err(CryptoError::Decrypt), "falscher Kontext");
        let mut bad = s.clone();
        bad[13] ^= 1;
        assert_eq!(k.open(&bad, b"user-1"), Err(CryptoError::Decrypt));
        assert_eq!(DataKey::new([8u8; 32]).open(&s, b"user-1"), Err(CryptoError::Decrypt));
        assert!(!format!("{k:?}").contains('7'));
    }

    #[test]
    fn constant_time_eq_works() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
    }
}
