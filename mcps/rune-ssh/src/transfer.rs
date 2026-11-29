use crate::{profile::Profile, session::set_timeout, types::Transfer};
use cap_std::{ambient_authority, fs::Dir};
use serde_json::{Value, json};
use ssh2::{ErrorCode, FileStat, FileType, OpenFlags, OpenType, RenameFlags, Session, Sftp};
use std::{
    fmt::Write as _,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Instant,
};

const MAX_TRANSFER: u64 = 32 * 1024 * 1024;
const MAX_ENTRIES: usize = 200;
const MAX_PATH_BYTES: usize = 1024;
const STAGE_PREFIX: &str = ".rune-ssh-";

pub(crate) fn relative(path: &str, allow_root: bool) -> Result<&str, String> {
    if allow_root && path == "." {
        return Ok(path);
    }
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.split('/').any(|part| !valid_segment(part))
    {
        return Err(
            "Use a relative path with ordinary names and forward slashes, without traversal".into(),
        );
    }
    Ok(path)
}

fn valid_segment(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part.starts_with(STAGE_PREFIX)
        || part
            .chars()
            .any(|c| c.is_control() || "\\:*?\"<>|".contains(c))
    {
        return false;
    }
    let first = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    !matches!(
        first.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
            | "COM¹"
            | "COM²"
            | "COM³"
            | "LPT¹"
            | "LPT²"
            | "LPT³"
    )
}

pub(crate) struct Remote<'a> {
    sftp: Sftp,
    session: &'a Session,
    root: String,
    deadline: Instant,
}

impl Drop for Remote<'_> {
    fn drop(&mut self) {
        // libssh2 closes the subsystem on drop. Bound time waiting for the peer's close.
        self.session.set_timeout(500);
    }
}

impl<'a> Remote<'a> {
    pub fn open(
        session: &'a Session,
        profile: &Profile,
        deadline: Instant,
    ) -> Result<Self, String> {
        set_timeout(session, deadline)?;
        let sftp = session
            .sftp()
            .map_err(|error| format!("Cannot open SFTP subsystem: {error}"))?;
        set_timeout(session, deadline)?;
        let canonical = sftp
            .realpath(Path::new(&profile.remote_root))
            .map_err(remote_error)?;
        if canonical.as_os_str().to_str() != Some(&profile.remote_root) {
            return Err(
                "The configured remote_root must be canonical and must not traverse symlinks"
                    .into(),
            );
        }
        set_timeout(session, deadline)?;
        if !sftp.lstat(&canonical).map_err(remote_error)?.is_dir() {
            return Err("The configured remote_root is not a directory".into());
        }
        Ok(Self {
            sftp,
            session,
            root: profile.remote_root.clone(),
            deadline,
        })
    }

    fn timeout(&self) -> Result<(), String> {
        set_timeout(self.session, self.deadline)
    }

    // SFTP paths always use the remote server's POSIX separators, including on Windows clients.
    fn resolve(&self, path: &str) -> Result<(PathBuf, Option<FileStat>), String> {
        let mut remote = self.root.clone();
        if path == "." {
            self.timeout()?;
            let stat = self.sftp.lstat(Path::new(&remote)).map_err(remote_error)?;
            return Ok((PathBuf::from(remote), Some(stat)));
        }
        let mut parts = path.split('/').peekable();
        while let Some(part) = parts.next() {
            remote.push('/');
            remote.push_str(part);
            self.timeout()?;
            let stat = match self.sftp.lstat(Path::new(&remote)) {
                Ok(stat) => Some(stat),
                Err(error) if parts.peek().is_none() && error.code() == ErrorCode::SFTP(2) => None,
                Err(error) => return Err(remote_error(error)),
            };
            if stat
                .as_ref()
                .is_some_and(|stat| stat.file_type() == FileType::Symlink)
            {
                return Err("SFTP paths cannot traverse symbolic links".into());
            }
            if parts.peek().is_none() {
                return Ok((PathBuf::from(remote), stat));
            }
            if !stat.is_some_and(|stat| stat.is_dir()) {
                return Err("SFTP parent path must be a directory".into());
            }
        }
        Err("Remote path is required".into())
    }

    pub fn stat(&self, path: &str) -> Result<Value, String> {
        let (_, stat) = self.resolve(path)?;
        let name = path.rsplit('/').next().expect("nonempty relative path");
        Ok(json!({"path": path, "entry": entry(name, &stat.ok_or("Remote path does not exist")?)}))
    }

    pub fn list(&self, path: &str) -> Result<Value, String> {
        let (remote, stat) = self.resolve(path)?;
        if !stat.is_some_and(|stat| stat.is_dir()) {
            return Err("Requested remote directory does not exist".into());
        }
        self.timeout()?;
        let mut dir = self.sftp.opendir(&remote).map_err(remote_error)?;
        let mut entries = Vec::new();
        let mut truncated = false;
        loop {
            self.timeout()?;
            match dir.readdir() {
                Ok((name, stat)) => {
                    let Some(name) = name.to_str().filter(|name| name.len() <= MAX_PATH_BYTES)
                    else {
                        truncated = true;
                        continue;
                    };
                    if matches!(name, "." | "..") || name.starts_with(STAGE_PREFIX) {
                        continue;
                    }
                    if entries.len() == MAX_ENTRIES {
                        truncated = true;
                        break;
                    }
                    entries.push(entry(name, &stat));
                }
                Err(error) if error.message() == "no more files" => break,
                Err(error) => return Err(remote_error(error)),
            }
        }
        self.timeout()?;
        dir.close().map_err(remote_error)?;
        Ok(json!({"path":path, "entries":entries, "truncated":truncated}))
    }

    pub fn upload(&self, profile: &Profile, request: &Transfer) -> Result<Value, String> {
        let (dir, source) = local_parent(profile, &request.local_path)?;
        require_local_file(&dir, source)?;
        let mut file = dir.open(source).map_err(local_error)?;
        let info = file.metadata().map_err(local_error)?;
        if !info.is_file() {
            return Err("Local source must be a regular file".into());
        }
        let size = limited(info.len())?;
        let (destination, stat) = self.resolve(&request.remote_path)?;
        if stat.is_some() {
            return Err("Remote destination already exists".into());
        }
        if request.dry_run {
            return Ok(receipt(request, size));
        }

        let (parent, _) = request.remote_path.rsplit_once('/').unwrap_or(("", ""));
        let temporary = if parent.is_empty() {
            format!("{}/{}", self.root, stage_name()?)
        } else {
            format!("{}/{}/{}", self.root, parent, stage_name()?)
        };
        let temporary = Path::new(&temporary);
        self.timeout()?;
        let mut handle = self
            .sftp
            .open_mode(
                temporary,
                OpenFlags::WRITE | OpenFlags::EXCLUSIVE,
                0o600,
                OpenType::File,
            )
            .map_err(remote_error)?;
        let result = (|| {
            self.copy(&mut file, &mut handle, size)?;
            self.timeout()?;
            handle.close().map_err(remote_error)?;
            self.timeout()?;
            self.sftp
                .rename(temporary, &destination, Some(RenameFlags::empty()))
                .map_err(|error| {
                    format!(
                        "Could not publish upload: {error}. Inspect the destination before retrying"
                    )
                })?;
            Ok(receipt(request, size))
        })();
        drop(handle);
        result.map_err(|error: String| {
            self.session.set_timeout(2000);
            match self.sftp.unlink(temporary) {
                Ok(()) => error,
                Err(cleanup) if cleanup.code() == ErrorCode::SFTP(2) => error,
                Err(_) => format!(
                    "{error}. A staging file may remain at {}",
                    temporary.display()
                ),
            }
        })
    }

    pub fn download(&self, profile: &Profile, request: &Transfer) -> Result<Value, String> {
        let (dir, target) = local_parent(profile, &request.local_path)?;
        match dir.symlink_metadata(target) {
            Ok(_) => return Err("Local destination already exists".into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(local_error(error)),
        }
        let (source, stat) = self.resolve(&request.remote_path)?;
        let stat = stat
            .filter(FileStat::is_file)
            .ok_or("Remote source must be a regular file")?;
        let size = limited(stat.size.ok_or("Remote server did not report file size")?)?;
        if request.dry_run {
            return Ok(receipt(request, size));
        }
        self.timeout()?;
        let mut input = self.sftp.open(source).map_err(remote_error)?;
        self.timeout()?;
        if !input.stat().map_err(remote_error)?.is_file() {
            return Err("Remote source must be a regular file".into());
        }
        let temporary = stage_name()?;
        let mut output = dir
            .open_with(
                &temporary,
                cap_std::fs::OpenOptions::new().write(true).create_new(true),
            )
            .map_err(local_error)?;
        let result = (|| {
            self.copy(&mut input, &mut output, size)?;
            output.sync_all().map_err(local_error)?;
            self.timeout()?;
            input.close().map_err(remote_error)?;
            drop(output);
            // Publishing by hard link is atomic and does not replace an existing destination.
            dir.hard_link(&temporary, &dir, target)
                .map_err(local_error)?;
            Ok(receipt(request, size))
        })();
        match (result, dir.remove_file(&temporary)) {
            (Ok(mut receipt), Err(_)) => {
                receipt["warning"] = json!(format!(
                    "Transfer succeeded but staging file {temporary} could not be removed"
                ));
                Ok(receipt)
            }
            (Err(error), Err(_)) => Err(format!(
                "{error}. Staging file {temporary} could not be removed"
            )),
            (result, Ok(())) => result,
        }
    }

    fn copy(
        &self,
        input: &mut impl Read,
        output: &mut impl Write,
        expected: u64,
    ) -> Result<(), String> {
        copy_checked(input, output, expected, || self.timeout())
    }
}

fn local_parent<'a>(profile: &Profile, path: &'a str) -> Result<(Dir, &'a str), String> {
    let root =
        Dir::open_ambient_dir(&profile.local_root, ambient_authority()).map_err(local_error)?;
    if let Some((parent, name)) = path.rsplit_once('/') {
        Ok((root.open_dir(parent).map_err(local_error)?, name))
    } else {
        Ok((root, path))
    }
}

fn require_local_file(dir: &Dir, name: &str) -> Result<(), String> {
    if !dir.symlink_metadata(name).map_err(local_error)?.is_file() {
        return Err("Local source must be a regular file without a symbolic link".into());
    }
    Ok(())
}

fn limited(size: u64) -> Result<u64, String> {
    if size > MAX_TRANSFER {
        Err("File exceeds the 32 MiB transfer limit".into())
    } else {
        Ok(size)
    }
}

fn entry(name: &str, stat: &FileStat) -> Value {
    let kind = match stat.file_type() {
        FileType::Directory => "directory",
        FileType::RegularFile => "file",
        FileType::Symlink => "symlink",
        _ => "other",
    };
    json!({"name":name,"kind":kind,"bytes":stat.size,"modifiedUnixSeconds":stat.mtime})
}

fn receipt(request: &Transfer, bytes: u64) -> Value {
    json!({"localPath":request.local_path,"remotePath":request.remote_path,"bytes":bytes,
        "dryRun":request.dry_run,"warning":null})
}

fn stage_name() -> Result<String, String> {
    let mut random = [0_u8; 16];
    getrandom::fill(&mut random)
        .map_err(|error| format!("Could not allocate transfer staging name: {error}"))?;
    let mut name = STAGE_PREFIX.to_owned();
    for byte in random {
        write!(name, "{byte:02x}").expect("writing to String");
    }
    Ok(name)
}

fn copy_checked(
    input: &mut impl Read,
    output: &mut impl Write,
    expected: u64,
    mut check_deadline: impl FnMut() -> Result<(), String>,
) -> Result<(), String> {
    let mut total = 0_u64;
    let mut buffer = [0; 32 * 1024];
    loop {
        check_deadline()?;
        let count = input
            .read(&mut buffer)
            .map_err(|error| format!("Transfer read failed: {error}"))?;
        if count == 0 {
            return if total == expected {
                Ok(())
            } else {
                Err("Source size changed during transfer".into())
            };
        }
        total += count as u64;
        if total > expected {
            return Err("Source size changed during transfer".into());
        }
        let mut remaining = &buffer[..count];
        while !remaining.is_empty() {
            check_deadline()?;
            let written = output
                .write(remaining)
                .map_err(|error| format!("Transfer write failed: {error}"))?;
            if written == 0 {
                return Err("Transfer write did not make progress".into());
            }
            remaining = &remaining[written..];
        }
    }
}

fn local_error(error: io::Error) -> String {
    format!("Local transfer path error: {error}")
}

fn remote_error(error: ssh2::Error) -> String {
    format!("SFTP error: {error}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_escapes_and_windows_special_paths() {
        for path in [
            "../secret",
            "here/../secret",
            "/secret",
            "D:/secret",
            "here\\x",
            "NUL.csv",
            "dir/AUX",
            "dir/.",
            "dir/.rune-ssh-stage",
            "dir//file",
            "file.",
        ] {
            assert!(relative(path, false).is_err(), "{path}");
        }
        assert_eq!(relative(".", true), Ok("."));
        assert!(relative("dir/normal name.pdf", false).is_ok());
    }

    #[test]
    fn copy_rejects_source_size_changes() {
        for expected in [2, 4] {
            let mut output = Vec::new();
            assert!(
                copy_checked(&mut b"abc".as_slice(), &mut output, expected, || Ok(())).is_err()
            );
        }
        let mut output = Vec::new();
        assert!(copy_checked(&mut b"abc".as_slice(), &mut output, 3, || Ok(())).is_ok());
        assert_eq!(output, b"abc");
    }
}
