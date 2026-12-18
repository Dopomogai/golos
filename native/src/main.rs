mod acp;
mod audio;
mod provider;
mod state;
use state::*;
use std::path::PathBuf;
fn find_bin(name: &str, key: &str) -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    std::env::var_os(key)
        .map(PathBuf::from)
        .into_iter()
        .chain([
            root().join("Tools").join(name),
            home.join(".local/bin").join(name),
            PathBuf::from("/opt/homebrew/bin").join(name),
            PathBuf::from("/usr/local/bin").join(name),
        ])
        .find(|p| p.is_absolute() && p.is_file())
}
fn sample(name: String) -> Result<()> {
    let mut c = Config {
        provider: name,
        ..Default::default()
    };
    if c.provider == "local" {
        c.model = provider::local_models()
            .into_iter()
            .find(|v| v.ends_with("ggml-base.bin"))
            .ok_or("Виберіть модель")?
    }
    let mut link = None;
    let job = provider::Job {
        config: c,
        prior: Session::default(),
        recent: vec![],
        ctx: serde_json::Value::Null,
        image: None,
        wav: include_bytes!("../../samples/quickfox.wav").to_vec(),
    };
    let text = job.perform(&mut link)?;
    println!("{text}");
    if !text.to_lowercase().contains("quick brown fox") {
        return Err("Sample mismatch".into());
    }
    Ok(())
}
fn main() {
    if let Some(name) = std::env::args().nth(1) {
        if name == "models" {
            println!("{:?}", provider::models().map(|m| m.len()));
            return;
        }
        if let Err(e) = sample(name) {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}
