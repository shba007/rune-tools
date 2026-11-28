use crate::{access::ReadFs, pilot_reads::relative_path};
use regex::RegexBuilder;
use serde_json::{Value, json};
use std::path::PathBuf;

pub(crate) fn search(args: &Value, root: &str, fs: &dyn ReadFs) -> Result<Value, String> {
    const FILE_BYTES: usize = 256 * 1024;
    const SCAN_BYTES: usize = 16 * 1024 * 1024;
    const MATCHES: usize = 100;
    let normalized_root = root.replace('\\', "/");
    if !normalized_root.starts_with('/')
        && !matches!(
            normalized_root.as_bytes(),
            [b'a'..=b'z' | b'A'..=b'Z', b':', b'/', ..]
        )
    {
        return Err("Configure an absolute allowed_dir before searching files".into());
    }
    let pattern = args["pattern"]
        .as_str()
        .ok_or("Expected a search pattern")?;
    if pattern.len() > 1024 {
        return Err("Search pattern exceeds 1024 bytes".into());
    }
    let escaped;
    let pattern = if args["literal"] == true {
        escaped = regex::escape(pattern);
        &escaped
    } else {
        pattern
    };
    let regex = RegexBuilder::new(pattern)
        .size_limit(512 * 1024)
        .build()
        .map_err(|e| format!("Invalid search pattern: {e}"))?;
    let path = relative_path(args["path"].as_str().unwrap_or("."), root)?;
    let meta = fs
        .stat(&path)
        .map_err(|e| format!("Cannot inspect search path: {e}"))?;
    let mut pending = vec![(path, meta.is_dir, meta.is_file)];
    let mut matches = Vec::new();
    let mut scanned = 0;
    let mut visited = 0;
    let mut result_bytes = 0;
    let mut truncated = false;
    'search: while let Some((path, directory, file)) = pending.pop() {
        visited += 1;
        if visited > crate::read_tools::MAX_WALK_NODES || scanned >= SCAN_BYTES {
            truncated = true;
            break;
        }
        if directory {
            let entries = fs
                .list(&path)
                .map_err(|e| format!("Cannot list search directory: {e}"))?;
            for entry in entries.into_iter().rev().filter(|entry| {
                !entry.is_symlink
                    && !entry.name.starts_with('.')
                    && !matches!(entry.name.as_str(), "node_modules" | "target")
            }) {
                if pending.len() >= crate::read_tools::MAX_WALK_NODES {
                    truncated = true;
                    break;
                }
                let child: PathBuf = path.join(entry.name);
                pending.push((child, entry.meta.is_dir, entry.meta.is_file));
            }
        } else if file {
            let max = FILE_BYTES.min(SCAN_BYTES - scanned);
            let (bytes, total) = fs
                .read_range(&path, 0, max)
                .map_err(|e| format!("Cannot read search file: {e}"))?;
            scanned += bytes.len();
            let bytes = if total > bytes.len() as u64 {
                truncated = true;
                &bytes[..bytes.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1)]
            } else {
                &bytes
            };
            if bytes.contains(&0) {
                continue;
            }
            let Ok(text) = std::str::from_utf8(bytes) else {
                continue;
            };
            for (index, line) in text.lines().enumerate() {
                if regex.is_match(line) {
                    if matches.len() == MATCHES {
                        truncated = true;
                        break 'search;
                    }
                    let end = line.floor_char_boundary(512);
                    truncated |= end < line.len();
                    let row = json!({"path": path.strip_prefix(".").unwrap_or(&path).to_string_lossy().replace('\\', "/"), "line": index + 1, "text": &line[..end]});
                    result_bytes += row.to_string().len();
                    if result_bytes > 64 * 1024 {
                        truncated = true;
                        break 'search;
                    }
                    matches.push(row);
                }
            }
        }
    }
    Ok(json!({"matches": matches, "truncated": truncated}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::access::Scoped;

    #[test]
    fn searches_scoped_files_and_returns_line_numbers() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().to_str().unwrap();
        std::fs::write(temp.path().join("file.txt"), "skip\nmatch 123\nmatch xyz").unwrap();
        let fs = Scoped { root };
        let result = search(&json!({"pattern": "match [0-9]+"}), root, &fs).unwrap();
        assert_eq!(
            result,
            json!({"matches": [{"path":"file.txt","line":2,"text":"match 123"}], "truncated":false})
        );
        assert!(search(&json!({"pattern": "[", "literal":true}), root, &fs).is_ok());
        assert!(search(&json!({"pattern": "["}), root, &fs).is_err());
        assert!(search(&json!({"pattern": ".", "path":"../outside"}), root, &fs).is_err());
        std::fs::write(temp.path().join("many.txt"), "match 1\n".repeat(101)).unwrap();
        let result = search(&json!({"pattern": "match [0-9]+"}), root, &fs).unwrap();
        assert_eq!(result["matches"].as_array().unwrap().len(), 100);
        assert_eq!(result["truncated"], true);
    }
}
