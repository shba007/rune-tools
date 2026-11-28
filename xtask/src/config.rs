use std::process::Command;
fn needs_dotenvx(text: &str) -> bool {
    text.contains("encrypted:")
        || text.contains("$(")
        || text.match_indices("${").any(|(i, _)| {
            let expression = text[i + 2..].split('}').next().unwrap_or_default();
            expression
                .chars()
                .any(|c| !c.is_ascii_alphanumeric() && c != '_')
        })
}
pub fn test_plugin(name: &str) -> bool {
    let path = format!("mcps/{name}/.env");
    let text = match std::fs::read_to_string(&path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => {
            eprintln!("Cannot read {path}");
            return false;
        }
    };
    let mut command = if needs_dotenvx(&text) {
        let mut c = Command::new("dotenvx");
        c.args(["run", "-f", &path, "--", "cargo"]);
        c
    } else {
        let mut c = Command::new("cargo");
        let vars = dotenvy::from_read_iter(text.as_bytes());
        for item in vars {
            match item {
                Ok((k, v)) => {
                    if std::env::var_os(&k).is_none() {
                        c.env(k, v);
                    }
                }
                Err(_) => {
                    eprintln!("Invalid dotenv entry in {path}");
                    return false;
                }
            }
        }
        c
    };
    let scratch = match test_scratch() {
        Ok(dir) => dir,
        Err(error) => {
            eprintln!("Cannot prepare tool test directory under temp/tool-tests: {error}");
            return false;
        }
    };
    for key in ["TEMP", "TMP", "TMPDIR"] {
        command.env(key, scratch.path());
    }
    command.args([
        "test",
        "--locked",
        "-p",
        name,
        "--all-features",
        "--",
        "--show-output",
    ]);
    let passed = command.status().is_ok_and(|s| s.success());
    if let Err(error) = clean_test_scratch(scratch) {
        eprintln!("Cannot clean tool test directory under temp/tool-tests: {error}");
        return false;
    }
    passed
}

fn test_scratch() -> std::io::Result<tempfile::TempDir> {
    let root = std::path::Path::new("temp/tool-tests");
    std::fs::create_dir_all(root)?;
    tempfile::Builder::new()
        .prefix("run-")
        .tempdir_in(std::path::absolute(root)?)
}

#[cfg(not(windows))]
fn clean_test_scratch(scratch: tempfile::TempDir) -> std::io::Result<()> {
    scratch.close()
}

#[cfg(windows)]
fn clean_test_scratch(scratch: tempfile::TempDir) -> std::io::Result<()> {
    use std::os::windows::fs::MetadataExt;
    use std::path::Path;

    // Git creates read-only object files on Windows. Clear the attribute in
    // the owned scratch directory only, without traversing reparse points.
    #[allow(
        clippy::permissions_set_readonly_false,
        reason = "Windows-only cleanup clears the read-only attribute without changing Unix mode bits"
    )]
    fn make_removable(dir: &Path) -> std::io::Result<()> {
        const REPARSE_POINT: u32 = 0x400;
        for entry in std::fs::read_dir(dir)? {
            let path = entry?.path();
            let meta = std::fs::symlink_metadata(&path)?;
            if meta.file_attributes() & REPARSE_POINT != 0 {
                continue;
            }
            let mut permissions = meta.permissions();
            if permissions.readonly() {
                permissions.set_readonly(false);
                std::fs::set_permissions(&path, permissions)?;
            }
            if meta.is_dir() {
                make_removable(&path)?;
            }
        }
        Ok(())
    }

    let path = scratch.path().to_owned();
    match scratch.close() {
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            if std::fs::symlink_metadata(&path)?.file_attributes() & 0x400 != 0 {
                return Err(error);
            }
            make_removable(&path)?;
            std::fs::remove_dir_all(&path)
        }
        result => result,
    }
}
pub fn requirements() -> crate::release::Result<()> {
    let mut encrypted = false;
    for p in crate::release::plugins(std::path::Path::new("."))? {
        let path = std::path::Path::new(&p.folder).join(".env");
        match std::fs::read_to_string(path) {
            Ok(s) => encrypted |= needs_dotenvx(&s),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    crate::release::output("dotenvx", encrypted)
}
#[cfg(test)]
mod tests {
    #[test]
    fn advanced_dotenv_capabilities_are_retained() {
        assert!(super::needs_dotenvx("KEY=encrypted:example"));
        assert!(super::needs_dotenvx("KEY=$(example-command)"));
        assert!(super::needs_dotenvx("KEY=${OTHER:-fallback}"));
        assert!(!super::needs_dotenvx("KEY=${OTHER}\nPLAIN='some value'"));
    }
    #[test]
    fn dotenv_values_and_substitution() {
        let vars: Vec<_> = dotenvy::from_read_iter(
            b"FIRST=local\nSECOND='with spaces'\nTHIRD=${FIRST}\n".as_slice(),
        )
        .collect::<Result<_, _>>()
        .unwrap();
        assert_eq!(vars[0], ("FIRST".into(), "local".into()));
        assert_eq!(vars[1].1, "with spaces");
        assert_eq!(vars[2].1, "local");
    }
}
