#[cfg(target_arch = "wasm32")]
use crate::types::{CmdExecRequest, CmdExecResponse};
#[cfg(target_arch = "wasm32")]
use rune_pdk::ToolCallRequest;
#[cfg(target_arch = "wasm32")]
use serde_json::{Value, json};

#[cfg(target_arch = "wasm32")]
#[extism_pdk::host_fn("extism:host/user")]
extern "ExtismHost" {
    fn host_cmd_exec(input: String) -> String;
}

#[cfg(target_arch = "wasm32")]
pub fn execute_tool(request: ToolCallRequest) -> Result<Value, String> {
    let payload_str =
        serde_json::to_string(&request).map_err(|e| format!("Serialization error: {}", e))?;

    let cmd_req = CmdExecRequest {
        program: "rune-ssh-native".to_string(),
        args: vec!["--exec".to_string(), payload_str],
        cwd: None,
    };

    let raw_req = serde_json::to_string(&cmd_req).map_err(|e| e.to_string())?;
    let raw_resp =
        unsafe { host_cmd_exec(raw_req) }.map_err(|e| format!("Host execution failed: {:?}", e))?;

    let resp: CmdExecResponse = serde_json::from_str(&raw_resp)
        .map_err(|e| format!("Failed to parse host response: {}", e))?;

    if !resp.success && resp.stdout.trim().is_empty() {
        return Err(if !resp.stderr.is_empty() {
            resp.stderr
        } else {
            "rune-ssh-native exited with failure".to_string()
        });
    }

    let parsed_val: Value = serde_json::from_str(&resp.stdout).map_err(|e| {
        format!(
            "Failed to parse output JSON: {} (stdout: {})",
            e, resp.stdout
        )
    })?;

    if let Some(err) = parsed_val.get("error").and_then(Value::as_str) {
        return Err(err.to_string());
    }

    Ok(parsed_val)
}

#[cfg(not(target_arch = "wasm32"))]
pub fn execute_tool(request: rune_pdk::ToolCallRequest) -> Result<serde_json::Value, String> {
    use crate::{profile::Profile, session, transfer::Remote, types::Request};
    use std::time::{Duration, Instant};

    let request = Request::parse(request)?;
    let profile = Profile::load(request.profile())?;
    let deadline = Instant::now() + Duration::from_secs(20);
    if let Request::SshRunCommand(args) = request {
        let command = profile
            .commands
            .get(&args.command)
            .filter(|value| !value.is_empty() && !value.contains('\0'))
            .ok_or("Unknown SSH command alias for this profile")?;
        let session = session::connect(&profile, deadline)?;
        return session::command(&session, command, deadline);
    }
    let session = session::connect(&profile, deadline)?;
    let remote = Remote::open(&session, &profile, deadline)?;
    match request {
        Request::SftpList(args) => remote.list(&args.remote_path),
        Request::SftpStat(args) => remote.stat(&args.remote_path),
        Request::SftpUpload(args) => remote.upload(&profile, &args),
        Request::SftpDownload(args) => remote.download(&profile, &args),
        Request::SshRunCommand(_) => unreachable!("command dispatched above"),
    }
}
