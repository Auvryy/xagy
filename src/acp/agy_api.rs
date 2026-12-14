//! agy's local server. `agy acp` runs one next to the connection over stdio, for its own programs.
//! It can do what the protocol over stdio has no words for, such as renaming or rewinding.
//!
//! It is not documented and can change with a new agy, so every use has to cope with an error.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::OnceCell;

/// agy only accepts requests with the token in this variable. xagy makes a new one for each start.
pub const TOKEN_VARIABLE: &str = "ANTIGRAVITY_SERVER_CSRF_TOKEN";
const SERVICE: &str = "/exa.language_server_pb.LanguageServerService/";

#[derive(Debug)]
pub struct AgyApi {
    token: String,
    /// Where agy writes the port.
    log: LogFile,
    port: OnceCell<u16>,
}

#[derive(Debug, Clone)]
enum LogFile {
    At(PathBuf),
    /// In this folder, with the process ID in its name.
    Of(PathBuf, u32),
}

impl LogFile {
    fn find(&self) -> Option<PathBuf> {
        match self {
            Self::At(path) => Some(path.clone()),
            Self::Of(folder, pid) => {
                let end = format!("-{pid}.log");
                std::fs::read_dir(folder)
                    .ok()?
                    .flatten()
                    .filter(|f| f.file_name().to_string_lossy().ends_with(&end))
                    // The system can use a process ID again
                    .max_by_key(|f| f.metadata().and_then(|m| m.modified()).ok())
                    .map(|f| f.path())
            }
        }
    }
}

/// A token nobody can guess.
pub fn new_token() -> Result<String> {
    let mut bytes = [0u8; 24];
    getrandom::fill(&mut bytes).map_err(|e| anyhow!("no random numbers: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn read_log_edges(path: &std::path::Path) -> Option<String> {
    use std::io::{Read, Seek, SeekFrom};
    const EDGE: usize = 32 * 1024;
    let mut file = std::fs::File::open(path).ok()?;
    let len = file.metadata().ok()?.len() as usize;
    if len <= EDGE * 2 {
        let mut buf = Vec::with_capacity(len);
        file.read_to_end(&mut buf).ok()?;
        return Some(String::from_utf8_lossy(&buf).into_owned());
    }
    let mut head = vec![0u8; EDGE];
    let n_head = file.read(&mut head).ok()?;
    head.truncate(n_head);
    file.seek(SeekFrom::End(-(EDGE as i64))).ok()?;
    let mut tail = Vec::with_capacity(EDGE);
    file.read_to_end(&mut tail).ok()?;
    let mut out = String::from_utf8_lossy(&head).into_owned();
    out.push('\n');
    out.push_str(&String::from_utf8_lossy(&tail));
    Some(out)
}

fn port_in(log: &str) -> Option<u16> {
    log.lines().rev().find_map(|line| {
        let (_, rest) = line.split_once("listening on random port at ")?;
        let (port, rest) = rest.split_once(' ')?;
        (rest.trim() == "for HTTP").then(|| port.parse().ok())?
    })
}

impl AgyApi {
    /// `args` are the arguments agy was started with.
    pub fn new(token: String, args: &[String], folder: PathBuf, pid: u32) -> Self {
        let given = args
            .iter()
            .position(|a| a == "--log-file")
            .and_then(|i| args.get(i + 1))
            .or_else(|| args.iter().find(|a| a.starts_with("--log-file=")))
            .map(|a| PathBuf::from(a.trim_start_matches("--log-file=")));
        Self {
            token,
            log: given.map_or_else(|| LogFile::Of(folder, pid), LogFile::At),
            port: OnceCell::new(),
        }
    }

    async fn port(&self) -> Result<u16> {
        let find = || async {
            // agy starts the server with the first session, which can be just now
            for _ in 0..30 {
                let source = self.log.clone();
                let port = tokio::task::spawn_blocking(move || {
                    let text = source.find().and_then(|p| read_log_edges(&p))?;
                    port_in(&text)
                })
                .await
                .ok()
                .flatten();
                if let Some(port) = port {
                    return Ok(port);
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            bail!("this agy has no local server")
        };
        self.port.get_or_try_init(find).await.copied()
    }

    /// Send a request and read the head of the answer.
    async fn send(&self, method: &str, kind: &str, body: &[u8]) -> Result<(u16, Body)> {
        let port = self.port().await?;
        let stream = TcpStream::connect(("127.0.0.1", port))
            .await
            .context("agy's local server does not answer")?;
        let mut stream = BufReader::new(stream);
        let head = format!(
            "POST {SERVICE}{method} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: {kind}\r\n\
             Connect-Protocol-Version: 1\r\nx-antigravity-csrf-token: {}\r\nContent-Length: {}\r\n\
             Connection: close\r\n\r\n",
            self.token,
            body.len()
        );
        stream.write_all(&[head.as_bytes(), body].concat()).await?;
        stream.flush().await?;

        let mut line = String::new();
        stream.read_line(&mut line).await?;
        let status = line
            .split(' ')
            .nth(1)
            .and_then(|s| s.parse().ok())
            .context("agy's local server gave an answer xagy does not understand")?;
        let mut chunked = false;
        let mut length = None;
        loop {
            line.clear();
            if stream.read_line(&mut line).await? == 0 || line.trim().is_empty() {
                break;
            }
            let lower = line.to_ascii_lowercase();
            if let Some(value) = lower.strip_prefix("content-length:") {
                length = value.trim().parse().ok();
            } else if lower.starts_with("transfer-encoding:") {
                chunked = lower.contains("chunked");
            }
        }
        let body = Body {
            stream,
            chunked,
            left: if chunked { Some(0) } else { length },
        };
        Ok((status, body))
    }

    /// Call a method and return its answer.
    pub async fn call(&self, method: &str, request: &Value) -> Result<Value> {
        let work = async {
            let body = serde_json::to_vec(request)?;
            let (status, mut answer) = self.send(method, "application/json", &body).await?;
            let mut bytes = Vec::new();
            while let Some(part) = answer.next().await? {
                bytes.extend(part);
            }
            let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
            if status == 200 {
                return Ok(value);
            }
            bail!(explain(status, &value))
        };
        tokio::time::timeout(Duration::from_secs(30), work)
            .await
            .map_err(|_| anyhow!("agy's local server takes too long"))?
    }

    /// Call a method that answers in several messages.
    pub async fn stream(&self, method: &str, request: &Value) -> Result<Messages> {
        let work = async {
            let json = serde_json::to_vec(request)?;
            let mut body = vec![0u8];
            body.extend(u32::try_from(json.len())?.to_be_bytes());
            body.extend(json);
            let (status, mut answer) = self.send(method, "application/connect+json", &body).await?;
            if status != 200 {
                let mut bytes = Vec::new();
                while let Some(part) = answer.next().await? {
                    bytes.extend(part);
                }
                bail!(explain(
                    status,
                    &serde_json::from_slice(&bytes).unwrap_or(Value::Null)
                ));
            }
            Ok(Messages {
                body: answer,
                bytes: Vec::new(),
            })
        };
        tokio::time::timeout(Duration::from_secs(30), work)
            .await
            .map_err(|_| anyhow!("agy's local server takes too long"))?
    }
}

fn explain(status: u16, value: &Value) -> String {
    match value["message"].as_str() {
        Some(message) if !message.is_empty() => message.to_string(),
        _ if status == 404 || status == 501 => "this version of agy cannot do that".to_string(),
        _ => format!("agy's local server gave error {status}"),
    }
}

struct Body {
    stream: BufReader<TcpStream>,
    chunked: bool,
    /// Bytes left in this chunk, or in the whole body. None: until the connection ends.
    left: Option<usize>,
}

impl Body {
    /// The next bytes. None at the end.
    async fn next(&mut self) -> Result<Option<Vec<u8>>> {
        if self.chunked && self.left == Some(0) {
            let mut line = String::new();
            while line.trim().is_empty() {
                line.clear();
                if self.stream.read_line(&mut line).await? == 0 {
                    return Ok(None);
                }
            }
            let size = line.split(';').next().unwrap_or("").trim();
            match usize::from_str_radix(size, 16)? {
                0 => return Ok(None),
                n => self.left = Some(n),
            }
        }
        let mut buf = vec![0u8; self.left.unwrap_or(16_384).min(16_384)];
        if buf.is_empty() {
            return Ok(None);
        }
        let n = self.stream.read(&mut buf).await?;
        if n == 0 {
            return Ok(None);
        }
        if let Some(left) = &mut self.left {
            *left -= n;
        }
        buf.truncate(n);
        Ok(Some(buf))
    }
}

pub struct Messages {
    body: Body,
    bytes: Vec<u8>,
}

impl Messages {
    /// The next message. None after the last one.
    pub async fn next(&mut self) -> Result<Option<Value>> {
        loop {
            if let [flags, a, b, c, d, ..] = self.bytes[..] {
                let end = 5 + u32::from_be_bytes([a, b, c, d]) as usize;
                if self.bytes.len() >= end {
                    let value: Value =
                        serde_json::from_slice(&self.bytes[5..end]).unwrap_or(json!({}));
                    self.bytes.drain(..end);
                    if flags & 2 == 0 {
                        return Ok(Some(value));
                    }
                    return match value["error"]["message"].as_str() {
                        Some(e) => Err(anyhow!("{e}")),
                        None => Ok(None),
                    };
                }
            }
            match self.body.next().await? {
                Some(more) => self.bytes.extend(more),
                None => return Ok(None),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::net::TcpListener;

    /// Answers one request with these bytes, in pieces, and returns the request.
    async fn serve(answer: Vec<u8>) -> (AgyApi, tokio::task::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let task = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            // All of the request: closing with unread data resets the connection
            let mut buf = Vec::new();
            loop {
                let text = String::from_utf8_lossy(&buf).into_owned();
                if let Some((head, _)) = text.split_once("\r\n\r\n") {
                    let length = head
                        .lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "));
                    let length: usize = length.unwrap().parse().unwrap();
                    if buf.len() >= head.len() + 4 + length {
                        break;
                    }
                }
                assert_ne!(s.read_buf(&mut buf).await.unwrap(), 0);
            }
            for part in answer.chunks(7) {
                s.write_all(part).await.unwrap();
                s.flush().await.unwrap();
            }
            String::from_utf8_lossy(&buf).into_owned()
        });
        let api = AgyApi::new("secret".into(), &[], PathBuf::new(), 0);
        api.port.set(port).unwrap();
        (api, task)
    }

    #[tokio::test]
    async fn reads_answers_and_errors() {
        let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\n{\"a\": 1 }";
        let (api, request) = serve(answer.to_vec()).await;
        let got = api.call("Rename", &json!({"x": 2})).await.unwrap();
        assert_eq!(got["a"], 1);
        let request = request.await.unwrap();
        assert!(request.contains("LanguageServerService/Rename HTTP/1.1"));
        assert!(request.contains("x-antigravity-csrf-token: secret"));

        let chunked = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n5\r\n: \"b\"\r\n1\r\n}\r\n0\r\n\r\n";
        let (api, _task) = serve(chunked.to_vec()).await;
        assert_eq!(api.call("X", &json!({})).await.unwrap()["a"], "b");

        let error = b"HTTP/1.1 500 No\r\nContent-Length: 18\r\n\r\n{\"message\":\"busy\"}";
        let (api, _task) = serve(error.to_vec()).await;
        let e = api.call("X", &json!({})).await.unwrap_err();
        assert_eq!(e.to_string(), "busy");

        let gone = b"HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n";
        let (api, _task) = serve(gone.to_vec()).await;
        let e = api.call("X", &json!({})).await.unwrap_err();
        assert!(e.to_string().contains("cannot do that"));
    }

    #[tokio::test]
    async fn reads_several_messages() {
        let mut answer = b"HTTP/1.1 200 OK\r\n\r\n".to_vec();
        for (flag, text) in [(0u8, r#"{"n":1}"#), (0, r#"{"n":2}"#), (2, "{}")] {
            answer.push(flag);
            answer.extend((text.len() as u32).to_be_bytes());
            answer.extend(text.as_bytes());
        }
        let (api, _task) = serve(answer).await;
        let mut messages = api.stream("X", &json!({})).await.unwrap();
        assert_eq!(messages.next().await.unwrap().unwrap()["n"], 1);
        assert_eq!(messages.next().await.unwrap().unwrap()["n"], 2);
        assert!(messages.next().await.unwrap().is_none());
    }

    #[test]
    fn finds_the_port_in_the_log() {
        let log = "I1 x] Language server listening on random port at 35435 for HTTPS (gRPC)\n\
                   I1 x] Language server listening on random port at 40425 for HTTP\nmore\n";
        assert_eq!(port_in(log), Some(40425));
        assert_eq!(port_in("nothing"), None);
        assert_ne!(new_token().unwrap(), new_token().unwrap());
    }
}
