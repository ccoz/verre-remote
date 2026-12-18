use std::net::IpAddr;

use url::Url;

use crate::error::{ClientError, Result};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerUrl {
    origin: String,
    scheme: String,
    authority: String,
    is_https: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedPairingInput {
    pub server: ServerUrl,
    pub code: Option<String>,
}

impl ServerUrl {
    pub fn parse(raw: &str) -> Result<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ClientError::InvalidUrl("empty server address".into()));
        }

        let with_scheme = if trimmed.contains("://") {
            trimmed.to_owned()
        } else {
            let host_part = trimmed.split(['/', '?', '#']).next().unwrap_or(trimmed);
            let host_only = strip_port(host_part);
            if is_plain_ip_or_local(host_only) {
                format!("http://{trimmed}")
            } else {
                format!("https://{trimmed}")
            }
        };

        let parsed =
            Url::parse(&with_scheme).map_err(|err| ClientError::InvalidUrl(err.to_string()))?;

        let scheme = parsed.scheme().to_ascii_lowercase();
        let is_https = match scheme.as_str() {
            "https" => true,
            "http" => false,
            other => {
                return Err(ClientError::InvalidUrl(format!(
                    "unsupported scheme '{other}'; use http or https"
                )));
            }
        };

        if !parsed.username().is_empty() || parsed.password().is_some() {
            return Err(ClientError::InvalidUrl(
                "credentials in server URL are not allowed".into(),
            ));
        }

        let host = parsed
            .host_str()
            .ok_or_else(|| ClientError::InvalidUrl("missing host".into()))?;
        let authority = match parsed.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        };
        let origin = format!("{scheme}://{authority}");

        Ok(Self {
            origin,
            scheme,
            authority,
            is_https,
        })
    }

    pub fn origin(&self) -> &str {
        &self.origin
    }

    pub fn authority(&self) -> &str {
        &self.authority
    }

    pub fn is_https(&self) -> bool {
        self.is_https
    }

    pub fn http_url(&self, path: &str) -> String {
        if path.starts_with('/') {
            format!("{}{}", self.origin, path)
        } else {
            format!("{}/{}", self.origin, path)
        }
    }

    pub fn ws_url(&self) -> String {
        let ws_scheme = if self.scheme == "https" { "wss" } else { "ws" };
        format!("{ws_scheme}://{}/api/ws", self.authority)
    }

    pub fn workspace_pdf_url(&self, cwd: &str, path: &str) -> Result<Url> {
        let mut url = Url::parse(&self.http_url("/api/workspace/file"))
            .map_err(|err| ClientError::InvalidUrl(err.to_string()))?;
        url.query_pairs_mut()
            .append_pair("cwd", cwd)
            .append_pair("path", path);
        Ok(url)
    }
}

/// Parses either a bare host/URL or a Verre QR pairing link (`https://host:8443/#pair=CODE`).
pub fn parse_pairing_input(raw: &str) -> Result<ParsedPairingInput> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ClientError::InvalidUrl("empty pairing input".into()));
    }
    let candidate = if trimmed.contains("://") {
        trimmed.to_owned()
    } else {
        let host_part = trimmed.split(['/', '?', '#']).next().unwrap_or(trimmed);
        if is_plain_ip_or_local(strip_port(host_part)) {
            format!("http://{trimmed}")
        } else {
            format!("https://{trimmed}")
        }
    };
    let parsed = Url::parse(&candidate).map_err(|err| ClientError::InvalidUrl(err.to_string()))?;
    let code = extract_pair_code(&parsed);
    let server = ServerUrl::parse(&candidate)?;
    Ok(ParsedPairingInput { server, code })
}

fn extract_pair_code(url: &Url) -> Option<String> {
    if let Some(fragment) = url.fragment() {
        for part in fragment.split('&') {
            if let Some(value) = part.strip_prefix("pair=") {
                let code = value.trim();
                if !code.is_empty() {
                    return Some(code.to_owned());
                }
            }
        }
    }
    for (k, v) in url.query_pairs() {
        if k == "pair" {
            let code = v.trim();
            if !code.is_empty() {
                return Some(code.to_owned());
            }
        }
    }
    None
}

fn strip_port(host_port: &str) -> &str {
    if host_port.starts_with('[') {
        host_port
            .find(']')
            .map(|end| &host_port[1..end])
            .unwrap_or(host_port)
    } else {
        host_port.split(':').next().unwrap_or(host_port)
    }
}

fn is_plain_ip_or_local(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost") || host.parse::<IpAddr>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pairing_links_and_defaults() {
        let https = parse_pairing_input("https://box.tail.ts.net:8443/#pair=1a2b3c4d").unwrap();
        assert_eq!(https.server.origin(), "https://box.tail.ts.net:8443");
        assert_eq!(https.server.ws_url(), "wss://box.tail.ts.net:8443/api/ws");
        assert!(https.server.is_https());
        assert_eq!(https.code.as_deref(), Some("1a2b3c4d"));

        let lan = parse_pairing_input("192.168.1.25:47600/#pair=deadbeef").unwrap();
        assert_eq!(lan.server.origin(), "http://192.168.1.25:47600");
        assert_eq!(lan.server.ws_url(), "ws://192.168.1.25:47600/api/ws");
        assert!(!lan.server.is_https());
        assert_eq!(lan.code.as_deref(), Some("deadbeef"));

        let bare_domain = ServerUrl::parse("verre.example.net/").unwrap();
        assert_eq!(bare_domain.origin(), "https://verre.example.net");
        assert!(bare_domain.is_https());
    }

    #[test]
    fn rejects_embedded_credentials() {
        assert!(ServerUrl::parse("https://user:pass@verre.example.net").is_err());
    }
}
