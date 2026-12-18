use base64::{engine::general_purpose::STANDARD, Engine};
use std::{fs, path::PathBuf};
fn main() {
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
