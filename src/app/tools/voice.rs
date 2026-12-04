//! `/voice`: say a message instead of typing it. agy reads the microphone and turns the sound into
//! text. The text goes into the prompt, where it can be changed before it is sent.

use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use crossterm::event::{KeyCode, KeyEvent};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::process::{Child, Command};
use tokio::sync::{mpsc, watch};

use crate::acp::AcpBackend;
use crate::acp::agy_api::AgyApi;
use crate::app::agy_data::agy_program;
use crate::app::panel::{Panel, Row};
use crate::app::state::{AppState, UiAsyncEvent, Update};
use crate::app::tools::Tool;

/// 0.1 seconds of 16-bit sound at 16,000 per second.
const CHUNK: usize = 3200;
const LONGEST: Duration = Duration::from_secs(210);
/// Below this, nobody speaks.
const QUIET: i32 = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Listen,
    Finish,
    Discard,
}

#[derive(Debug)]
pub struct Voice {
    number: u64,
    wanted: watch::Sender<Wanted>,
    text: String,
    /// When the microphone started.
    since: Option<Instant>,
    heard: bool,
    level: i32,
}

/// Alt+V: start, or stop and use the text.
pub async fn toggle(app: &mut AppState, backend: &Arc<dyn AcpBackend>) {
    if app.tools.voice.is_some() {
        finish(app);
        return;
    }
    let (Some(server), Some(session)) = (backend.local_server(), app.session_id.clone()) else {
        app.set_toast(if app.is_demo {
            "Not available in the demo"
        } else {
            "agy is not running · /reconnect"
        });
        return;
    };
    let Some(tx) = app.ui_tx.clone() else { return };
    let (wanted, wanted_rx) = watch::channel(Wanted::Listen);
    app.tools.voice_number += 1;
    let number = app.tools.voice_number;
    app.tools.voice = Some(Voice {
        number,
        wanted,
        text: String::new(),
        since: None,
        heard: false,
        level: 0,
    });
    show(app);
    tokio::spawn(async move {
        let microphone = Microphone::open();
        let result = listen(&server, &session, microphone, wanted_rx, |update| {
            send(&tx, number, update);
        })
        .await;
        send(
            &tx,
            number,
            Event::Done(result.map_err(|e| format!("{e:#}"))),
        );
    });
}

enum Event {
    Started,
    Level(i32),
    Text(String),
    Done(Result<(), String>),
}

fn send(tx: &mpsc::UnboundedSender<UiAsyncEvent>, number: u64, event: Event) {
    let change = move |app: &mut AppState| received(app, number, event);
    let _ = tx.send(UiAsyncEvent::Update(Update(Box::new(change))));
}

fn received(app: &mut AppState, number: u64, event: Event) {
    let Some(voice) = app.tools.voice.as_mut().filter(|v| v.number == number) else {
        return; // discarded
    };
    match event {
        Event::Started => voice.since = Some(Instant::now()),
        Event::Level(level) => {
            voice.level = level;
            voice.heard |= level > QUIET;
        }
        Event::Text(text) => voice.text = text,
        Event::Done(result) => {
            let text = voice.text.trim().to_string();
            app.tools.voice = None;
            app.close_tool(Tool::Voice);
            if !text.is_empty() {
                app.insert_in_prompt(&text);
            }
            match result {
                Err(e) => app.open_info("Voice stopped", vec![e]),
                Ok(()) if text.is_empty() => app.set_toast("Nothing was heard"),
                Ok(()) => app.set_toast("Read it, then press Enter to send"),
            }
            return;
        }
    }
    show(app);
}

fn show(app: &mut AppState) {
    let Some(voice) = &app.tools.voice else {
        return;
    };
    let mut panel = Panel::new(Tool::Voice, "Voice")
        .button("Enter use the text", super::ENTER)
        .button("Esc discard", super::ESC);
    let finishing = *voice.wanted.borrow() == Wanted::Finish;
    let status = match voice.since {
        _ if finishing => "Writing the rest…".to_string(),
        None => "Starting the microphone…".to_string(),
        Some(t) if !voice.heard && t.elapsed() > Duration::from_secs(3) => {
            "The microphone is silent. Check that it is on and not muted.".to_string()
        }
        Some(t) => {
            // Twice as loud is one more block
            let loud = (voice.level / QUIET).max(1).ilog2().min(7) as usize;
            let secs = t.elapsed().as_secs();
            format!(
                "Listening {}:{:02} {}",
                secs / 60,
                secs % 60,
                "▮".repeat(loud)
            )
        }
    };
    panel.notes = vec![status];
    panel.empty = "Speak now. Google turns it into text.".to_string();
    panel.rows = voice.text.lines().map(Row::note).collect();
    if app.panel.as_ref().is_some_and(|p| p.tool == Tool::Voice) {
        app.refresh_panel(panel);
    } else {
        app.show_panel(panel);
    }
}

fn finish(app: &mut AppState) {
    if let Some(voice) = &app.tools.voice {
        voice.wanted.send_replace(Wanted::Finish);
    }
    show(app);
}

pub fn handle_key(app: &mut AppState, key: KeyEvent) -> bool {
    match key.code {
        KeyCode::Enter | KeyCode::Char(' ') => finish(app),
        KeyCode::Esc | KeyCode::Char('q') => {
            if let Some(voice) = app.tools.voice.take() {
                voice.wanted.send_replace(Wanted::Discard);
            }
            app.close_panel();
            app.set_toast("Discarded");
        }
        _ => return false,
    }
    true
}

async fn listen(
    server: &AgyApi,
    session: &str,
    microphone: impl Future<Output = Result<Microphone>>,
    mut wanted: watch::Receiver<Wanted>,
    report: impl Fn(Event),
) -> Result<()> {
    let request = json!({
        "mimeType": "audio/pcm;rate=16000",
        "preCursorText": "",
        "postCursorText": "",
        "cascadeId": session,
    });
    let wait = Duration::from_secs(15);
    let mut answers = tokio::time::timeout(wait, async {
        let mut answers = server.stream("StreamAudioTranscription", &request).await?;
        let first = answers.next().await?.unwrap_or_default();
        anyhow::Ok((answers, first["ready"]["sessionId"].clone()))
    })
    .await
    .map_err(|_| anyhow!("Google's speech service gave no answer"))??;
    let id = answers
        .1
        .as_str()
        .context("agy cannot turn speech into text now")?;
    let id = id.to_string();

    // agy's answers arrive while sound is sent
    let (text_tx, mut texts) = mpsc::unbounded_channel::<Result<Value>>();
    let reading = tokio::spawn(async move {
        loop {
            match answers.0.next().await {
                Ok(Some(message)) => {
                    let end = message.get("complete").is_some();
                    if text_tx.send(Ok(message)).is_err() || end {
                        break;
                    }
                }
                Ok(None) => break,
                Err(e) => {
                    let _ = text_tx.send(Err(e));
                    break;
                }
            }
        }
    });
    let _stop_reading = AbortOnDrop(reading);

    let mut microphone = microphone.await?;
    report(Event::Started);
    let end = tokio::time::sleep(LONGEST);
    tokio::pin!(end);
    let mut chunk = Vec::with_capacity(CHUNK);
    let mut number = 0u64;
    loop {
        tokio::select! {
            _ = wanted.changed() => break,
            () = &mut end => break,
            text = texts.recv() => match text {
                Some(text) => show_text(&text?, &report),
                None => break,
            },
            read = microphone.sound.read_buf(&mut chunk) => {
                if read? == 0 {
                    if number == 0 {
                        return Err(microphone.problem().await);
                    }
                    break;
                }
                while chunk.len() >= CHUNK {
                    let rest = chunk.split_off(CHUNK);
                    report(Event::Level(loudest(&chunk)));
                    let sound = json!({
                        "sessionId": id,
                        "data": BASE64.encode(&chunk),
                        "sequenceNumber": number,
                    });
                    server.call("SendAudioChunk", &sound).await?;
                    number += 1;
                    chunk = rest;
                }
            }
        }
    }
    microphone.close().await;
    let done = json!({ "sessionId": id, "lastSequenceNumber": number.saturating_sub(1) });
    server.call("EndAudioSession", &done).await?;
    if *wanted.borrow() == Wanted::Discard {
        return Ok(());
    }
    // The last words
    let rest = async {
        while let Some(text) = texts.recv().await {
            show_text(&text?, &report);
        }
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(10), rest)
        .await
        .unwrap_or(Ok(()))
}

fn show_text(message: &Value, report: &impl Fn(Event)) {
    // Every message has all the text so far
    if let Some(text) = message["transcription"]["text"].as_str() {
        report(Event::Text(text.to_string()));
    }
}

fn loudest(chunk: &[u8]) -> i32 {
    chunk
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i32::from(i16::from_le_bytes(*b)).abs())
        .max()
        .unwrap_or(0)
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// agy finds the microphone on every system and offers its sound on a local port.
struct Microphone {
    sound: TcpStream,
    agy: Option<Child>,
}

impl Microphone {
    async fn open() -> Result<Self> {
        // The user's own one, such as from another computer over SSH
        if let Ok(address) = std::env::var("ANTIGRAVITY_MIC")
            && !address.is_empty()
        {
            let sound = TcpStream::connect(&address)
                .await
                .with_context(|| format!("No microphone at {address} (ANTIGRAVITY_MIC)"))?;
            return Ok(Self { sound, agy: None });
        }
        let free = TcpListener::bind("127.0.0.1:0").await?;
        let address = free.local_addr()?.to_string();
        drop(free);
        let mut command = Command::new(agy_program());
        command
            .args(["mic-serve", "--addr", &address])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(unix)]
        command.process_group(0);
        let mut agy = command.spawn().context("agy did not start")?;
        for _ in 0..50 {
            if let Ok(sound) = TcpStream::connect(&address).await {
                return Ok(Self {
                    sound,
                    agy: Some(agy),
                });
            }
            if agy.try_wait()?.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let _ = agy.start_kill();
        Err(explain(&mut agy).await)
    }

    async fn problem(&mut self) -> anyhow::Error {
        match &mut self.agy {
            Some(agy) => {
                // It says why before it ends or waits for the next one
                tokio::time::sleep(Duration::from_millis(200)).await;
                let _ = agy.start_kill();
                explain(agy).await
            }
            None => anyhow!("The microphone was closed"),
        }
    }

    async fn close(mut self) {
        drop(self.sound);
        if let Some(agy) = &mut self.agy {
            // Without a listener it stops recording by itself
            tokio::time::sleep(Duration::from_millis(100)).await;
            let _ = agy.kill().await;
        }
    }
}

async fn explain(agy: &mut Child) -> anyhow::Error {
    let mut text = String::new();
    if let Some(stderr) = &mut agy.stderr {
        let read = stderr.read_to_string(&mut text);
        let _ = tokio::time::timeout(Duration::from_secs(1), read).await;
    }
    let text = text.trim();
    if text.is_empty() {
        anyhow!("agy found no microphone")
    } else {
        anyhow!("agy could not use the microphone:\n{text}")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use tokio::io::AsyncWriteExt;

    use super::*;

    /// Reads one request, and returns the method and the body.
    async fn request(stream: &mut TcpStream) -> (String, Value) {
        let mut all = Vec::new();
        loop {
            stream.read_buf(&mut all).await.unwrap();
            let text = String::from_utf8_lossy(&all).into_owned();
            let Some((head, _)) = text.split_once("\r\n\r\n") else {
                continue;
            };
            let length: usize = head
                .lines()
                .find_map(|l| l.strip_prefix("Content-Length: "))
                .and_then(|n| n.parse().ok())
                .unwrap();
            let body = &all[head.len() + 4..];
            if body.len() < length {
                continue;
            }
            let method = head.split(['/', ' ']).nth(3).unwrap().to_string();
            let json = body.iter().position(|b| *b == b'{').unwrap_or(0);
            return (method, serde_json::from_slice(&body[json..]).unwrap());
        }
    }

    fn message(value: &Value) -> Vec<u8> {
        let json = value.to_string();
        let mut out = vec![0u8];
        out.extend(u32::try_from(json.len()).unwrap().to_be_bytes());
        out.extend(json.as_bytes());
        out
    }

    #[tokio::test]
    async fn speech_becomes_text() {
        let dir = std::env::temp_dir().join(format!("xagy-voice-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let log = dir.join("server.log");
        let agy = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = agy.local_addr().unwrap().port();
        let line = format!("Language server listening on random port at {port} for HTTP\n");
        std::fs::write(&log, line).unwrap();
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        tokio::spawn(async move {
            let mut stream = None;
            loop {
                let (mut client, _) = agy.accept().await.unwrap();
                let (method, body) = request(&mut client).await;
                let ok = "HTTP/1.1 200 OK\r\n";
                if method == "StreamAudioTranscription" {
                    client
                        .write_all(format!("{ok}\r\n").as_bytes())
                        .await
                        .unwrap();
                    let ready = json!({ "ready": { "sessionId": "v1" } });
                    client.write_all(&message(&ready)).await.unwrap();
                    stream = Some(client);
                    continue;
                }
                let words = match method.as_str() {
                    "SendAudioChunk" => "hello",
                    _ => "hello world",
                };
                let text = json!({ "transcription": { "text": words } });
                let answers = stream.as_mut().unwrap();
                answers.write_all(&message(&text)).await.unwrap();
                if method == "EndAudioSession" {
                    let done = json!({ "complete": {} });
                    answers.write_all(&message(&done)).await.unwrap();
                }
                seen.lock().unwrap().push((method, body));
                let reply = format!("{ok}Content-Length: 2\r\n\r\n{{}}");
                client.write_all(reply.as_bytes()).await.unwrap();
            }
        });

        let recorder = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = recorder.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut out, _) = recorder.accept().await.unwrap();
            out.write_all(&[1u8; CHUNK * 2 + 10]).await.unwrap();
            std::future::pending::<()>().await;
        });

        let args = ["--log-file".to_string(), log.display().to_string()];
        let server = AgyApi::new("token".into(), &args, dir.clone(), 1);
        let (wanted, wanted_rx) = watch::channel(Wanted::Listen);
        let text = Mutex::new(String::new());
        let microphone = async {
            let sound = TcpStream::connect(address).await?;
            Ok(Microphone { sound, agy: None })
        };
        let report = |event| {
            if let Event::Text(t) = event {
                *text.lock().unwrap() = t;
                wanted.send_replace(Wanted::Finish);
            }
        };
        let limit = Duration::from_secs(10);
        let listening = listen(&server, "s", microphone, wanted_rx, report);
        tokio::time::timeout(limit, listening)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(*text.lock().unwrap(), "hello world");
        let calls = calls.lock().unwrap();
        let (first, sound) = &calls[0];
        assert_eq!(
            (first.as_str(), &sound["sequenceNumber"]),
            ("SendAudioChunk", &json!(0))
        );
        let (last, end) = calls.last().unwrap();
        assert_eq!(last, "EndAudioSession");
        assert_eq!(end["lastSequenceNumber"], json!(calls.len() - 2));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
