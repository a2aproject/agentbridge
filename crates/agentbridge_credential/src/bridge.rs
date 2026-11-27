// Copyright AGNTCY Contributors (https://github.com/agntcy)
// SPDX-License-Identifier: Apache-2.0

//! A credential holder in another process, reached over a Unix socket.
//!
//! One JSON line each way. The request is
//! `{"peer_did": "...", "challenge": "<the challenge JSON as received>"}`, the
//! response `{"vp_token": "..."}` or `{"error": "..."}`.

use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::{json, Value};

/// Longest line either side reads, newline included.
const MAX_LINE_BYTES: u64 = 64 * 1024;

fn read_line(stream: &UnixStream) -> io::Result<Value> {
    let mut line = Vec::new();
    BufReader::new(Read::take(stream, MAX_LINE_BYTES)).read_until(b'\n', &mut line)?;
    if line.last() != Some(&b'\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the line is cut short or longer than 64 KiB",
        ));
    }
    serde_json::from_slice(&line).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn write_line(mut stream: &UnixStream, value: &Value) -> io::Result<()> {
    let mut line = value.to_string();
    line.push('\n');
    stream.write_all(line.as_bytes())
}

/// Ask the holder listening at `path` to answer `challenge` for a send to
/// `peer_did`. `Err` is the reason the sender refuses.
pub fn request(
    path: &Path,
    peer_did: &str,
    challenge: &str,
    timeout: Duration,
) -> Result<String, String> {
    let ask = || {
        let stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        write_line(
            &stream,
            &json!({"peer_did": peer_did, "challenge": challenge}),
        )?;
        read_line(&stream)
    };
    let reply = ask().map_err(|e| format!("credential holder at {}: {e}", path.display()))?;
    match (reply["vp_token"].as_str(), reply["error"].as_str()) {
        (Some(token), _) => Ok(token.to_string()),
        (None, Some(err)) => Err(format!("the credential holder refused: {err}")),
        (None, None) => Err("the credential holder sent neither a vp_token nor an error".into()),
    }
}

/// Read one request from `stream`, answer it with `answer(peer_did, challenge)`
/// and write the response.
pub fn serve_one(
    stream: UnixStream,
    answer: impl FnOnce(&str, &str) -> Result<String, String>,
) -> io::Result<()> {
    let asked = read_line(&stream)?;
    let reply = match (asked["peer_did"].as_str(), asked["challenge"].as_str()) {
        (Some(peer_did), Some(challenge)) => match answer(peer_did, challenge) {
            Ok(token) => json!({ "vp_token": token }),
            Err(err) => json!({ "error": err }),
        },
        _ => json!({ "error": "the request needs a `peer_did` and a `challenge`" }),
    };
    write_line(&stream, &reply)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;
    use std::thread;

    const TIMEOUT: Duration = Duration::from_secs(5);

    /// A listener in a fresh directory, and a thread that runs `serve` on its
    /// first connection.
    fn holder(
        serve: impl FnOnce(UnixStream) + Send + 'static,
    ) -> (
        tempfile::TempDir,
        std::path::PathBuf,
        thread::JoinHandle<()>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("holder.sock");
        let listener = UnixListener::bind(&path).unwrap();
        let server = thread::spawn(move || serve(listener.accept().unwrap().0));
        (dir, path, server)
    }

    #[test]
    fn request_gets_the_token_serve_one_answers_with() {
        let (_dir, path, server) = holder(|stream| {
            serve_one(stream, |peer_did, challenge| {
                Ok(format!("token-for-{peer_did}-{challenge}"))
            })
            .unwrap()
        });
        let token = request(&path, "did:key:zPeer", r#"{"nonce":"n"}"#, TIMEOUT);
        server.join().unwrap();
        assert_eq!(token.unwrap(), r#"token-for-did:key:zPeer-{"nonce":"n"}"#);
    }

    #[test]
    fn an_error_reply_comes_back_as_err() {
        let (_dir, path, server) =
            holder(|stream| serve_one(stream, |_, _| Err("nothing to release".into())).unwrap());
        let err = request(&path, "did:key:zPeer", "{}", TIMEOUT).expect_err("refused");
        server.join().unwrap();
        assert!(err.contains("nothing to release"), "{err}");
    }

    #[test]
    fn an_oversized_line_comes_back_as_err() {
        let (_dir, path, server) = holder(|stream| {
            read_line(&stream).unwrap();
            let token = "a".repeat(MAX_LINE_BYTES as usize);
            let _ = write_line(&stream, &json!({ "vp_token": token }));
        });
        let err = request(&path, "did:key:zPeer", "{}", TIMEOUT).expect_err("too long");
        server.join().unwrap();
        assert!(err.contains("64 KiB"), "{err}");
    }

    #[test]
    fn serve_one_refuses_an_oversized_request() {
        let (_dir, path, server) = holder(|stream| {
            assert!(serve_one(stream, |_, _| Ok("token".into())).is_err());
        });
        let challenge = "a".repeat(MAX_LINE_BYTES as usize);
        assert!(request(&path, "did:key:zPeer", &challenge, TIMEOUT).is_err());
        server.join().unwrap();
    }
}
