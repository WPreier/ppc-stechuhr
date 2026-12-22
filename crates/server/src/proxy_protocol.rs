// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! PROXY-Protokoll v1 und v2 (HAProxy-Spezifikation), wie es SeDat sendet.
//!
//! Der Parser ist rein (kein I/O) und arbeitet auf einem Puffer, damit er
//! einfach getestet und gefuzzt werden kann.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use crate::i18n::op;

/// Signatur des v2-Headers.
pub const V2_SIGNATURE: [u8; 12] = [0x0D, 0x0A, 0x0D, 0x0A, 0x00, 0x0D, 0x0A, 0x51, 0x55, 0x49, 0x54, 0x0A];
const V1_PREFIX: &[u8] = b"PROXY ";
/// Längster erlaubter v1-Header inklusive CRLF (Spezifikation: 107 Bytes).
pub const V1_MAX_LEN: usize = 107;
/// Obergrenze für den v2-Adressblock inklusive TLVs (SeDat sendet deutlich weniger).
pub const V2_MAX_ADDR_LEN: usize = 1024;
/// Größter Puffer, der für eine Entscheidung nötig sein kann.
pub const MAX_HEADER_LEN: usize = 16 + V2_MAX_ADDR_LEN;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Mehr Daten nötig.
    Incomplete,
    /// Kein PROXY-Header: Die Verbindung beginnt direkt mit HTTP.
    NotProxy,
    /// Gültiger Header der Länge `len`. `source` ist `None` bei LOCAL/UNKNOWN.
    Header { len: usize, source: Option<SocketAddr> },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProxyError {
    #[error("{}", op("err.proxy_v1", &[]))]
    InvalidV1,
    #[error("{}", op("err.proxy_v2", &[]))]
    InvalidV2,
    #[error("{}", op("err.proxy_v2_large", &[]))]
    TooLarge,
}

/// Untersucht den Anfang einer Verbindung.
pub fn parse(buf: &[u8]) -> Result<Outcome, ProxyError> {
    if buf.is_empty() {
        return Ok(Outcome::Incomplete);
    }
    if is_prefix_of(buf, &V2_SIGNATURE) {
        return if buf.len() < V2_SIGNATURE.len() { Ok(Outcome::Incomplete) } else { parse_v2(buf) };
    }
    if is_prefix_of(buf, V1_PREFIX) {
        return if buf.len() < V1_PREFIX.len() { Ok(Outcome::Incomplete) } else { parse_v1(buf) };
    }
    Ok(Outcome::NotProxy)
}

/// `true`, wenn `buf` und `sig` auf der gemeinsamen Länge übereinstimmen.
fn is_prefix_of(buf: &[u8], sig: &[u8]) -> bool {
    let n = buf.len().min(sig.len());
    buf[..n] == sig[..n]
}

fn parse_v2(buf: &[u8]) -> Result<Outcome, ProxyError> {
    if buf.len() < 16 {
        return Ok(Outcome::Incomplete);
    }
    let ver_cmd = buf[12];
    if ver_cmd >> 4 != 2 {
        return Err(ProxyError::InvalidV2);
    }
    let command = ver_cmd & 0x0F;
    let fam = buf[13];
    let addr_len = usize::from(u16::from_be_bytes([buf[14], buf[15]]));
    if addr_len > V2_MAX_ADDR_LEN {
        return Err(ProxyError::TooLarge);
    }
    let total = 16 + addr_len;
    if buf.len() < total {
        return Ok(Outcome::Incomplete);
    }
    let body = &buf[16..total];
    let source = match command {
        0x0 => None, // LOCAL: Health-Check des Proxys, keine Client-Adresse.
        0x1 => match fam {
            0x11 | 0x12 => {
                // TCP/UDP über IPv4: src(4) dst(4) sport(2) dport(2)
                if body.len() < 12 {
                    return Err(ProxyError::InvalidV2);
                }
                let ip = Ipv4Addr::new(body[0], body[1], body[2], body[3]);
                let port = u16::from_be_bytes([body[8], body[9]]);
                Some(SocketAddr::new(IpAddr::V4(ip), port))
            }
            0x21 | 0x22 => {
                if body.len() < 36 {
                    return Err(ProxyError::InvalidV2);
                }
                let mut a = [0u8; 16];
                a.copy_from_slice(&body[0..16]);
                let port = u16::from_be_bytes([body[32], body[33]]);
                Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::from(a)), port))
            }
            0x00 | 0x31 | 0x32 => None, // UNSPEC / UNIX
            _ => return Err(ProxyError::InvalidV2),
        },
        _ => return Err(ProxyError::InvalidV2),
    };
    Ok(Outcome::Header { len: total, source })
}

fn parse_v1(buf: &[u8]) -> Result<Outcome, ProxyError> {
    let window = &buf[..buf.len().min(V1_MAX_LEN)];
    let Some(cr) = window.windows(2).position(|w| w == b"\r\n") else {
        return if buf.len() >= V1_MAX_LEN { Err(ProxyError::InvalidV1) } else { Ok(Outcome::Incomplete) };
    };
    let line = std::str::from_utf8(&window[..cr]).map_err(|_| ProxyError::InvalidV1)?;
    let len = cr + 2;
    let mut parts = line.split(' ');
    if parts.next() != Some("PROXY") {
        return Err(ProxyError::InvalidV1);
    }
    let proto = parts.next().ok_or(ProxyError::InvalidV1)?;
    if proto == "UNKNOWN" {
        return Ok(Outcome::Header { len, source: None });
    }
    let fields: Vec<&str> = parts.collect();
    let [src, dst, sport, dport] = fields.as_slice() else {
        return Err(ProxyError::InvalidV1);
    };
    let (src, dst): (IpAddr, IpAddr) = match proto {
        "TCP4" => (
            IpAddr::V4(src.parse().map_err(|_| ProxyError::InvalidV1)?),
            IpAddr::V4(dst.parse().map_err(|_| ProxyError::InvalidV1)?),
        ),
        "TCP6" => (
            IpAddr::V6(src.parse().map_err(|_| ProxyError::InvalidV1)?),
            IpAddr::V6(dst.parse().map_err(|_| ProxyError::InvalidV1)?),
        ),
        _ => return Err(ProxyError::InvalidV1),
    };
    let _ = dst;
    let sport = parse_port(sport)?;
    parse_port(dport)?;
    Ok(Outcome::Header { len, source: Some(SocketAddr::new(src, sport)) })
}

fn parse_port(s: &str) -> Result<u16, ProxyError> {
    // Spezifikation: dezimal, ohne führende Nullen.
    if s.is_empty() || s.len() > 5 || !s.bytes().all(|b| b.is_ascii_digit()) || (s.len() > 1 && s.starts_with('0')) {
        return Err(ProxyError::InvalidV1);
    }
    s.parse().map_err(|_| ProxyError::InvalidV1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v2(cmd: u8, fam: u8, body: &[u8]) -> Vec<u8> {
        let mut v = V2_SIGNATURE.to_vec();
        v.push(0x20 | cmd);
        v.push(fam);
        v.extend_from_slice(&u16::try_from(body.len()).unwrap().to_be_bytes());
        v.extend_from_slice(body);
        v
    }

    #[test]
    fn plain_http_is_not_proxy() {
        assert_eq!(parse(b"GET / HTTP/1.1\r\n").unwrap(), Outcome::NotProxy);
        assert_eq!(parse(b"P").unwrap(), Outcome::Incomplete);
        assert_eq!(parse(b"POST /x").unwrap(), Outcome::NotProxy);
    }

    #[test]
    fn v1_tcp4_and_tcp6() {
        let h = b"PROXY TCP4 203.0.113.7 10.0.0.1 51234 8720\r\nGET / HTTP/1.1\r\n";
        let Outcome::Header { len, source } = parse(h).unwrap() else { panic!() };
        assert_eq!(&h[len..len + 3], b"GET");
        assert_eq!(source, Some("203.0.113.7:51234".parse().unwrap()));
        let h = b"PROXY TCP6 2001:db8::1 ::1 443 8720\r\n";
        let Outcome::Header { source, .. } = parse(h).unwrap() else { panic!() };
        assert_eq!(source, Some("[2001:db8::1]:443".parse().unwrap()));
        assert_eq!(parse(b"PROXY UNKNOWN\r\n").unwrap(), Outcome::Header { len: 15, source: None });
    }

    #[test]
    fn v1_rejects_garbage() {
        for bad in [
            &b"PROXY TCP4 1.2.3.4 5.6.7.8 0123 80\r\n"[..],
            b"PROXY TCP4 1.2.3.4 5.6.7.8 70000 80\r\n",
            b"PROXY TCP4 ::1 ::1 1 2\r\n",
            b"PROXY TCP5 1.2.3.4 5.6.7.8 1 2\r\n",
            b"PROXY TCP4 1.2.3.4 5.6.7.8 1\r\n",
            b"PROXY TCP4 1.2.3.4  5.6.7.8 1 2\r\n",
        ] {
            assert_eq!(parse(bad), Err(ProxyError::InvalidV1), "{}", String::from_utf8_lossy(bad));
        }
        let long = [b"PROXY ".as_slice(), &[b'A'; 200]].concat();
        assert_eq!(parse(&long), Err(ProxyError::InvalidV1));
        assert_eq!(parse(b"PROXY TCP4 1.2.3.4").unwrap(), Outcome::Incomplete);
    }

    #[test]
    fn v2_ipv4_ipv6_local() {
        let body = [203, 0, 113, 7, 10, 0, 0, 1, 0xC8, 0x22, 0x22, 0x10];
        let h = v2(1, 0x11, &body);
        assert_eq!(parse(&h).unwrap(), Outcome::Header { len: 28, source: Some("203.0.113.7:51234".parse().unwrap()) });
        assert_eq!(parse(&h[..20]).unwrap(), Outcome::Incomplete);

        let mut body6 = [0u8; 36];
        body6[0] = 0x20;
        body6[1] = 0x01;
        body6[15] = 1;
        body6[32] = 0x01;
        body6[33] = 0xBB;
        let h = v2(1, 0x21, &body6);
        let Outcome::Header { source, .. } = parse(&h).unwrap() else { panic!() };
        assert_eq!(source, Some("[2001::1]:443".parse().unwrap()));

        assert_eq!(parse(&v2(0, 0x00, &[])).unwrap(), Outcome::Header { len: 16, source: None });
    }

    #[test]
    fn v2_with_tlv_and_errors() {
        let mut body = vec![1, 2, 3, 4, 5, 6, 7, 8, 0, 80, 0, 81];
        body.extend_from_slice(&[0x04, 0x00, 0x02, b'o', b'k']); // TLV wird übersprungen
        let Outcome::Header { len, .. } = parse(&v2(1, 0x11, &body)).unwrap() else { panic!() };
        assert_eq!(len, 16 + body.len());

        assert_eq!(parse(&v2(1, 0x11, &[1, 2, 3])), Err(ProxyError::InvalidV2));
        assert_eq!(parse(&v2(7, 0x11, &[0; 12])), Err(ProxyError::InvalidV2));
        let mut bad_ver = v2(1, 0x11, &[0; 12]);
        bad_ver[12] = 0x11;
        assert_eq!(parse(&bad_ver), Err(ProxyError::InvalidV2));
        let mut huge = V2_SIGNATURE.to_vec();
        huge.extend_from_slice(&[0x21, 0x11, 0xFF, 0xFF]);
        assert_eq!(parse(&huge), Err(ProxyError::TooLarge));
    }

    #[test]
    fn never_panics_on_prefixes_of_valid_headers() {
        let headers = [
            b"PROXY TCP4 203.0.113.7 10.0.0.1 51234 8720\r\n".to_vec(),
            v2(1, 0x11, &[203, 0, 113, 7, 10, 0, 0, 1, 0xC8, 0x22, 0x22, 0x10]),
        ];
        for h in headers {
            for i in 0..=h.len() {
                let _ = parse(&h[..i]);
            }
        }
        // Pseudozufällige Eingaben (deterministisch), Ergänzung zum cargo-fuzz-Ziel.
        let mut x: u32 = 0x1234_5678;
        for _ in 0..20_000 {
            let mut buf = Vec::new();
            for _ in 0..(x % 64) {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                buf.push(x.to_le_bytes()[0]);
            }
            if x.is_multiple_of(3) {
                buf.splice(0..0, V2_SIGNATURE);
            } else if x % 3 == 1 {
                buf.splice(0..0, V1_PREFIX.iter().copied());
            }
            let _ = parse(&buf);
        }
    }
}
