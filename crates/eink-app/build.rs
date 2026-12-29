//! Writes `update_config.rs` from the file named in `EINK_UPDATE_CONFIG`.
//! Without the file the program has no addresses and no keys and never asks.

use std::{env, fs, path::PathBuf};

#[path = "update_config.rs"]
mod update_config;

fn main() {
    println!("cargo:rerun-if-env-changed=EINK_UPDATE_CONFIG");
    println!("cargo:rerun-if-env-changed=EINK_PROBE");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=update_config.rs");
    let mut c = update_config::Built::default();
    if let Some(path) = env::var_os("EINK_UPDATE_CONFIG").filter(|p| !p.is_empty()) {
        let path = PathBuf::from(path);
        println!("cargo:rerun-if-changed={}", path.display());
        assert!(path.is_absolute(), "EINK_UPDATE_CONFIG must be an absolute path");
        match fs::read_to_string(&path) {
            Ok(text) => c = update_config::parse(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("cargo:warning={} is missing: this program never looks for updates", path.display()),
            Err(e) => panic!("{}: {e}", path.display()),
        }
        let probe = env::var("EINK_PROBE").is_ok_and(|v| v == "1");
        let real = env::var_os("CARGO_FEATURE_BETRIEB").is_some() && !probe;
        assert!(!real || !c.is_example(), "{} holds the throwaway example keys; EINK_PROBE=1 builds a trial that no frame may get", path.display());
    }
    // Readable in the finished program: packaging/image/pruefen.py compares it with the file.
    let list: Vec<String> = c.keys.iter().map(|k| k.iter().map(|b| format!("{b:02x}")).collect()).collect();
    let out = format!(
        "pub const APP: &str = {:?};\npub const COMPONENT: &str = {:?};\n\
         pub const UPDATES: &[&str] = &{:?};\npub const MIRRORS: &[&str] = &{:?};\n\
         pub static KEYS: &[[u8; 32]] = &{:?};\n\
         pub static KEY_LIST: &str = \"eink-root-keys:{};\";\n",
        c.app, c.component, c.updates, c.mirrors, c.keys, list.join(",")
    );
    let dir = env::var_os("OUT_DIR").expect("OUT_DIR");
    fs::write(PathBuf::from(dir).join("update_config.rs"), out).expect("write");
}
