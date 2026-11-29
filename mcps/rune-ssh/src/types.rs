use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CmdExecRequest {
    pub program: String,
    pub args: Vec<String>,
    #[serde(default)]
    pub cwd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CmdExecResponse {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
#[serde(tag = "name", content = "arguments", rename_all = "snake_case")]
pub(crate) enum Request {
    SshRunCommand(Command),
    SftpList(RemotePath),
    SftpStat(RemotePath),
    SftpUpload(Transfer),
    SftpDownload(Transfer),
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Command {
    pub profile: String,
    pub command: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct RemotePath {
    pub profile: String,
    pub remote_path: String,
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub(crate) struct Transfer {
    pub profile: String,
    pub local_path: String,
    pub remote_path: String,
    #[serde(default)]
    pub dry_run: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl Request {
    pub fn parse(request: rune_pdk::ToolCallRequest) -> Result<Self, String> {
        let request: Self = serde_json::from_value(
            serde_json::json!({"name":request.name, "arguments":request.arguments}),
        )
        .map_err(|error| format!("Invalid SSH tool arguments: {error}"))?;
        if !valid_alias(request.profile()) {
            return Err("profile must be a configured name of 1 to 64 letters, digits, dots, dashes, or underscores".into());
        }
        match &request {
            Self::SshRunCommand(args) if !valid_alias(&args.command) => {
                return Err("command must select an operator-configured alias".into());
            }
            Self::SftpList(args) | Self::SftpStat(args) => {
                crate::transfer::relative(&args.remote_path, true)?;
            }
            Self::SftpUpload(args) | Self::SftpDownload(args) => {
                crate::transfer::relative(&args.remote_path, false)?;
                crate::transfer::relative(&args.local_path, false)?;
            }
            Self::SshRunCommand(_) => {}
        }
        Ok(request)
    }

    pub fn profile(&self) -> &str {
        match self {
            Self::SshRunCommand(args) => &args.profile,
            Self::SftpList(args) | Self::SftpStat(args) => &args.profile,
            Self::SftpUpload(args) | Self::SftpDownload(args) => &args.profile,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn valid_alias(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}
