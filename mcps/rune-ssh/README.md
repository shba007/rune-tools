# rune-ssh

Run named commands over SSH and inspect or transfer files over SFTP through Kit.

## Configure a profile

Create an operator-managed JSON file and set `RUNE_SSH_PROFILES_FILE` to its
absolute path before starting Kit. Each top-level key is a profile name.

```json
{
  "lab": {
    "host": "server.example.com",
    "port": 22,
    "username": "rune",
    "private_key_path": "C:/Users/me/.ssh/rune_rsa",
    "host_key_sha256": "SHA256:<fingerprint verified with your server administrator>",
    "local_root": "D:/Transfers",
    "remote_root": "/srv/rune-transfers",
    "commands": {
      "disk-status": "df -h /srv/rune-transfers"
    }
  }
}
```

Omit `port` for port 22 and `commands` for an SFTP-only profile. Configure a
dedicated, public-key-authenticated account. Use a key format supported by the
build's libssh2 backend. On Windows, an unencrypted RSA PEM key and a server
with RSA-SHA2 host keys work with the Windows CNG backend. Store the key and
profile file outside all transfer roots. Verify the server fingerprint through
a trusted channel. The tool checks the pinned fingerprint before offering the
client identity.

```powershell
$env:RUNE_SSH_PROFILES_FILE = 'D:/Settings/rune-ssh-profiles.json'
cargo run -- serve
```

Run the command above from the Kit repository after installing the native build.

## Tools

| Tool | Arguments besides `profile` | Result |
| --- | --- | --- |
| `ssh_run_command` | `command` alias | stdout, stderr, exit code, timeout, and truncation |
| `sftp_list` | `remotePath` | Up to 200 entries and a truncation flag |
| `sftp_stat` | `remotePath` | Entry type, size, and last modification time |
| `sftp_upload` | `localPath`, `remotePath`, optional `dryRun` | A preview or a transfer receipt |
| `sftp_download` | `remotePath`, `localPath`, optional `dryRun` | A preview or a transfer receipt |

Use forward slashes in relative paths and `.` to inspect the remote root.
Both roots and destination parent directories must already exist. Use a
canonical POSIX path for the remote root and restrict the remote SSH account's
server-side permissions to its intended files. File transfers accept regular
files up to 32 MiB. Uploads publish via an SFTP rename that refuses an existing
destination. Downloads publish via a hard link and require a local filesystem
that supports hard links. Both operations stage the transfer in the destination
directory before publishing it. A lost connection can leave a remote staging
file if cleanup cannot reach the server.

Commands are fixed strings defined in the profile. Each output stream keeps
the first 64 KiB and reports truncation. A timed-out command closes the client
session. Whether the command stops on the server depends on the server and
the command.

## Build

```powershell
cargo build --locked -p rune-ssh --features native
```

For a local Kit install, name the staged binary `rune-ssh.exe` on Windows
(or `rune-ssh` elsewhere), place `plugin.toml` beside it, and run
`rune-kit install <staged-binary> --version 0.1.1`. Restart Kit to discover the
tools. Remove the registration with `rune-kit uninstall rune-ssh`.
