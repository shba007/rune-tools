use base64::{Engine, engine::general_purpose::STANDARD_NO_PAD};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};

const MAX_CONFIG_BYTES: u64 = 64 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profile {
    pub host: String,
    #[serde(default = "default_port")]
    pub port: u16,
    pub username: String,
    pub private_key_path: PathBuf,
    host_key_sha256: String,
    pub local_root: PathBuf,
    pub remote_root: String,
    #[serde(default)]
    pub commands: BTreeMap<String, String>,
}

fn default_port() -> u16 {
    22
}

impl Profile {
    pub fn load(name: &str) -> Result<Self, String> {
        let path = std::env::var_os("ssh_profiles_file")
            .or_else(|| std::env::var_os("RUNE_SSH_PROFILES_FILE"))
            .ok_or("Configure RUNE_SSH_PROFILES_FILE before calling rune-ssh")?;
        if !Path::new(&path).is_absolute() {
            return Err("RUNE_SSH_PROFILES_FILE must be absolute".into());
        }
        let mut bytes = Vec::new();
        let file =
            File::open(path).map_err(|error| format!("Cannot open SSH profiles file: {error}"))?;
        if !file
            .metadata()
            .map_err(|error| error.to_string())?
            .is_file()
        {
            return Err("SSH profiles must be a regular JSON file".into());
        }
        file.take(MAX_CONFIG_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| format!("Cannot read SSH profiles file: {error}"))?;
        if bytes.len() as u64 > MAX_CONFIG_BYTES {
            return Err("SSH profiles file exceeds 64 KiB".into());
        }
        let mut profiles: BTreeMap<String, Self> =
            serde_json::from_slice(&bytes).map_err(|error| {
                format!(
                    "Invalid SSH profiles JSON at line {}, column {}",
                    error.line(),
                    error.column()
                )
            })?;
        let profile = profiles.remove(name).ok_or("Unknown SSH profile")?;
        profile.validate()?;
        Ok(profile)
    }

    fn validate(&self) -> Result<(), String> {
        if self.host.is_empty()
            || self
                .host
                .chars()
                .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '/' | '\\' | '@'))
            || self.username.is_empty()
            || self.username.chars().any(char::is_control)
            || self.port == 0
        {
            return Err("SSH profile requires a host, username, and nonzero port".into());
        }
        if !self.private_key_path.is_absolute() || !self.local_root.is_absolute() {
            return Err("SSH profile private_key_path and local_root must be absolute".into());
        }
        if !self.remote_root.starts_with('/') || self.remote_root == "/" {
            return Err("SSH profile remote_root must be an absolute directory below /".into());
        }
        super::transfer::relative(&self.remote_root[1..], false)?;
        self.fingerprint()?;
        Ok(())
    }

    pub fn fingerprint(&self) -> Result<[u8; 32], String> {
        let invalid = || "host_key_sha256 must be an OpenSSH SHA256 fingerprint";
        self.host_key_sha256
            .strip_prefix("SHA256:")
            .and_then(|value| STANDARD_NO_PAD.decode(value).ok())
            .and_then(|bytes| bytes.try_into().ok())
            .ok_or_else(|| invalid().into())
    }
}
