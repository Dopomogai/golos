use base64::{engine::general_purpose::STANDARD, Engine};
use std::{fs, path::PathBuf};
fn main() {
    println!("cargo:rustc-check-cfg=cfg(resident_whisper)");
    println!("cargo:rerun-if-changed=src/recognizer.c");
    let whisper = std::path::Path::new("/opt/homebrew/opt/whisper-cpp");
    let ggml = "/opt/homebrew/opt/ggml/include";
    if whisper.join("lib/libwhisper.1.9.6.dylib").exists()
        && std::path::Path::new(ggml).join("ggml-backend.h").exists()
    {
        let obj = PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("recognizer.o");
        assert!(std::process::Command::new("/usr/bin/clang")
            .args(["-O2", "-c", "src/recognizer.c", "-I"])
            .arg(whisper.join("include"))
            .args(["-I", ggml, "-o"])
            .arg(&obj)
            .status()
            .unwrap()
            .success());
        println!("cargo:rustc-link-arg={}", obj.display());
        println!("cargo:rustc-cfg=resident_whisper");
    }
    println!("cargo:rerun-if-changed=ui");
    let mut page = fs::read_to_string("ui/index.html").unwrap();
    for name in ["wordmark-on-dark.svg", "golos.svg", "product.svg"] {
        let data = fs::read(format!("ui/{name}")).unwrap();
        assert!(page.contains(name), "missing {name}");
        page = page.replace(
            name,
            &format!("data:image/svg+xml;base64,{}", STANDARD.encode(data)),
        );
    }
    fs::write(
        PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("index.html"),
        page,
    )
    .unwrap();
}
