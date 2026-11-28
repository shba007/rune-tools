use serde_json::{Value, json};
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
};

const LIMIT: usize = 128 * 1024;

pub fn configured(args: &Value) -> Result<Value, String> {
    let root = std::env::var("REPO_PATH")
        .or_else(|_| std::env::var("ALLOWED_DIR"))
        .map_err(|_| "Configure a trusted absolute REPO_PATH for git_ops")?;
    inspect(
        Path::new(&root),
        args["operation"].as_str().unwrap_or_default(),
    )
}

pub fn inspect(root: &Path, operation: &str) -> Result<Value, String> {
    if !root.is_absolute() || !root.join(".git").is_dir() {
        return Err("git_ops requires an absolute root of a trusted local Git checkout".into());
    }
    let args: &[&str] = match operation {
        "status" => &[
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--ignore-submodules=all",
        ],
        "diff" => &[
            "diff",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=all",
        ],
        "diff_staged" => &[
            "diff",
            "--cached",
            "--no-ext-diff",
            "--no-textconv",
            "--no-color",
            "--ignore-submodules=all",
        ],
        "log" => &[
            "log",
            "-20",
            "--format=%H%x00%s",
            "-z",
            "--no-show-signature",
        ],
        _ => return Err("Unknown Git inspection operation".into()),
    };
    let binary = rune_pdk::resolve_binary_executable("git").unwrap_or_else(|_| "git".into());
    let mut command = Command::new(binary);
    command
        .args([
            "--no-pager",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "core.untrackedCache=false",
        ])
        .args(args)
        .current_dir(root)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
            && !key.eq_ignore_ascii_case("GIT_OPTIONAL_LOCKS")
        {
            command.env_remove(key);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|e| format!("Cannot start Git: {e}"))?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .unwrap()
        .take((LIMIT + 1) as u64)
        .read_to_end(&mut bytes);
    let truncated = bytes.len() > LIMIT;
    if truncated || read.is_err() {
        let _ = child.kill();
    }
    let exit = child
        .wait()
        .map_err(|e| format!("Cannot wait for Git: {e}"))?;
    read.map_err(|e| format!("Cannot read Git output: {e}"))?;
    if !exit.success() && !truncated {
        return Err(format!(
            "git {operation} failed ({exit}); check the configured checkout and its history"
        ));
    }
    if truncated {
        bytes.truncate(LIMIT);
        let delimiter = if operation.starts_with("diff") {
            b'\n'
        } else {
            0
        };
        bytes.truncate(
            bytes
                .iter()
                .rposition(|b| *b == delimiter)
                .map_or(0, |i| i + 1),
        );
    }
    let output = String::from_utf8_lossy(&bytes);
    let entries: Vec<Value> = match operation {
        "status" => output
            .split_terminator('\0')
            .filter_map(|row| Some(json!({"status":row.get(..2)?,"text":row.get(3..)?})))
            .collect(),
        "log" => {
            let mut fields = output.split_terminator('\0');
            std::iter::from_fn(|| Some(json!({"commit":fields.next()?, "text":fields.next()?})))
                .collect()
        }
        _ => output.lines().map(|line| json!({"text": line})).collect(),
    };
    Ok(json!({"operation":operation, "entries": entries, "truncated":truncated}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspects_real_repository_without_modifying_it() {
        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .args(args)
                    .current_dir(root)
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
        };
        git(&["init"]);
        std::fs::write(root.join("a.txt"), "before\n").unwrap();
        git(&["add", "a.txt"]);
        git(&[
            "-c",
            "user.name=Example",
            "-c",
            "user.email=example@example.test",
            "commit",
            "-m",
            "fixture",
        ]);
        std::fs::write(root.join("a.txt"), "after\n").unwrap();
        std::fs::write(root.join("b.txt"), "staged\n").unwrap();
        git(&["add", "b.txt"]);
        let index = std::fs::read(root.join(".git/index")).unwrap();
        let status = inspect(root, "status").unwrap();
        assert_eq!(
            status["entries"],
            json!([{"status":" M","text":"a.txt"},{"status":"A ","text":"b.txt"}])
        );
        assert!(
            inspect(root, "diff")
                .unwrap()
                .to_string()
                .contains("+after")
        );
        assert!(
            inspect(root, "diff_staged")
                .unwrap()
                .to_string()
                .contains("+staged")
        );
        assert_eq!(
            inspect(root, "log").unwrap()["entries"][0]["text"],
            "fixture"
        );
        assert!(inspect(root, "commit").is_err());
        assert_eq!(std::fs::read(root.join(".git/index")).unwrap(), index);
    }
}
