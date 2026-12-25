// Copyright 2026 Ing. Wolfgang Preier
// SPDX-License-Identifier: Apache-2.0

//! Client for M-Con (docs/INTEGRATIONS.md, section 3): hands messages over with HMAC v2 and
//! checks the delivery reports (webhook v2).

use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::{HeaderMap, Request, StatusCode, Uri, header};
use http_body_util::{BodyExt, Full, Limited};
use hyper::client::conn::http1;
use hyper_util::rt::TokioIo;
use ring::hmac;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;

use crate::config::{MailConfig, Secrets};
use crate::crypto;
use crate::i18n::op;

const PATH: &str = "/v1/messages";
/// Limit for a whole request including connection and TLS.
const TIMEOUT: Duration = Duration::from_secs(20);
const MAX_RESPONSE: usize = 64 * 1024;
/// Largest accepted age of a webhook (M-Con uses the same window for requests).
const WINDOW_SECS: u64 = 300;

/// Where M-Con is and how to reach it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    tls: bool,
    host: String,
    port: u16,
    /// Value of the `Host` header.
    authority: String,
}

impl Endpoint {
    /// Accepts `https://host[:port]` and, without TLS, only literal loopback addresses.
    #[must_use]
    pub fn parse(url: &str) -> Option<Self> {
        let uri: Uri = url.parse().ok()?;
        let authority = uri.authority()?;
        if !matches!(uri.path(), "" | "/") || uri.query().is_some() || authority.as_str().contains('@') {
            return None;
        }
        let host = authority.host().trim_start_matches('[').trim_end_matches(']').to_owned();
        let tls = match uri.scheme_str()? {
            "https" => true,
            "http" if host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback()) => false,
            _ => return None,
        };
        let port = match authority.port() {
            Some(p) => p.as_str().parse().ok().filter(|p| *p != 0)?,
            None if tls => 443,
            None => 80,
        };
        ServerName::try_from(host.clone()).ok()?;
        Some(Self { tls, host, port, authority: authority.as_str().to_owned() })
    }
}

/// M-Con has taken over the message.
#[derive(Debug, Clone, Deserialize)]
pub struct Accepted {
    pub id: String,
    /// `blocked` if the recipient is on the suppression list.
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// Try again later: M-Con unreachable, overloaded or not set up correctly yet.
    Retry(String),
    /// M-Con refuses this message; another attempt would not change that.
    Refused(String),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Retry(e) | Self::Refused(e)) = self;
        f.write_str(e)
    }
}

/// Everything needed for sending; only exists if address and secret are configured.
pub struct Mailer {
    endpoint: Endpoint,
    tls: Option<TlsConnector>,
    key_id: String,
    secret: String,
    pub from: String,
    /// Address of the web interface without a trailing slash, for links in messages.
    pub public_url: String,
    webhook_url: String,
    webhook_secret: Option<String>,
}

impl fmt::Debug for Mailer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Mailer").field("endpoint", &self.endpoint).field("key_id", &self.key_id).finish_non_exhaustive()
    }
}

fn mac(secret: &str, text: &str) -> hmac::Tag {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), text.as_bytes())
}

fn request_text(key_id: &str, timestamp: &str, nonce: &str, idempotency_key: &str, body: &[u8]) -> String {
    ["mcon-request-v2", key_id, "POST", PATH, timestamp, nonce, idempotency_key, &crypto::sha256_hex(body)].join("\n")
}

fn webhook_text(client: &str, event: &str, event_id: &str, timestamp: &str, endpoint: &str, body: &[u8]) -> String {
    ["mcon-webhook-v2", client, event, event_id, timestamp, endpoint, &crypto::sha256_hex(body)].join("\n")
}

impl Mailer {
    /// `None` as long as `[mail]` or the secret is missing: then nothing is sent.
    pub fn new(cfg: Option<&MailConfig>, secrets: &Secrets) -> Result<Option<Self>, String> {
        let (Some(cfg), Some(secret)) = (cfg, secrets.mcon_secret()) else { return Ok(None) };
        let endpoint = Endpoint::parse(&cfg.base_url).ok_or_else(|| op("cfg.mail_base_url", &[]))?;
        let tls = if endpoint.tls { Some(connector(cfg)?) } else { None };
        let public_url = cfg.public_url.trim_end_matches('/').to_owned();
        Ok(Some(Self {
            endpoint,
            tls,
            key_id: cfg.key_id.clone(),
            secret: secret.to_owned(),
            from: cfg.from.clone(),
            webhook_url: cfg.webhook_url.clone().unwrap_or_else(|| format!("{public_url}/api/v1/hooks/mcon")),
            webhook_secret: secrets.mcon_webhook_secret().map(str::to_owned),
            public_url,
        }))
    }

    /// Hands over a message. The same `idempotency_key` with the same body is only sent once.
    pub async fn send(&self, idempotency_key: &str, body: Bytes) -> Result<Accepted, SendError> {
        let retry = |e: &dyn fmt::Display| SendError::Retry(e.to_string());
        let nonce = crypto::hex_encode(&crypto::random::<16>().map_err(|e| retry(&e))?);
        let timestamp = unix_now().to_string();
        let text = request_text(&self.key_id, &timestamp, &nonce, idempotency_key, &body);
        let request = Request::post(PATH)
            .header(header::HOST, &self.endpoint.authority)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::USER_AGENT, concat!("ppc-time/", env!("CARGO_PKG_VERSION")))
            .header("x-mcon-key", &self.key_id)
            .header("x-mcon-timestamp", timestamp)
            .header("x-mcon-nonce", nonce)
            .header("x-mcon-signature-version", "2")
            .header("x-mcon-signature", crypto::hex_encode(mac(&self.secret, &text).as_ref()))
            .header("idempotency-key", idempotency_key)
            .body(Full::new(body))
            .map_err(|e| retry(&e))?;
        let (status, answer) = tokio::time::timeout(TIMEOUT, self.exchange(request))
            .await
            .map_err(|_| SendError::Retry("timeout".to_owned()))?
            .map_err(|e| retry(&e))?;
        if status.is_success() {
            return serde_json::from_slice::<Accepted>(&answer)
                .ok()
                .filter(|a| (1..=100).contains(&a.id.len()))
                .ok_or_else(|| SendError::Retry("unexpected answer".to_owned()));
        }
        #[derive(Deserialize)]
        struct Refusal {
            error: String,
        }
        let reason = serde_json::from_slice::<Refusal>(&answer).map(|r| r.error).unwrap_or_default();
        let text: String =
            format!("HTTP {} {reason}", status.as_u16()).chars().filter(|c| !c.is_control()).take(200).collect();
        // 401, 403 and 404 mean that one side is not set up correctly: this can be fixed, the message is fine.
        Err(match status {
            StatusCode::BAD_REQUEST | StatusCode::CONFLICT | StatusCode::PAYLOAD_TOO_LARGE => SendError::Refused(text),
            _ => SendError::Retry(text),
        })
    }

    async fn exchange(
        &self,
        request: Request<Full<Bytes>>,
    ) -> Result<(StatusCode, Bytes), Box<dyn std::error::Error + Send + Sync>> {
        let tcp = TcpStream::connect((self.endpoint.host.as_str(), self.endpoint.port)).await?;
        match &self.tls {
            Some(tls) => {
                let name = ServerName::try_from(self.endpoint.host.clone())?;
                round_trip(tls.connect(name, tcp).await?, request).await
            }
            None => round_trip(tcp, request).await,
        }
    }

    /// True if delivery reports can be checked at all.
    #[must_use]
    pub fn accepts_webhooks(&self) -> bool {
        self.webhook_secret.is_some()
    }

    /// Checks signature, client and age of a webhook.
    #[must_use]
    pub fn verify_webhook(&self, headers: &HeaderMap, body: &[u8], now: u64) -> bool {
        // A header given twice is ambiguous and therefore invalid.
        let get = |name: &str| {
            let mut all = headers.get_all(name).iter();
            all.next().filter(|_| all.next().is_none()).and_then(|v| v.to_str().ok())
        };
        let check = || {
            let secret = self.webhook_secret.as_deref()?;
            let timestamp = get("x-mcon-timestamp")?;
            let signature = crypto::hex_decode(get("x-mcon-signature")?.strip_prefix("sha256=")?).ok()?;
            let text = webhook_text(
                get("x-mcon-client")?,
                get("x-mcon-event")?,
                get("x-mcon-event-id")?,
                timestamp,
                &self.webhook_url,
                body,
            );
            hmac::verify(&hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes()), text.as_bytes(), &signature).ok()?;
            Some(
                get("x-mcon-signature-version")? == "2"
                    && get("x-mcon-client")? == self.key_id
                    && timestamp.parse::<u64>().ok()?.abs_diff(now) <= WINDOW_SECS,
            )
        };
        check().unwrap_or(false)
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `rustls` marks its `ring` provider as deprecated because it lacks post-quantum key exchange.
/// `ring` is our decided provider (docs/DEPENDENCIES.md), and nothing sent here stays secret for long:
/// the tokens in the messages expire within days.
#[allow(deprecated)]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// TLS 1.3 with the certificate authorities from `ca_file`; there is no way to switch the check off.
fn connector(cfg: &MailConfig) -> Result<TlsConnector, String> {
    let failed = |e: &dyn fmt::Display| op("cfg.mail_ca_file", &[("path", &cfg.ca_file.display()), ("error", &e)]);
    let mut roots = RootCertStore::empty();
    for cert in CertificateDer::pem_file_iter(&cfg.ca_file).map_err(|e| failed(&e))? {
        // System bundles may contain certificates that rustls does not support; the others count.
        let _ = roots.add(cert.map_err(|e| failed(&e))?);
    }
    if roots.is_empty() {
        return Err(failed(&"-"));
    }
    let config = ClientConfig::builder_with_provider(Arc::new(provider()))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| failed(&e))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

async fn round_trip<S: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    stream: S,
    request: Request<Full<Bytes>>,
) -> Result<(StatusCode, Bytes), Box<dyn std::error::Error + Send + Sync>> {
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream)).await?;
    let exchange = async {
        let response = sender.send_request(request).await?;
        let status = response.status();
        let body = Limited::new(response.into_body(), MAX_RESPONSE).collect().await?.to_bytes();
        Ok((status, body))
    };
    // The connection only makes progress while it is polled; it is dropped with the answer.
    tokio::pin!(exchange, connection);
    tokio::select! {
        r = &mut exchange => r,
        r = &mut connection => { r?; exchange.await }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "test-only-hmac-secret-value-32-bytes";

    fn mailer() -> Mailer {
        Mailer {
            endpoint: Endpoint::parse("http://127.0.0.1:1").unwrap(),
            tls: None,
            key_id: "ppc-time".into(),
            secret: SECRET.into(),
            from: "time@ppc.at".into(),
            public_url: "https://time.ppc.at".into(),
            webhook_url: "https://time.ppc.at/api/v1/hooks/mcon".into(),
            webhook_secret: Some(SECRET.into()),
        }
    }

    /// Computed with `auth.CanonicalV2`/`auth.Sign` and `webhook.SignV2` of M-Con 0.2.9.
    #[test]
    fn signatures_match_mcon() {
        let text = request_text("ppc-time", "1766685600", "0123456789abcdef", "ppc-time:invitation:1", b"{\"a\":1}");
        assert_eq!(
            crypto::hex_encode(mac(SECRET, &text).as_ref()),
            "88a8070f4c0b824aae75bf5f61e5a90a95ad012589d6bdb0469ac4c759df3da3"
        );
        let mut h = HeaderMap::new();
        for (k, v) in [
            ("x-mcon-client", "ppc-time"),
            ("x-mcon-event", "sent"),
            ("x-mcon-event-id", "42"),
            ("x-mcon-timestamp", "1766685600"),
            ("x-mcon-signature-version", "2"),
            ("x-mcon-signature", "sha256=8a964d3436dccf5f2a7f217c2b5d3c1919bd786f5dda9b8a6ca080d80b7d1ab0"),
        ] {
            h.insert(k, v.parse().unwrap());
        }
        let m = mailer();
        let body = b"{\"id\":\"01H\",\"event\":\"sent\"}";
        assert!(m.verify_webhook(&h, body, 1_766_685_600 + WINDOW_SECS));
        assert!(m.verify_webhook(&h, body, 1_766_685_600 - WINDOW_SECS));
        assert!(!m.verify_webhook(&h, body, 1_766_685_601 + WINDOW_SECS), "too old");
        assert!(!m.verify_webhook(&h, b"{}", 1_766_685_600), "different body");
        assert!(!Mailer { key_id: "other".into(), ..mailer() }.verify_webhook(&h, body, 1_766_685_600));
        assert!(!Mailer { webhook_url: "https://x/".into(), ..mailer() }.verify_webhook(&h, body, 1_766_685_600));
        assert!(!Mailer { webhook_secret: None, ..mailer() }.verify_webhook(&h, body, 1_766_685_600));
        h.append("x-mcon-event", "dead".parse().unwrap());
        assert!(!m.verify_webhook(&h, body, 1_766_685_600), "header given twice");
    }

    #[test]
    fn endpoints() {
        let e = Endpoint::parse("https://mcon.ppc.at:8687/").unwrap();
        assert_eq!(
            (e.tls, e.host.as_str(), e.port, e.authority.as_str()),
            (true, "mcon.ppc.at", 8687, "mcon.ppc.at:8687")
        );
        assert_eq!(Endpoint::parse("https://mcon.ppc.at").unwrap().port, 443);
        assert_eq!(Endpoint::parse("http://[::1]:8687").unwrap().host, "::1");
        assert!(!Endpoint::parse("http://127.0.0.1:8687").unwrap().tls);
        for bad in [
            "http://mcon.ppc.at:8687",
            "http://localhost:8687",
            "http://192.168.36.55:8687",
            "https://u:p@mcon.ppc.at",
            "https://mcon.ppc.at/v1",
            "https://mcon.ppc.at?x=1",
            "https://mcon.ppc.at:0",
            "ftp://mcon.ppc.at",
            "mcon.ppc.at",
            "",
        ] {
            assert!(Endpoint::parse(bad).is_none(), "{bad}");
        }
    }
}
