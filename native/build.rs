use base64::{engine::general_purpose::STANDARD, Engine};
use std::{fs, path::PathBuf};
fn main() {
    println!("cargo:rerun-if-changed=ui");
    let mut page = fs::read_to_string("ui/index.html").unwrap();
    let mut embed = |name: &str, kind: &str| {
        let data = fs::read(format!("ui/{name}")).unwrap();
        assert!(page.contains(name), "missing {name}");
        page = page.replace(
            name,
            &format!("data:{kind};base64,{}", STANDARD.encode(data)),
        );
    };
    embed("golos.svg", "image/svg+xml");
    for name in [
        "outfit-latin",
        "ibm-plex-sans-latin",
        "ibm-plex-sans-cyrillic",
        "ibm-plex-mono-400-latin",
    ] {
        embed(&format!("fonts/{name}-v1.woff2"), "font/woff2");
    }
    fs::write(
        PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("index.html"),
        page,
    )
    .unwrap();
}
