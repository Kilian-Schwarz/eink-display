// The file with addresses and root keys: `name = value` lines, `#` for
// comments, see `packaging/release/update.conf.example`. Used by `build.rs` and
// by `tests/update_config.rs`.

/// Public throwaway keys of the example files. Never in a program for a frame.
/// `packaging/release/example-keys.sh` has them too.
const EXAMPLE_KEYS: [&str; 2] = [
    "98b740e2648cfac0da97afc362b6b3ebbf680781a77d5226a9a8532f0cfb199c",
    "a240995e434f72351734b326286434af502110e9ea5718d9ce242e9c559b51e1",
];

#[derive(Debug, Default, PartialEq)]
pub struct Built {
    pub app: String,
    pub component: String,
    pub updates: Vec<String>,
    /// May be empty.
    pub mirrors: Vec<String>,
    /// Public root keys, 2 to 8 different ones.
    pub keys: Vec<[u8; 32]>,
}

impl Built {
    pub fn is_example(&self) -> bool {
        let host = |a: &String| a.ends_with(".example.com") || a.ends_with(".example.net");
        self.updates.iter().chain(&self.mirrors).any(host) || EXAMPLE_KEYS.iter().any(|k| key(k).is_some_and(|k| self.keys.contains(&k)))
    }
}

pub fn parse(text: &str) -> Result<Built, String> {
    let mut c = Built::default();
    for (at, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        put(&mut c, line).map_err(|e| format!("line {}: {e}", at + 1))?;
    }
    if c.app.is_empty() || c.component.is_empty() {
        return Err("app and component are required".into());
    }
    if c.updates.is_empty() {
        return Err("at least one update address is required".into());
    }
    if !(2..=8).contains(&c.keys.len()) {
        return Err(format!("2 to 8 root keys are required, found {}", c.keys.len()));
    }
    Ok(c)
}

fn put(c: &mut Built, line: &str) -> Result<(), String> {
    let (name, value) = line.split_once('=').ok_or("expected `name = value`")?;
    let (name, value) = (name.trim(), value.trim());
    if !value.bytes().all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\') {
        return Err(format!("unusable value for {name}"));
    }
    // An empty mirror means none.
    if value.is_empty() && name != "mirror" {
        return Err(format!("{name} is empty"));
    }
    match name {
        "app" => c.app = value.into(),
        "component" => c.component = value.into(),
        "update" => c.updates.push(address(value)?),
        "mirror" if value.is_empty() => {}
        "mirror" => c.mirrors.push(address(value)?),
        "key" => {
            let k = key(value).ok_or("a key has 64 hex digits")?;
            if k == [0; 32] {
                return Err("this key is the placeholder".into());
            }
            if c.keys.contains(&k) {
                return Err("this key is there twice".into());
            }
            c.keys.push(k);
        }
        other => return Err(format!("unknown setting {other}")),
    }
    Ok(())
}

fn address(v: &str) -> Result<String, String> {
    if v.starts_with("https://") && v.len() > 8 && !v.ends_with('/') { Ok(v.into()) } else { Err("addresses are https without a trailing slash".into()) }
}

fn key(hex: &str) -> Option<[u8; 32]> {
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..32).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
    bytes?.try_into().ok()
}
