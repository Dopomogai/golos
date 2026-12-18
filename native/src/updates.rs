// User-initiated, read-only check. Never run a downloaded binary or trust a URL from JSON.
use crate::state::Result;
fn version(input: &str) -> Option<([u32; 3], Option<u32>)> {
    let (base, alpha) = match input.trim_start_matches('v').split_once("-alpha.") {
        Some((b, n)) => (b, Some(n.parse().ok()?)),
        None => (input.trim_start_matches('v'), None),
    };
    let mut nums = base.split('.');
    let v = [
        nums.next()?.parse().ok()?,
        nums.next()?.parse().ok()?,
        nums.next()?.parse().ok()?,
    ];
    nums.next().is_none().then_some((v, alpha))
}
fn compare(current: &str, remote: &str) -> Result<(String, bool)> {
    let (here, pre) = version(current).ok_or("Версія Golos невідома")?;
    let (there, None) = version(remote).ok_or("Невідома версія релізу")? else {
        return Err("Очікується стабільний реліз".into());
    };
    let newer = there > here || (there == here && pre.is_some());
    let note = if newer {
        "Завантажте оновлення зі сторінки релізу й замініть застосунок після завершення Golos."
    } else {
        "Новішої стабільної версії немає."
    };
    Ok((
        format!("Встановлено {current}. Публічний реліз {remote}. {note}"),
        newer,
    ))
}
pub fn check() -> Result<(String, bool)> {
    let query = || -> reqwest::Result<serde_json::Value> {
        reqwest::blocking::Client::builder()
            .user_agent("Golos")
            .timeout(std::time::Duration::from_secs(10))
            .build()?
            .get("https://api.github.com/repos/Dopomogai/golos/releases/latest")
            .send()?
            .error_for_status()?
            .json()
    };
    let payload = query().map_err(|_| "Не вдалося перевірити реліз. Спробуйте пізніше.")?;
    compare(
        env!("CARGO_PKG_VERSION"),
        payload["tag_name"].as_str().unwrap_or_default(),
    )
}
#[test]
fn preview_never_downgrades() {
    assert!(!compare("0.4.0-alpha.4", "v0.3.3").unwrap().1);
    assert!(compare("0.4.0-alpha.4", "v0.4.0").unwrap().1);
    assert!(compare("0.4.0", "v0.10.0").unwrap().1);
    assert!(compare("0.4.0", "v0.4.1-alpha.1").is_err());
    assert!(compare("0.4.0", "unknown").is_err());
}
