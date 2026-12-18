use crate::state::*;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};
pub const MODEL: &str = "gemini-helium-low";
pub struct Link {
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<Value>,
    seq: u32,
    pub session: Session,
}
impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Link {
    pub fn open(prior: Session) -> Result<Self> {
        Self::connect(prior, "golos")
    }
    pub fn review(prompt: &str) -> Result<String> {
        Self::isolated("reviewer", prompt)
    }
    pub fn edit(prompt: &str) -> Result<String> {
        decode(&Self::isolated("editor", prompt)?)
    }
    fn isolated(agent: &str, prompt: &str) -> Result<String> {
        let mut link = Self::connect(Session::default(), agent)?;
        let (result, text) = link.rpc(
            "session/prompt",
            json!({"sessionId":link.session.id, "prompt":[{"type":"text","text":prompt}]}),
        )?;
        if result["stopReason"] != "end_turn" {
            return Err("Відбір не завершено".into());
        }
        Ok(text)
    }
    fn connect(prior: Session, agent: &str) -> Result<Self> {
        let (folder, rules) = match agent {
            "editor" => ("Editor", include_str!("editor.md")),
            "reviewer" => ("Review", include_str!("reviewer.md")),
            _ => ("Keyboard", include_str!("keyboard.md")),
        };
        let dir = root().join(folder);
        let profiles = dir.join(".agents/agents");
        private_dir(&profiles)?;
        fs::write(profiles.join(format!("{agent}.md")), rules)
            .map_err(|_| "Не вдалося записати правила")?;
        let bin = crate::find_bin("agy", "GOLOS_AGY")
            .ok_or("Потрібен Antigravity CLI. Відкрийте Підключення.")?;
        let mut child = Command::new(bin)
            .args([
                "acp",
                "--include-default-customizations=false",
                "--disable-telemetry",
                "--sandbox",
                "--agent",
                agent,
            ])
            .current_dir(&dir)
            .env_remove("OPENAI_API_KEY")
            .env_remove("OPENROUTER_API_KEY")
            .env_remove("GEMINI_API_KEY")
            .env_remove("GOOGLE_API_KEY")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| "Не вдалося запустити agy")?;
        let stdin = child.stdin.take().unwrap();
        let mut reader = BufReader::new(child.stdout.take().unwrap());
        let (tx, rx) = mpsc::sync_channel(32);
        thread::spawn(move || loop {
            let mut line = String::new();
            if (&mut reader)
                .take(1024 * 1024)
                .read_line(&mut line)
                .is_err()
                || !line.ends_with('\n')
            {
                break;
            }
            let Ok(frame) = serde_json::from_str(&line) else {
                break;
            };
            if tx.send(frame).is_err() {
                break;
            }
        });
        let mut l = Self {
            child,
            stdin,
            rx,
            seq: 0,
            session: prior,
        };
        let (r, _) = l.rpc(
            "initialize",
            json!({"protocolVersion":1,"clientCapabilities":{}}),
        )?;
        if agent == "golos" && r["agentCapabilities"]["promptCapabilities"]["audio"] != true {
            return Err("Ця версія agy не підтримує аудіо. Оновіть CLI.".into());
        }
        let data = if l.session.id.is_empty() {
            l.rpc("session/new", json!({"cwd":dir,"mcpServers":[]}))?.0
        } else {
            l.rpc(
                "session/resume",
                json!({"cwd":dir,"sessionId":l.session.id,"mcpServers":[]}),
            )
            .map_err(|_| "Тред недоступний. Почніть новий контекст або перевірте вхід.")?
            .0
        };
        if let Some(id) = data["sessionId"].as_str() {
            l.session.id = id.to_owned()
        }
        if l.session.id.is_empty()
            || !data["models"]["availableModels"]
                .as_array()
                .is_some_and(|arr| arr.iter().any(|m| m["modelId"] == MODEL))
        {
            return Err("Helium Low недоступна у вашому акаунті".into());
        }
        l.rpc(
            "session/set_model",
            json!({"sessionId":l.session.id,"modelId":MODEL}),
        )?;
        Ok(l)
    }
    fn rpc(&mut self, method: &str, params: Value) -> Result<(Value, String)> {
        self.seq += 1;
        let msg = json!({"jsonrpc":"2.0","id":self.seq,"method":method,"params":params});
        writeln!(self.stdin, "{msg}")
            .and_then(|_| self.stdin.flush())
            .map_err(|_| "Канал agy закрито")?;
        let mut text = String::new();
        let deadline = std::time::Instant::now()
            + Duration::from_secs(if method == "session/prompt" { 50 } else { 14 });
        loop {
            let f = self
                .rx
                .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
                .map_err(|_| "Немає відповіді Antigravity")?;
            if f.get("method").is_some() {
                if f.get("id").is_some() {
                    return Err("Заблоковано запит дозволів ACP".into());
                }
                let update = &f["params"]["update"];
                match update["sessionUpdate"].as_str() {
                    Some("tool_call" | "tool_call_update") => {
                        return Err("Інструменти вимкнені".into())
                    }
                    Some("usage_update") => {
                        self.session.used = update["used"].as_u64();
                        self.session.size = update["size"].as_u64();
                    }
                    Some("agent_message_chunk") if method == "session/prompt" => {
                        if f["params"]["sessionId"] != self.session.id
                            || update["content"]["type"] != "text"
                        {
                            return Err("Некоректна відповідь ACP".into());
                        }
                        text.push_str(update["content"]["text"].as_str().unwrap_or(""));
                        if text.len() > 131072 {
                            return Err("Відповідь завелика".into());
                        }
                    }
                    _ => {}
                }
            } else {
                if f["id"] != self.seq || f.get("error").is_some() {
                    return Err("Помилка Antigravity. Перевірте вхід, модель та ліміт.".into());
                }
                return Ok((f["result"].clone(), text));
            }
        }
    }
    pub fn transcribe(&mut self, parts: Value) -> Result<String> {
        let start = std::time::Instant::now();
        let (r, t) = self.rpc(
            "session/prompt",
            json!({"sessionId":self.session.id,"prompt":parts}),
        )?;
        if r["stopReason"] != "end_turn" {
            return Err("Запис оброблено не повністю".into());
        }
        self.session.turns += 1;
        self.session.slow = if start.elapsed().as_secs_f64() > 4. {
            self.session.slow.saturating_add(1)
        } else {
            0
        };
        decode(&t)
    }
}
pub fn decode(t: &str) -> Result<String> {
    let v: Value = serde_json::from_str(t).map_err(|_| "Очікувався JSON з транскрипцією")?;
    if v.as_object().is_none_or(|o| o.len() != 1) {
        return Err("Зайві дані у відповіді".into());
    }
    plain(v["text"].as_str().unwrap_or(""))
}
pub fn plain(t: &str) -> Result<String> {
    if t.trim().is_empty() {
        return Err("Не вдалося розчути фразу".into());
    }
    if t.len() > 131072 || t.chars().any(|c| c.is_control() && c != '\n') {
        return Err("Неприпустимі символи у відповіді".into());
    }
    Ok(t.trim().to_string())
}
#[test]
fn no_extra_actions() {
    assert!(decode(r#"{"text":"x","tool":"y"}"#).is_err());
    assert!(plain("a\tb").is_err());
    assert_eq!(decode(r#"{"text":"Як?"}"#).unwrap(), "Як?");
}
