use std::{
    fs,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

use crate::i18n::LanguagePref;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppearancePref {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostProfile {
    pub id: String,
    pub name: String,
    /// Normalized server origin (e.g. `https://host.tailnet.ts.net:8443` or `http://192.168.1.10:47600`).
    pub url: String,
    /// Paired session credential `<deviceId>.<secret>`.
    pub session: String,
    pub device_name: String,
    #[serde(default)]
    pub manage_host: bool,
    #[serde(default)]
    pub last_connected_at: Option<i64>,
}

impl HostProfile {
    pub fn device_id(&self) -> Option<&str> {
        self.session.split_once('.').map(|(id, _)| id)
    }

    pub fn is_https(&self) -> bool {
        self.url.starts_with("https://")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppConfig {
    pub hosts: Vec<HostProfile>,
    pub active_host_id: Option<String>,
    pub appearance: AppearancePref,
    pub language: LanguagePref,
    pub notifications_enabled: bool,
    pub close_to_tray: bool,
    pub sidebar_width: f32,
    pub drawer_width: f32,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            hosts: Vec::new(),
            active_host_id: None,
            appearance: AppearancePref::System,
            language: LanguagePref::System,
            notifications_enabled: true,
            close_to_tray: false,
            sidebar_width: 272.0,
            drawer_width: 420.0,
        }
    }
}

pub struct ConfigStore {
    path: PathBuf,
    pub config: AppConfig,
}

impl ConfigStore {
    pub fn load_default() -> Self {
        let dir = data_dir();
        Self::load_from(dir.join("config.json"))
    }

    pub fn load_from(path: PathBuf) -> Self {
        let config = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<AppConfig>(&bytes).ok())
            .unwrap_or_default();
        Self { path, config }
    }

    pub fn save(&self) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create config dir: {e}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
            }
        }
        let bytes =
            serde_json::to_vec_pretty(&self.config).map_err(|e| format!("encode config: {e}"))?;
        let tmp = self.path.with_extension("json.tmp");
        fs::write(&tmp, &bytes).map_err(|e| format!("write config: {e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600));
        }
        fs::rename(&tmp, &self.path).map_err(|e| format!("replace config: {e}"))?;
        Ok(())
    }

    pub fn active_host(&self) -> Option<&HostProfile> {
        let id = self.config.active_host_id.as_deref()?;
        self.config.hosts.iter().find(|h| h.id == id)
    }

    pub fn upsert_host(&mut self, profile: HostProfile) -> HostProfile {
        if let Some(existing) = self
            .config
            .hosts
            .iter_mut()
            .find(|h| h.id == profile.id || h.url.eq_ignore_ascii_case(&profile.url))
        {
            *existing = profile.clone();
        } else {
            self.config.hosts.push(profile.clone());
        }
        self.config.active_host_id = Some(profile.id.clone());
        let _ = self.save();
        profile
    }

    pub fn remove_host(&mut self, id: &str) {
        self.config.hosts.retain(|h| h.id != id);
        if self.config.active_host_id.as_deref() == Some(id) {
            self.config.active_host_id = self.config.hosts.first().map(|h| h.id.clone());
        }
        let _ = self.save();
    }

    pub fn mark_connected(&mut self, id: &str, hostname: Option<&str>, manage_host: bool) {
        if let Some(host) = self.config.hosts.iter_mut().find(|h| h.id == id) {
            host.last_connected_at = Some(now_ms());
            host.manage_host = manage_host;
            if let Some(hn) = hostname.filter(|s| !s.trim().is_empty()) {
                if host.name.is_empty() || host.name == host.url {
                    host.name = hn.to_owned();
                }
            }
            let _ = self.save();
        }
    }
}

pub fn data_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("VERRE_REMOTE_HOME") {
        let trimmed = custom.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    dirs::config_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."))
        .join("verre-remote")
}

pub fn default_device_name() -> String {
    let os = match std::env::consts::OS {
        "macos" => "macOS",
        "windows" => "Windows",
        "linux" => "Linux",
        other => other,
    };
    let host = std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .filter(|s| !s.trim().is_empty());
    match host {
        Some(h) => format!("Verre Remote ({h} · {os})"),
        None => format!("Verre Remote ({os})"),
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
