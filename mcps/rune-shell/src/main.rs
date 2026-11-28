use rune_pdk::{RiskLevel, ToolCallRequest, ToolDefinition, ToolEffect, ToolRules};
use rune_sidecar::SidecarHandler;
use serde_json::{Value, json};
use std::{
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

const OUTPUT_LIMIT: usize = 64 * 1024;
const RUN_LIMIT: Duration = Duration::from_secs(24);

fn definitions() -> Vec<ToolDefinition> {
    [
        ("run_command", "Run an approved project test recipe in a local container.", "recipe",
            json!({"type":"string","enum":["pytest","cargo_test","bun_test"],"description":"Owner-approved test recipe."})),
        ("eval_python", "Evaluate a short Python verification script in a local container.", "code",
            json!({"type":"string","maxLength":16384,"description":"Python source to execute."})),
        ("eval_js", "Evaluate a short JavaScript verification script in a local container.", "code",
            json!({"type":"string","maxLength":16384,"description":"JavaScript source to execute."})),
    ].into_iter().map(|(name, description, key, prop)| {
        ToolDefinition::new(name, description, json!({
            "type":"object","properties":{(key):prop},"required":[key],"additionalProperties":false
        })).with_rules(ToolRules::exec(RiskLevel::High, vec![ToolEffect::Exec], ["docker"]))
    }).collect()
}

fn schema() -> Value {
    json!({
        "type":"object","properties":{
            "stdout":{"type":"string","description":"Captured standard output, including script print output."},
            "stderr":{"type":"string","description":"Captured standard error, including script exceptions."},
            "exitCode":{"type":["integer","null"],"description":"Process exit code, or null on timeout."},
            "durationMs":{"type":"integer","minimum":0,"description":"Elapsed wall time in milliseconds."},
            "timedOut":{"type":"boolean","description":"Whether the execution deadline was reached."},
            "truncated":{"type":"boolean","description":"Whether either output stream exceeded its capture limit."}
        },
        "required":["stdout","stderr","exitCode","durationMs","timedOut","truncated"],
        "additionalProperties":false
    })
}

struct Recipe {
    image_key: &'static str,
    argv: Vec<String>,
    project: bool,
}

fn recipe(request: &ToolCallRequest) -> Result<Recipe, String> {
    let (image_key, argv, project) = match request.name.as_str() {
        "run_command" => match request.arguments["recipe"].as_str() {
            Some("pytest") => (
                "RUNE_SHELL_PYTEST_IMAGE",
                vec!["python", "-m", "pytest", "-p", "no:cacheprovider"],
                true,
            ),
            Some("cargo_test") => (
                "RUNE_SHELL_CARGO_IMAGE",
                vec![
                    "cargo",
                    "test",
                    "--locked",
                    "--offline",
                    "--target-dir",
                    "/build/target",
                ],
                true,
            ),
            Some("bun_test") => ("RUNE_SHELL_BUN_IMAGE", vec!["bun", "test"], true),
            _ => return Err("Choose pytest, cargo_test or bun_test".into()),
        },
        "eval_python" | "eval_js" => {
            let code = request.arguments["code"]
                .as_str()
                .ok_or("Missing code string")?;
            if code.len() > 16 * 1024 || code.contains('\0') {
                return Err("Code must have at most 16384 UTF-8 bytes and contain no NUL".into());
            }
            if request.name == "eval_python" {
                (
                    "RUNE_SHELL_PYTHON_IMAGE",
                    vec!["python", "-I", "-B", "-c", code],
                    false,
                )
            } else {
                ("RUNE_SHELL_JS_IMAGE", vec!["node", "-e", code], false)
            }
        }
        _ => return Err("Unknown rune-shell tool".into()),
    };
    Ok(Recipe {
        image_key,
        argv: argv.into_iter().map(str::to_owned).collect(),
        project,
    })
}

fn container_args(
    recipe: &Recipe,
    image: &str,
    name: &str,
    root: Option<&Path>,
) -> Result<Vec<String>, String> {
    // Require a preloaded, immutable local image selected by the operator.
    if !image
        .strip_prefix("sha256:")
        .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(format!(
            "Set {} to the sha256 ID of a preloaded local image",
            recipe.image_key
        ));
    }
    let mut args: Vec<String> = [
        "run",
        "--rm",
        "--pull=never",
        "--network=none",
        "--read-only",
        "--init",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--user=65534:65534",
        "--memory=1g",
        "--cpus=1",
        "--pids-limit=128",
        "--ipc=private",
        "--log-driver=none",
        "--tmpfs=/tmp:rw,nosuid,nodev,size=512m,mode=1777",
        "--env=HOME=/tmp",
        "--env=PYTHONDONTWRITEBYTECODE=1",
        "--entrypoint=/usr/bin/timeout",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    args.extend(["--name".into(), name.into()]);
    if recipe.image_key == "RUNE_SHELL_CARGO_IMAGE" {
        // Cargo runs the binaries it just built. Keep executable scratch
        // space separate from the read-only project mount.
        args.push("--tmpfs=/build:rw,exec,nosuid,nodev,size=512m,mode=1777".into());
    }
    if recipe.project {
        let root = root
            .filter(|root| root.is_absolute() && root.is_dir())
            .ok_or("Configure RUNE_SHELL_PROJECT_ROOT as a trusted absolute project directory")?;
        let root = root
            .to_str()
            .filter(|path| !path.contains([',', '"', '\n', '\r']))
            .ok_or("Project directory cannot be expressed as a Docker bind mount")?;
        args.extend([
            "--mount".into(),
            format!("type=bind,source={root},target=/project,readonly,bind-recursive=disabled"),
            "--workdir=/project".into(),
        ]);
    } else {
        args.push("--workdir=/tmp".into());
    }
    // This deadline lives inside the container and also applies if Kit ends the sidecar.
    args.extend([image.into(), "--kill-after=2s".into(), "20s".into()]);
    args.extend(recipe.argv.iter().cloned());
    Ok(args)
}

fn read_output(mut pipe: impl Read) -> io::Result<(String, bool)> {
    let mut saved = Vec::new();
    let mut truncated = false;
    let mut buffer = [0; 8192];
    loop {
        let count = pipe.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        let keep = count.min(OUTPUT_LIMIT - saved.len());
        saved.extend_from_slice(&buffer[..keep]);
        truncated |= keep < count;
    }
    Ok((String::from_utf8_lossy(&saved).into_owned(), truncated))
}

fn capture(command: &mut Command, timeout: Duration) -> io::Result<Value> {
    let start = Instant::now();
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let out = thread::spawn(move || read_output(stdout));
    let err = thread::spawn(move || read_output(stderr));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if start.elapsed() < timeout => thread::sleep(Duration::from_millis(20)),
            other => {
                let _ = child.kill();
                child.wait()?;
                other?;
                break None;
            }
        }
    };
    // A Docker client owns its pipes. Container descendants cannot inherit these host handles.
    let (stdout, out_cut) = out
        .join()
        .map_err(|_| io::Error::other("stdout reader failed"))??;
    let (stderr, err_cut) = err
        .join()
        .map_err(|_| io::Error::other("stderr reader failed"))??;
    let exit_code = status.and_then(|status| status.code());
    Ok(json!({
        "stdout": stdout, "stderr":stderr, "exitCode": exit_code,
        "durationMs": start.elapsed().as_millis() as u64, "timedOut":status.is_none(),
        "truncated":out_cut || err_cut
    }))
}

fn docker(binary: &Path) -> Command {
    let mut command = Command::new(binary);
    let socket = if cfg!(windows) {
        "npipe:////./pipe/dockerDesktopLinuxEngine"
    } else {
        "unix:///var/run/docker.sock"
    };
    command
        .env_remove("DOCKER_CONTEXT")
        .arg("--host")
        .arg(socket);
    command
}

fn execute(request: &ToolCallRequest) -> Result<Value, String> {
    if std::env::var("RUNE_SHELL_ENABLED").as_deref() != Ok("true") {
        return Err("rune-shell is disabled. The operator must set RUNE_SHELL_ENABLED=true".into());
    }
    let recipe = recipe(request)?;
    let image =
        std::env::var(recipe.image_key).map_err(|_| format!("Configure {}", recipe.image_key))?;
    let root = std::env::var_os("RUNE_SHELL_PROJECT_ROOT").map(PathBuf::from);
    let token = tempfile::Builder::new()
        .prefix("rune-shell-")
        .tempdir()
        .map_err(|e| format!("Cannot reserve a container name: {e}"))?;
    let name = token.path().file_name().unwrap().to_str().unwrap();
    let args = container_args(&recipe, &image, name, root.as_deref())?;
    let binary = PathBuf::from(rune_pdk::resolve_binary_executable("docker")?);
    let result = capture(docker(&binary).args(args), RUN_LIMIT);
    if result.as_ref().is_err()
        || result
            .as_ref()
            .is_ok_and(|result| result["timedOut"] == true)
    {
        let cleanup = capture(
            docker(&binary).args(["rm", "-f", name]),
            Duration::from_secs(3),
        );
        match cleanup {
            Ok(cleanup)
                if cleanup["exitCode"] == 0
                    || cleanup["stderr"]
                        .as_str()
                        .unwrap_or_default()
                        .contains("No such container") => {}
            Ok(cleanup) => {
                return Err(format!(
                    "Could not confirm cleanup of container {name}: {}",
                    cleanup["stderr"]
                ));
            }
            Err(error) => {
                return Err(format!(
                    "Could not confirm cleanup of container {name}: {error}"
                ));
            }
        }
    }
    let mut result = result.map_err(|e| format!("Docker execution failed: {e}"))?;
    if result["exitCode"] == 125 {
        return Err(format!(
            "Docker could not launch the sandbox: {}",
            result["stderr"].as_str().unwrap_or_default()
        ));
    }
    if result["exitCode"] == 124 {
        result["timedOut"] = json!(true);
        result["exitCode"] = Value::Null;
    }
    Ok(result)
}

struct Shell;

impl SidecarHandler for Shell {
    fn info(&self) -> Value {
        json!({"name":"rune-shell","version":env!("CARGO_PKG_VERSION")})
    }

    fn list_tools(&self) -> Vec<ToolDefinition> {
        definitions()
    }

    fn published_tools(&self) -> Value {
        json!(
            definitions()
                .into_iter()
                .map(|tool| tool.with_output_schema(schema()))
                .collect::<Vec<_>>()
        )
    }

    fn call_tool(&self, request: ToolCallRequest) -> Result<Value, String> {
        Ok(match execute(&request) {
            Ok(result) => rune_pdk::structured_tool_result(
                result.to_string(),
                result.as_object().unwrap().clone(),
            ),
            Err(error) => rune_pdk::tool_error(error),
        })
    }
}

fn main() -> io::Result<()> {
    rune_sidecar::run_stdio(Shell)
}

#[cfg(test)]
mod tests;
