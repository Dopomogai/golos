//! One utterance, one fresh Antigravity ACP session. No API key or audio files.
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, BufRead, BufReader, Read, Write},
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

type Result<T> = std::result::Result<T, &'static str>;
const MODEL: &str = "gemini-helium-low";
const MAX_WAV: u64 = 16_000 * 2 * 300 + 44;
const MAX_LINE: u64 = 1024 * 1024;

struct Acp<R, W> {
    input: R,
    output: W,
    text: String,
}

impl<R: BufRead, W: Write> Acp<R, W> {
    fn request(&mut self, id: u32, method: &str, params: Value) -> Result<Value> {
        let msg = json!({"jsonrpc":"2.0","id":id,"method":method,"params":params});
        writeln!(self.output, "{msg}")
            .and_then(|_| self.output.flush())
            .map_err(|_| "ACP write failed")?;
        loop {
            let mut line = String::new();
            (&mut self.input)
                .take(MAX_LINE)
                .read_line(&mut line)
                .map_err(|_| "ACP read failed")?;
            if !line.ends_with('\n') {
                return Err("ACP disconnected or message too large");
            }
            let frame: Value = serde_json::from_str(&line).map_err(|_| "Invalid ACP message")?;
            if frame.get("method").is_some() {
                let update = &frame["params"]["update"];
                match update["sessionUpdate"].as_str() {
                    Some("tool_call" | "tool_call_update") => return Err("Unexpected tool use"),
                    Some("agent_message_chunk") if method == "session/prompt" => {
                        let part = &update["content"];
                        if part["type"] != "text" {
                            return Err("Non-text result");
                        }
                        self.text
                            .push_str(part["text"].as_str().ok_or("Missing result")?);
                        if self.text.len() > 128 * 1024 {
                            return Err("Result too large");
                        }
                    }
                    _ => {}
                }
                // No permission, filesystem, terminal or other client requests.
                if frame.get("id").is_some() {
                    return Err("Unexpected ACP request");
                }
                continue;
            }
            if frame["id"] != id || frame.get("error").is_some() {
                return Err("Antigravity request failed. Check agy login, quota and model access.");
            }
            return frame.get("result").cloned().ok_or("Missing ACP result");
        }
    }

    fn transcribe(
        &mut self,
        cwd: &std::path::Path,
        parts: mpsc::Receiver<Value>,
    ) -> Result<String> {
        let hello = self.request(
            1,
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":{}}),
        )?;
        if hello["agentCapabilities"]["promptCapabilities"]["audio"] != true {
            return Err("This agy build cannot accept audio. Use Antigravity CLI 1.6.0 or newer.");
        }
        let session = self.request(2, "session/new", json!({"cwd":cwd,"mcpServers":[]}))?;
        let sid = session["sessionId"].as_str().ok_or("No ACP session")?;
        if !session["models"]["availableModels"]
            .as_array()
            .is_some_and(|ms| ms.iter().any(|m| m["modelId"] == MODEL))
        {
            return Err("Gemini Helium Low unavailable");
        }
        self.request(
            3,
            "session/set_model",
            json!({"sessionId":sid,"modelId":MODEL}),
        )?;
        let parts = parts.recv().map_err(|_| "Cancelled")?;
        let result = self.request(4, "session/prompt", json!({"sessionId":sid,"prompt":parts}))?;
        if result["stopReason"] != "end_turn" {
            return Err("Incomplete dictation");
        }
        parse_text(&self.text)
    }
}

fn parse_text(raw: &str) -> Result<String> {
    let v: Value = serde_json::from_str(raw).map_err(|_| "Expected JSON dictation")?;
    let text = v["text"].as_str().ok_or("Missing dictation text")?;
    if v.as_object().is_none_or(|o| o.len() != 1)
        || text.chars().any(|c| c.is_control() && c != '\n')
    {
        return Err("Invalid dictation text");
    }
    Ok(text.trim().to_owned())
}

// stdin is one UTF-8 JSON line of hints followed by the binary WAV.
fn prompt(mut source: impl BufRead) -> Result<Value> {
    let mut hints = String::new();
    (&mut source)
        .take(MAX_LINE)
        .read_line(&mut hints)
        .map_err(|_| "Cannot read context")?;
    if !hints.ends_with('\n') {
        return Err("Context too large");
    }
    let mut data: Value = serde_json::from_str(&hints).map_err(|_| "Invalid context")?;
    let mut wav = Vec::new();
    source
        .take(MAX_WAV + 1)
        .read_to_end(&mut wav)
        .map_err(|_| "Cannot read WAV")?;
    if wav.len() as u64 > MAX_WAV
        || wav.len() <= 44
        || &wav[..4] != b"RIFF"
        || &wav[8..12] != b"WAVE"
    {
        return Err("Expected a 16 kHz mono WAV of up to five minutes");
    }
    let mut parts = Vec::new();
    if let Some(image) = data.as_object_mut().and_then(|o| o.remove("window_jpeg")) {
        if !image.is_string() {
            return Err("Invalid image");
        }
        parts.push(json!({"type":"image","mimeType":"image/jpeg","data":image}));
    }
    parts.push(json!({"type":"text","text":format!("Transcribe the attached audio as JSON with only a text field. Reference data: {data}")}));
    parts.push(json!({"type":"audio","mimeType":"audio/wav","data":STANDARD.encode(wav)}));
    Ok(Value::Array(parts))
}

fn run() -> Result<String> {
    let (send_audio, parts) = mpsc::channel();
    let dir = tempfile::tempdir().map_err(|_| "Cannot create workspace")?;
    let cwd = dir.path().canonicalize().map_err(|_| "Invalid workspace")?;
    let profiles = cwd.join(".agents/agents");
    fs::create_dir_all(&profiles)
        .and_then(|_| fs::write(profiles.join("golos.md"), include_str!("keyboard.md")))
        .map_err(|_| "Cannot set up keyboard")?;
    let mut child = Command::new(env::var_os("GOLOS_AGY").unwrap_or_else(|| "agy".into()))
        .args([
            "acp",
            "--include-default-customizations=false",
            "--disable-telemetry",
            "--sandbox",
            "--agent",
            "golos",
        ])
        .current_dir(&cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| "Cannot launch Antigravity CLI")?;
    let mut client = Acp {
        input: BufReader::new(child.stdout.take().unwrap()),
        output: child.stdin.take().unwrap(),
        text: String::new(),
    };
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let _ = tx.send(client.transcribe(&cwd, parts));
    });
    // Opening the session overlaps recording. EOF before a complete request
    // (Esc, sleep, accidental tap) closes the CLI without a prompt.
    let result = prompt(io::stdin().lock()).and_then(|audio| {
        let _ = send_audio.send(audio);
        rx.recv_timeout(Duration::from_secs(45))
            .unwrap_or(Err("Antigravity timed out"))
    });
    // Closing stdin normally stops agy. Bound cleanup even on a hung turn.
    for _ in 0..20 {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return result;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    result
}

fn main() {
    match run() {
        Ok(text) => print!("{text}"),
        Err(reason) => {
            eprintln!("{reason}");
            std::process::exit(1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{io::Cursor, path::Path};

    fn exchange(events: Vec<Value>) -> (Result<String>, Vec<Value>) {
        let mut bytes = Vec::new();
        for frame in events {
            writeln!(&mut bytes, "{frame}").unwrap();
        }
        let mut client = Acp {
            input: Cursor::new(bytes),
            output: Vec::new(),
            text: String::new(),
        };
        let (tx, rx) = mpsc::channel();
        tx.send(json!([{"type":"audio"}])).unwrap();
        let result = client.transcribe(Path::new("/demo"), rx);
        let messages = String::from_utf8(client.output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        (result, messages)
    }

    fn handshake() -> Vec<Value> {
        vec![
            json!({"id":1,"result":{"agentCapabilities":{"promptCapabilities":{"audio":true}}}}),
            json!({"id":2,"result":{"sessionId":"one","models":{"availableModels":[{"modelId":MODEL}]}}}),
            json!({"id":3,"result":{}}),
        ]
    }

    #[test]
    fn single_prompt_no_reasoning_in_insert() {
        let mut events = handshake();
        for (kind, chunk) in [
            ("agent_thought_chunk", "ignore"),
            ("agent_message_chunk", r#"{"text":"Як "#),
            ("agent_message_chunk", r#"Golos?"}"#),
        ] {
            events.push(json!({"method":"session/update","params":{"update":{"sessionUpdate":kind,"content":{"type":"text","text":chunk}}}}));
        }
        events.push(json!({"id":4,"result":{"stopReason":"end_turn"}}));
        let (out, calls) = exchange(events);
        assert_eq!(out.unwrap(), "Як Golos?");
        assert_eq!(calls.len(), 4);
        assert_eq!(calls[2]["params"]["modelId"], "gemini-helium-low");
        assert_eq!(calls[3]["method"], "session/prompt");
    }

    #[test]
    fn no_upload_without_audio_capability_or_model() {
        let mut events = handshake();
        events[0]["result"]["agentCapabilities"]["promptCapabilities"]["audio"] = json!(false);
        let (out, calls) = exchange(events);
        assert!(out.is_err());
        assert_eq!(calls.len(), 1);
        let mut events = handshake();
        events[1]["result"]["models"]["availableModels"] = json!([]);
        let (out, calls) = exchange(events);
        assert!(out.is_err());
        assert_eq!(calls.len(), 2);
    }

    #[test]
    fn rejects_tools_permissions_errors_and_partial_turns() {
        for frame in [
            json!({"method":"session/request_permission","id":19}),
            json!({"method":"session/update","params":{"update":{"sessionUpdate":"tool_call"}}}),
            json!({"id":4,"error":{"message":"private"}}),
            json!({"id":4,"result":{"stopReason":"cancelled"}}),
        ] {
            let mut events = handshake();
            events.push(frame);
            let (out, calls) = exchange(events);
            assert!(!out.unwrap_err().contains("private"));
            assert_eq!(calls.len(), 4);
        }
    }

    #[test]
    fn only_json_text_and_no_control_keys() {
        for bad in [
            "answer",
            r#"{"text":null}"#,
            r#"{"text":"x","tool":1}"#,
            r#"{"text":"x\u001b"}"#,
        ] {
            assert!(parse_text(bad).is_err());
        }
        assert_eq!(parse_text(r#"{"text":""}"#).unwrap(), "");
        assert_eq!(parse_text(r#"{"text":"один\nдва"}"#).unwrap(), "один\nдва");
    }

    #[test]
    fn wav_and_image_are_distinct_from_instructions() {
        let mut data = b"{\"window_jpeg\":\"YWJj\",\"terms\":[\"Golos\"]}\n".to_vec();
        data.extend_from_slice(include_bytes!("../../samples/quickfox.wav"));
        let parts = prompt(Cursor::new(data)).unwrap();
        assert_eq!(parts[0]["mimeType"], "image/jpeg");
        assert!(!parts[1]["text"].as_str().unwrap().contains("YWJj"));
        assert_eq!(parts[2]["mimeType"], "audio/wav");
        assert!(prompt(Cursor::new(b"{}\ninvalid")).is_err());
        assert!(prompt(Cursor::new(b"")).is_err());
    }
}
