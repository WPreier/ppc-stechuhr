// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Network helpers: CIDR allowlist and check of bind addresses.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use crate::i18n::op;

/// An IP prefix such as `127.0.0.1/32` or `fd00::/8`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cidr {
    addr: IpAddr,
    prefix: u8,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("{}", op("err.cidr", &[("value", &.0)]))]
pub struct CidrError(pub String);

impl Cidr {
    /// Checks whether `ip` is in the prefix. IPv4-mapped IPv6 addresses are treated as IPv4.
    #[must_use]
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = canonical(ip);
        match (self.addr, ip) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                let mask = mask_u32(self.prefix);
                u32::from(net) & mask == u32::from(ip) & mask
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                let mask = mask_u128(self.prefix);
                u128::from(net) & mask == u128::from(ip) & mask
            }
            _ => false,
        }
    }
}

fn mask_u32(prefix: u8) -> u32 {
    if prefix == 0 { 0 } else { u32::MAX << (32 - u32::from(prefix)) }
}

fn mask_u128(prefix: u8) -> u128 {
    if prefix == 0 { 0 } else { u128::MAX << (128 - u32::from(prefix)) }
}

/// Converts IPv4-mapped IPv6 addresses (`::ffff:a.b.c.d`) to IPv4.
#[must_use]
pub fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(ip, IpAddr::V4),
        IpAddr::V4(_) => ip,
    }
}

impl FromStr for Cidr {
    type Err = CidrError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let err = || CidrError(s.to_owned());
        let (addr, prefix) = s.split_once('/').ok_or_else(err)?;
        let addr: IpAddr = addr.parse().map_err(|_| err())?;
        if prefix.is_empty() || prefix.len() > 3 || !prefix.bytes().all(|b| b.is_ascii_digit()) {
            return Err(err());
        }
        let prefix: u8 = prefix.parse().map_err(|_| err())?;
        let max = if addr.is_ipv4() { 32 } else { 128 };
        if prefix > max {
            return Err(err());
        }
        Ok(Self { addr, prefix })
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.addr, self.prefix)
    }
}

/// List of allowed peers.
#[derive(Debug, Clone, Default)]
pub struct Allowlist(Vec<Cidr>);

impl Allowlist {
    #[must_use]
    pub fn new(entries: Vec<Cidr>) -> Self {
        Self(entries)
    }

    #[must_use]
    pub fn allows(&self, ip: IpAddr) -> bool {
        self.0.iter().any(|c| c.contains(ip))
    }
}

/// Bind addresses may only be loopback, private (RFC 1918 / ULA) or link-local.
/// Public and wildcard addresses are rejected (as in Seda).
#[must_use]
pub fn is_allowed_bind(ip: IpAddr) -> bool {
    match canonical(ip) {
        IpAddr::V4(v4) => !v4.is_unspecified() && (v4.is_loopback() || v4.is_private() || v4.is_link_local()),
        IpAddr::V6(v6) => !v6.is_unspecified() && (v6.is_loopback() || is_ula(v6) || is_v6_link_local(v6)),
    }
}

fn is_ula(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xfe00) == 0xfc00
}

fn is_v6_link_local(v6: Ipv6Addr) -> bool {
    (v6.segments()[0] & 0xffc0) == 0xfe80
}

/// Default allowlist: loopback only.
#[must_use]
pub fn default_peers() -> Vec<String> {
    vec![format!("{}/32", Ipv4Addr::LOCALHOST), "::1/128".to_owned()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> IpAddr {
        s.parse().unwrap()
    }

    #[test]
    fn cidr_parse_and_match() {
        let c: Cidr = "10.0.0.0/8".parse().unwrap();
        assert!(c.contains(ip("10.1.2.3")));
        assert!(!c.contains(ip("11.0.0.1")));
        assert!(c.contains(ip("::ffff:10.9.9.9")));
        assert!(!c.contains(ip("fd00::1")));
    }

    #[test]
    fn cidr_rejects_garbage() {
        for bad in ["10.0.0.0", "10.0.0.0/33", "::1/129", "x/8", "10.0.0.0/+8", "10.0.0.0/", "/8", "10.0.0.0/0008"] {
            assert!(bad.parse::<Cidr>().is_err(), "{bad}");
        }
        assert!("0.0.0.0/0".parse::<Cidr>().is_ok());
    }

    #[test]
    fn bind_policy() {
        for good in ["127.0.0.1", "10.0.0.5", "192.168.36.55", "::1", "fd12::1", "fe80::1", "169.254.1.1"] {
            assert!(is_allowed_bind(ip(good)), "{good}");
        }
        for bad in ["0.0.0.0", "::", "185.44.54.99", "8.8.8.8", "2001:db8::1"] {
            assert!(!is_allowed_bind(ip(bad)), "{bad}");
        }
    }
}
