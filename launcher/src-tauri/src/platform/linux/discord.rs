//! Discord Rich Presence IPC over Linux Unix domain sockets (`discord-ipc-0..9`).
//! Supports native, Flatpak, and Snap Discord installations without external crates.

use std::{
    env,
    io::{ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

use crate::discord_rpc::{PresencePayload, encode_frame};

const OP_HANDSHAKE: u32 = 0;
const OP_FRAME: u32 = 1;
const OP_CLOSE: u32 = 2;
const OP_PING: u32 = 3;
const OP_PONG: u32 = 4;

fn candidate_socket_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for key in ["XDG_RUNTIME_DIR", "TMPDIR", "TMP", "TEMP"] {
        if let Some(val) = env::var_os(key).filter(|v| !v.is_empty()) {
            let base = PathBuf::from(val);
            dirs.push(base.clone());
            // Flatpak and Snap Discord IPC locations inside XDG_RUNTIME_DIR.
            dirs.push(base.join("app").join("com.discordapp.Discord"));
            dirs.push(base.join("snap.discord"));
            dirs.push(base.join("app").join("dev.vencord.Vesktop"));
        }
    }
    dirs.push(PathBuf::from("/tmp"));
    dirs
}

pub struct Client {
    stream: UnixStream,
}

impl Client {
    pub fn connect(client_id: &str) -> Result<Self, String> {
        let mut last_err = "Discord desktop app not running".to_owned();
        for dir in candidate_socket_dirs() {
            if !dir.is_dir() {
                continue;
            }
            for slot in 0..10 {
                let path = dir.join(format!("discord-ipc-{slot}"));
                let Ok(stream) = UnixStream::connect(&path) else {
                    continue;
                };
                if stream.set_nonblocking(true).is_err() {
                    continue;
                }
                let mut client = Self { stream };
                match client.handshake(client_id) {
                    Ok(()) => return Ok(client),
                    Err(err) => last_err = err,
                }
            }
        }
        Err(last_err)
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut offset = 0usize;
        while offset < bytes.len() {
            match self.stream.write(&bytes[offset..]) {
                Ok(0) => return Err("Discord IPC socket closed".into()),
                Ok(n) => offset += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err("timed out writing to Discord".into());
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                Err(e) => return Err(format!("Discord IPC write failed: {e}")),
            }
        }
        Ok(())
    }

    fn read_exact(&mut self, buf: &mut [u8], deadline: Instant) -> Result<(), String> {
        let mut offset = 0usize;
        while offset < buf.len() {
            match self.stream.read(&mut buf[offset..]) {
                Ok(0) => return Err("Discord IPC socket closed".into()),
                Ok(n) => offset += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    if Instant::now() >= deadline {
                        return Err("timed out waiting for Discord".into());
                    }
                    thread::sleep(Duration::from_millis(15));
                }
                Err(e) => return Err(format!("Discord IPC read failed: {e}")),
            }
        }
        Ok(())
    }

    fn read_frame(&mut self, deadline: Instant) -> Result<(u32, Value), String> {
        let mut header = [0u8; 8];
        self.read_exact(&mut header, deadline)?;
        let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
        let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
        if len > 1024 * 1024 {
            return Err("oversized frame from Discord".into());
        }
        let mut body = vec![0u8; len];
        if len > 0 {
            self.read_exact(&mut body, deadline)?;
        }
        let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
        Ok((op, value))
    }

    fn handshake(&mut self, client_id: &str) -> Result<(), String> {
        let frame = encode_frame(OP_HANDSHAKE, &json!({ "v": 1, "client_id": client_id }));
        self.write_all(&frame)?;
        let deadline = Instant::now() + Duration::from_secs(3);
        let (op, value) = self.read_frame(deadline)?;
        if op == OP_CLOSE {
            let msg = value
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("Invalid Discord Application ID");
            return Err(msg.to_owned());
        }
        if op != OP_FRAME {
            return Err("unexpected Discord handshake reply".into());
        }
        Ok(())
    }

    pub fn poll_incoming(&mut self) -> Result<(), String> {
        loop {
            let mut header = [0u8; 8];
            match self.stream.read(&mut header) {
                Ok(0) => return Err("Discord IPC socket closed".into()),
                Ok(n) => {
                    let deadline = Instant::now() + Duration::from_millis(500);
                    if n < 8 {
                        self.read_exact(&mut header[n..], deadline)?;
                    }
                    let op = u32::from_le_bytes([header[0], header[1], header[2], header[3]]);
                    let len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]) as usize;
                    if len > 1024 * 1024 {
                        return Err("oversized frame from Discord".into());
                    }
                    let mut body = vec![0u8; len];
                    if len > 0 {
                        self.read_exact(&mut body, deadline)?;
                    }
                    let value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                    match op {
                        OP_CLOSE => {
                            let msg = value
                                .get("message")
                                .and_then(Value::as_str)
                                .unwrap_or("closed by Discord");
                            return Err(msg.to_owned());
                        }
                        OP_PING => {
                            let pong = encode_frame(OP_PONG, &value);
                            self.write_all(&pong)?;
                        }
                        _ => {}
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
                Err(e) => return Err(format!("Discord IPC read failed: {e}")),
            }
        }
    }

    pub fn set_activity(
        &mut self,
        payload: &PresencePayload,
        large_image: &str,
        large_text: &str,
        nonce: &mut u64,
    ) -> Result<(), String> {
        let id = *nonce;
        *nonce = nonce.wrapping_add(1);
        let frame = encode_frame(
            OP_FRAME,
            &json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": payload.pid,
                    "activity": payload.to_activity_json(large_image, large_text),
                },
                "nonce": id.to_string(),
            }),
        );
        self.write_all(&frame)
    }

    pub fn clear_activity(&mut self, pid: u32, nonce: &mut u64) -> Result<(), String> {
        let id = *nonce;
        *nonce = nonce.wrapping_add(1);
        let frame = encode_frame(
            OP_FRAME,
            &json!({
                "cmd": "SET_ACTIVITY",
                "args": {
                    "pid": pid,
                    "activity": Value::Null,
                },
                "nonce": id.to_string(),
            }),
        );
        self.write_all(&frame)
    }

    pub fn close(mut self) {
        let frame = encode_frame(OP_CLOSE, &json!({}));
        let _ = self.write_all(&frame);
    }
}
