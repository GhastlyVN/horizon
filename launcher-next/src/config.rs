//! Saved launcher settings, signed-in account, server list and profiles.
use crate::core::R;
use serde_json::{Map, Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub fn path() -> PathBuf {
    crate::core::root().join("config.json")
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub refresh_token: String,
    pub expires_at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Server {
    pub name: String,
    pub address: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub minecraft_dir: String,
    pub level: u8,
    pub memory_mb: u32,
    pub account: Option<Account>,
    pub servers: Vec<Server>,
    /// Empty: the Nightly channel; otherwise an installed version folder name.
    pub selected_version: String,
    /// Empty: the main profile; otherwise an installed modpack id.
    pub selected_pack: String,
    /// Path to `horizon-launcher.exe` for local native builds.
    pub launcher_cli: String,
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn num(v: &Value, key: &str) -> u64 {
    v[key].as_u64().unwrap_or(0)
}

impl Account {
    fn from_json(v: &Value) -> Option<Self> {
        let a = Account {
            name: text(v, "name"),
            uuid: text(v, "uuid"),
            access_token: text(v, "access_token"),
            refresh_token: text(v, "refresh_token"),
            expires_at: num(v, "expires_at"),
        };
        (!a.name.is_empty() && !a.uuid.is_empty()).then_some(a)
    }

    fn to_json(&self) -> Value {
        json!({
            "name": self.name, "uuid": self.uuid, "access_token": self.access_token,
            "refresh_token": self.refresh_token, "expires_at": self.expires_at,
        })
    }
}

impl Config {
    pub fn load() -> Self {
        Self::load_from(&path())
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        let Ok(v) = serde_json::from_str::<Value>(&text) else {
            return Self::default();
        };
        Self::from_json(&v)
    }

    pub fn save(&self) -> R<()> {
        self.save_to(&path())
    }

    pub fn save_to(&self, path: &Path) -> R<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(&self.to_json())?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }

    fn from_json(v: &Value) -> Self {
        let mut cfg = Config {
            minecraft_dir: text(v, "minecraft_dir"),
            level: num(v, "level").min(2) as u8,
            memory_mb: num(v, "memory_mb").min(65536) as u32,
            account: v
                .get("account")
                .and_then(|a| (!a.is_null()).then(|| Account::from_json(a)))
                .flatten(),
            servers: Vec::new(),
            selected_version: text(v, "selected_version"),
            selected_pack: text(v, "selected_pack"),
            launcher_cli: text(v, "launcher_cli"),
        };
        if let Some(list) = v["servers"].as_array() {
            for s in list {
                let mut server = Server {
                    name: text(s, "name"),
                    address: text(s, "address"),
                };
                if valid_address(&server.address) {
                    if server.name.trim().is_empty() {
                        server.name = server.address.clone();
                    }
                    cfg.servers.push(server);
                }
            }
        }
        cfg
    }

    fn to_json(&self) -> Value {
        let mut out = Map::new();
        out.insert("minecraft_dir".into(), json!(self.minecraft_dir));
        out.insert("level".into(), json!(self.level));
        out.insert("memory_mb".into(), json!(self.memory_mb));
        out.insert(
            "account".into(),
            self.account.as_ref().map_or(Value::Null, Account::to_json),
        );
        out.insert(
            "servers".into(),
            Value::Array(
                self.servers
                    .iter()
                    .map(|s| json!({"name": s.name, "address": s.address}))
                    .collect(),
            ),
        );
        out.insert("selected_version".into(), json!(self.selected_version));
        out.insert("selected_pack".into(), json!(self.selected_pack));
        out.insert("launcher_cli".into(), json!(self.launcher_cli));
        Value::Object(out)
    }

    pub fn add_server(&mut self, name: &str, address: &str) -> Result<(), String> {
        let address = address.trim();
        if !valid_address(address) {
            return Err("Địa chỉ server không hợp lệ (ví dụ play.example.com hoặc 1.2.3.4:25565)".into());
        }
        let name = name.trim();
        let name = if name.is_empty() { address } else { name };
        if let Some(found) = self
            .servers
            .iter_mut()
            .find(|s| s.address.eq_ignore_ascii_case(address))
        {
            found.name = name.to_owned();
        } else {
            self.servers.push(Server {
                name: name.to_owned(),
                address: address.to_owned(),
            });
        }
        Ok(())
    }
}

pub fn valid_address(address: &str) -> bool {
    let a = address.trim();
    !a.is_empty()
        && a.len() <= 255
        && !a.contains("://")
        && a.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'_' | b':' | b'[' | b']'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_round_trips_and_tolerates_damage() {
        let dir = std::env::temp_dir().join(format!("horizon-next-cfg-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let file = dir.join("config.json");
        let mut cfg = Config {
            minecraft_dir: "D:/mc".into(),
            level: 2,
            memory_mb: 4096,
            account: Some(Account {
                name: "Alex".into(),
                uuid: "0123456789abcdef0123456789abcdef".into(),
                access_token: "a".into(),
                refresh_token: "r".into(),
                expires_at: 123,
            }),
            selected_version: "native-abc".into(),
            selected_pack: "cozy".into(),
            ..Default::default()
        };
        cfg.add_server("Bạn bè", "play.example.com:25565").unwrap();
        cfg.add_server("", "play.example.com:25565").unwrap();
        assert_eq!(cfg.servers.len(), 1);
        assert_eq!(cfg.servers[0].name, "play.example.com:25565");
        assert!(cfg.add_server("x", "http://bad").is_err());
        cfg.save_to(&file).unwrap();
        assert_eq!(Config::load_from(&file), cfg);

        fs::write(&file, "{broken").unwrap();
        assert_eq!(Config::load_from(&file), Config::default());
        fs::write(&file, r#"{"level": 9, "servers": [{"name": "x", "address": "a b"}]}"#).unwrap();
        let loaded = Config::load_from(&file);
        assert_eq!(loaded.level, 2);
        assert!(loaded.servers.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn addresses_are_checked() {
        assert!(valid_address("play.example.com"));
        assert!(valid_address("1.2.3.4:25565"));
        assert!(valid_address("[::1]:25565"));
        assert!(!valid_address(""));
        assert!(!valid_address("has space"));
        assert!(!valid_address("https://host"));
    }
}
