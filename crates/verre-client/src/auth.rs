use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

use reqwest::{header, Client, StatusCode};
use serde::{Deserialize, Serialize};
use verre_proto::rpc::AuthSession;

use crate::{
    error::{ClientError, Result},
    url::ServerUrl,
};

const AUTH_TIMEOUT: Duration = Duration::from_secs(15);
const PDF_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PDF_BYTES: usize = 16 * 1024 * 1024;

static CRYPTO_PROVIDER: OnceLock<()> = OnceLock::new();

#[allow(deprecated)]
pub(crate) fn ensure_rustls_provider() {
    CRYPTO_PROVIDER.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

#[derive(Debug, Clone, Deserialize)]
pub struct HealthInfo {
    pub ok: bool,
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionCheck {
    pub authenticated: bool,
    pub remote_client: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PairRequest<'a> {
    code: &'a str,
    device_name: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    proposed_session: Option<&'a str>,
}

/// Generates a Verre-compliant proposed pairing session (`<32 hex id>.<64 hex secret>`).
/// Reusing the same proposed session across timeouts allows idempotent recovery if the host
/// already consumed the one-time pairing code.
pub fn new_proposed_session() -> Result<String> {
    let mut bytes = [0u8; 48];
    getrandom::fill(&mut bytes)
        .map_err(|err| ClientError::Protocol(format!("OS randomness unavailable: {err}")))?;
    let id = hex_lower(&bytes[..16]);
    let secret = hex_lower(&bytes[16..]);
    Ok(format!("{id}.{secret}"))
}

/// Generates a unique 128-bit lowercase hex ID for `threads.start` / `threads.send` idempotency.
pub fn new_client_message_id() -> Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes)
        .map_err(|err| ClientError::Protocol(format!("OS randomness unavailable: {err}")))?;
    Ok(hex_lower(&bytes))
}

fn hex_lower(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

#[allow(deprecated)]
pub(crate) fn build_rustls_config() -> rustls::ClientConfig {
    ensure_rustls_provider();
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("ring TLS protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth()
}

#[derive(Clone)]
pub struct HttpClient {
    inner: Client,
}

impl HttpClient {
    pub fn new() -> Result<Self> {
        let tls = build_rustls_config();
        let inner = Client::builder()
            .use_preconfigured_tls(tls)
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|err| ClientError::Network(err.to_string()))?;
        Ok(Self { inner })
    }

    pub async fn health(&self, server: &ServerUrl) -> Result<HealthInfo> {
        let resp = self
            .inner
            .get(server.http_url("/api/health"))
            .timeout(AUTH_TIMEOUT)
            .send()
            .await
            .map_err(map_reqwest_err)?;
        let status = resp.status();
        if !status.is_success() {
            return Err(ClientError::Http {
                status: status.as_u16(),
                message: resp.text().await.unwrap_or_default(),
            });
        }
        resp.json::<HealthInfo>()
            .await
            .map_err(|err| ClientError::Protocol(err.to_string()))
    }

    pub async fn pair(
        &self,
        server: &ServerUrl,
        code: &str,
        device_name: &str,
        proposed_session: Option<&str>,
    ) -> Result<AuthSession> {
        let body = PairRequest {
            code: code.trim(),
            device_name: device_name.trim(),
            proposed_session,
        };
        let resp = self
            .inner
            .post(server.http_url("/api/auth/pair"))
            .header(header::ORIGIN, server.origin())
            .json(&body)
            .timeout(AUTH_TIMEOUT)
            .send()
            .await
            .map_err(map_reqwest_err)?;

        let status = resp.status();
        if status.is_success() {
            return resp
                .json::<AuthSession>()
                .await
                .map_err(|err| ClientError::Protocol(err.to_string()));
        }

        let text = resp.text().await.unwrap_or_default();
        let message = extract_error_message(&text).unwrap_or_else(|| status.to_string());
        match status {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => {
                Err(ClientError::Unauthorized(message))
            }
            StatusCode::TOO_MANY_REQUESTS => Err(ClientError::RateLimited(message)),
            _ => Err(ClientError::Http {
                status: status.as_u16(),
                message,
            }),
        }
    }

    pub async fn check_session(&self, server: &ServerUrl, session: &str) -> Result<SessionCheck> {
        let resp = self
            .inner
            .get(server.http_url("/api/auth/session"))
            .header(header::AUTHORIZATION, format!("Bearer {session}"))
            .timeout(AUTH_TIMEOUT)
            .send()
            .await
            .map_err(map_reqwest_err)?;

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(ClientError::Unauthorized(
                "Session expired or revoked".into(),
            ));
        }
        if !status.is_success() {
            return Err(ClientError::Http {
                status: status.as_u16(),
                message: resp.text().await.unwrap_or_default(),
            });
        }
        resp.json::<SessionCheck>()
            .await
            .map_err(|err| ClientError::Protocol(err.to_string()))
    }

    pub async fn fetch_workspace_pdf(
        &self,
        server: &ServerUrl,
        session: &str,
        cwd: &str,
        path: &str,
    ) -> Result<Vec<u8>> {
        let url = server.workspace_pdf_url(cwd, path)?;
        let resp = self
            .inner
            .get(url)
            .header(header::AUTHORIZATION, format!("Bearer {session}"))
            .timeout(PDF_TIMEOUT)
            .send()
            .await
            .map_err(map_reqwest_err)?;

        let status = resp.status();
        if status == StatusCode::UNAUTHORIZED {
            return Err(ClientError::Unauthorized(
                "Session expired or revoked".into(),
            ));
        }
        if !status.is_success() {
            return Err(ClientError::Http {
                status: status.as_u16(),
                message: resp.text().await.unwrap_or_default(),
            });
        }
        let bytes = resp.bytes().await.map_err(map_reqwest_err)?;
        if bytes.len() > MAX_PDF_BYTES {
            return Err(ClientError::Protocol("PDF exceeds 16 MiB limit".into()));
        }
        if !bytes.starts_with(b"%PDF-") {
            return Err(ClientError::Protocol("response is not a valid PDF".into()));
        }
        Ok(bytes.to_vec())
    }
}

fn map_reqwest_err(err: reqwest::Error) -> ClientError {
    if err.is_timeout() {
        ClientError::Timeout
    } else {
        ClientError::Network(err.to_string())
    }
}

fn extract_error_message(body: &str) -> Option<String> {
    let value: serde_json::Value = serde_json::from_str(body).ok()?;
    value
        .get("error")
        .and_then(|err| err.get("message"))
        .and_then(|msg| msg.as_str())
        .or_else(|| value.get("message").and_then(|msg| msg.as_str()))
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proposed_session_matches_server_format() {
        let proposed = new_proposed_session().unwrap();
        let (id, secret) = proposed.split_once('.').unwrap();
        assert_eq!(id.len(), 32);
        assert_eq!(secret.len(), 64);
        assert!(id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        assert!(secret
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
    }
}
