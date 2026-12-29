// For the build script of eink-core (`#[path]`).
// The release number comes from outside in EINK_VERSION; `release.sh`,
// `package.sh` and `bau.py` take it from the file `rust/VERSION`. Without it the
// program carries the number of Cargo.toml, a development build that is older
// than every release.

pub fn emit() {
    println!("cargo:rerun-if-env-changed=EINK_VERSION");
    let own = std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION");
    let given = std::env::var("EINK_VERSION").unwrap_or_default();
    let version = if given.is_empty() { own } else { given };
    assert!(usable(&version), "EINK_VERSION={version} is not a version like 2.0.0-rc.1 or 2.0.0");
    println!("cargo:rustc-env=EINK_VERSION={version}");
}

/// The numbers mysvc can order: `x.y.z`, optionally with dev, alpha, beta or rc.
fn usable(v: &str) -> bool {
    let number = |s: &str| !s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    let (core, stage) = v.split_once('-').map_or((v, None), |(c, s)| (c, Some(s)));
    let core_ok = core.split('.').count() == 3 && core.split('.').all(number);
    let stage_ok = stage.is_none_or(|s| {
        ["dev", "alpha", "beta", "rc"].iter().find_map(|n| s.strip_prefix(n)).is_some_and(|r| r.is_empty() || number(r.strip_prefix('.').unwrap_or(r)))
    });
    v.len() <= 32 && core_ok && stage_ok
}
