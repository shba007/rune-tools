use crate::profile::Profile;
use serde_json::{Value, json};
use ssh2::{HashType, Session};
use std::{
    io::{self, Read},
    net::{TcpStream, ToSocketAddrs},
    thread,
    time::{Duration, Instant},
};

const SOCKET_TIMEOUT: Duration = Duration::from_secs(4);
const OUTPUT_LIMIT: usize = 64 * 1024;

pub(crate) fn connect(profile: &Profile, deadline: Instant) -> Result<Session, String> {
    let expected = profile.fingerprint()?;
    let addresses = (profile.host.as_str(), profile.port)
        .to_socket_addrs()
        .map_err(|error| format!("Could not resolve configured SSH host: {error}"))?;
    let mut last_error = None;
    let mut tcp = None;
    for address in addresses {
        let timeout = remaining(deadline)?.min(SOCKET_TIMEOUT);
        match TcpStream::connect_timeout(&address, timeout) {
            Ok(stream) => {
                tcp = Some(stream);
                break;
            }
            Err(error) => last_error = Some(error),
        }
    }
    let tcp = tcp.ok_or_else(|| {
        last_error.map_or_else(
            || "Configured SSH host has no address".into(),
            |error| format!("SSH connection failed: {error}"),
        )
    })?;

    let mut session = Session::new().map_err(|error| error.to_string())?;
    session.set_tcp_stream(tcp);
    set_timeout(&session, deadline)?;
    session
        .handshake()
        .map_err(|error| format!("SSH handshake failed: {error}"))?;
    if session.host_key_hash(HashType::Sha256) != Some(expected.as_slice()) {
        return Err("SSH host key does not match the configured fingerprint".into());
    }
    set_timeout(&session, deadline)?;
    session
        .userauth_pubkey_file(&profile.username, None, &profile.private_key_path, None)
        .map_err(|error| format!("SSH public-key authentication failed: {error}"))?;
    if !session.authenticated() {
        return Err("SSH server did not accept public-key authentication".into());
    }
    Ok(session)
}

pub(crate) fn remaining(deadline: Instant) -> Result<Duration, String> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .ok_or_else(|| "SSH operation timed out".into())
}

pub(crate) fn set_timeout(session: &Session, deadline: Instant) -> Result<(), String> {
    session.set_timeout(remaining(deadline)?.min(SOCKET_TIMEOUT).as_millis().max(1) as u32);
    Ok(())
}

pub(crate) fn command(
    session: &Session,
    command: &str,
    deadline: Instant,
) -> Result<Value, String> {
    set_timeout(session, deadline)?;
    let mut channel = session
        .channel_session()
        .map_err(|error| format!("Cannot open SSH command channel: {error}"))?;
    channel
        .exec(command)
        .map_err(|error| format!("Could not start configured SSH command: {error}"))?;
    set_timeout(session, deadline)?;
    channel
        .send_eof()
        .map_err(|error| format!("Could not close SSH command input: {error}"))?;

    let mut stdout = Captured::default();
    let mut stderr = Captured::default();
    let mut stdout_stream = channel.stream(0);
    let mut stderr_stream = channel.stderr();
    session.set_blocking(false);
    let result = loop {
        if remaining(deadline).is_err() {
            break Ok((None, true));
        }
        let progress = (|| {
            Ok::<_, String>(stdout.read(&mut stdout_stream)? | stderr.read(&mut stderr_stream)?)
        })();
        match progress {
            Err(error) => break Err(error),
            Ok(true) => {}
            Ok(false) if channel.eof() => match channel.wait_close() {
                Ok(()) => {
                    let status = channel.exit_status().map_err(|error| error.to_string());
                    break status.map(|status| (Some(status), false));
                }
                Err(error) if error.code() == ssh2::ErrorCode::Session(-37) => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(error) => break Err(format!("SSH command did not close cleanly: {error}")),
            },
            Ok(false) => thread::sleep(Duration::from_millis(10)),
        }
    };
    // Keep channel cleanup nonblocking when the remote process has timed out.
    let (status, timed_out) = result?;
    Ok(json!({
        "stdout":String::from_utf8_lossy(&stdout.bytes),
        "stderr":String::from_utf8_lossy(&stderr.bytes),
        "exitCode":status,
        "timedOut":timed_out,
        "truncated":stdout.truncated || stderr.truncated
    }))
}

#[derive(Default)]
struct Captured {
    bytes: Vec<u8>,
    truncated: bool,
}

impl Captured {
    fn read(&mut self, input: &mut impl Read) -> Result<bool, String> {
        let mut buffer = [0; 8192];
        let read = match input.read(&mut buffer) {
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => 0,
            Err(error) => return Err(format!("Could not read SSH command output: {error}")),
        };
        let keep = read.min(OUTPUT_LIMIT - self.bytes.len());
        self.bytes.extend_from_slice(&buffer[..keep]);
        self.truncated |= keep < read;
        Ok(read != 0)
    }
}
