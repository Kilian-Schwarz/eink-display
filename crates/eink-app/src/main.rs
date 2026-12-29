use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use eink_app::cases::{self, Case, Paths};
use eink_app::client::{self, Client};
use eink_app::panel;
use eink_app::serve::{self, Options, Output};
use eink_core::settings::DISPLAY_7IN5_V2;
use eink_core::{PanelMode, Store};

const HELP: &str = "eink, the program for Paper Pictures

eink serve [--data FOLDER] [--port 5000] [--panel auto|none|png:FOLDER]
eink client                       fetch pictures from EINK_SERVER_URL and show them
eink render --design FILE | --template NAME | --photo FILE | --screen FILE
            --at 2027-03-28T09:00[Europe/Berlin] [--no-clock] [--quiet]
            [--sources FOLDER] [--media FOLDER] [--mode mono|gray4|color6]
            [--boxes FILE] -o FILE.png
eink render --cases FOLDER -o FOLDER
eink panel detect                 detect the connected display
eink check [--data FOLDER]        check the data folder without changing it
eink optimize [--data FOLDER] [--apply]
                                  pack photos smaller, without --apply only
                                  show; stop the service first
eink healthcheck [--port 5000]    is the service answering?
eink update                       look for a new version and put it in place,
                                  without restarting; runs by itself at night
eink --version

Environment (selection):
EINK_DATA_DIR, PORT, EINK_PANEL   like the options above
EINK_OLD_PORT=0                   no redirect from the old address :5000
                                  (only exists when the service runs on 80)
EINK_LOG=debug|warn               more or less logging
";

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_default().trim().to_string()
}

/// `--name wert` und Schalter; `-o` steht für `--out`.
struct Args(HashMap<String, String>);

impl Args {
    fn parse(args: &[String], switches: &[&str], known: &[&str]) -> Result<Self, String> {
        let mut map = HashMap::new();
        let mut it = args.iter();
        while let Some(a) = it.next() {
            let name = if a == "-o" { "out" } else { a.strip_prefix("--").unwrap_or("") };
            if switches.contains(&name) {
                map.insert(name.into(), String::new());
            } else if known.contains(&name) {
                let v = it.next().ok_or(format!("{a}: value missing"))?;
                map.insert(name.into(), v.clone());
            } else {
                return Err(format!("{a} is unknown, see eink --help"));
            }
        }
        Ok(Args(map))
    }
    fn get(&self, name: &str) -> Option<&str> {
        self.0.get(name).map(String::as_str)
    }
    fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }
}

fn data(a: &Args) -> PathBuf {
    let set = a.get("data").map(String::from).filter(|s| !s.is_empty());
    set.or(Some(env("EINK_DATA_DIR")).filter(|s| !s.is_empty())).unwrap_or("data".into()).into()
}

fn port(a: &Args) -> Result<u16, String> {
    let set = a.get("port").map(String::from).unwrap_or(env("PORT"));
    if set.is_empty() { Ok(5000) } else { set.parse().map_err(|_| format!("port \"{set}\" is not valid")) }
}

fn run_serve(args: &[String]) -> Result<(), String> {
    let a = Args::parse(args, &[], &["data", "port", "panel"])?;
    let output = Output::parse(&a.get("panel").map(String::from).unwrap_or(env("EINK_PANEL")))?;
    serve::run(Options { data: data(&a), port: port(&a)?, output })
}

fn run_render(args: &[String]) -> Result<(), String> {
    let a = Args::parse(
        args,
        &["no-clock", "quiet"],
        &["design", "template", "photo", "screen", "at", "sources", "media", "mode", "boxes", "cases", "templates", "out"],
    )?;
    let out = a.get("out").ok_or("-o is missing")?;
    let templates = a.get("templates").map_or_else(
        || PathBuf::from("crates/eink-web/assets/templates"),
        PathBuf::from,
    );
    if let Some(dir) = a.get("cases") {
        let (n, problems) = cases::run_all(Path::new(dir), &templates, Path::new(out))?;
        println!("{n} cases to {out}");
        return if problems.is_empty() { Ok(()) } else { Err(problems.join("\n")) };
    }
    let read = |f: &str| std::fs::read(f).map_err(|e| format!("{f}: {e}"));
    let json = |f: &str| serde_json::from_slice(&read(f)?).map_err(|e| format!("{f}: {e}"));
    let mut media = vec![PathBuf::from(a.get("media").unwrap_or("."))];
    let mut case = Case {
        design: a.get("design").map(json).transpose()?,
        template: a.get("template").map(String::from),
        clock_ok: Some(!a.has("no-clock")),
        quiet: a.has("quiet"),
        ..Case::default()
    };
    if let Some(f) = a.get("photo") {
        let f = Path::new(f);
        case.photo = f.file_name().map(|n| n.to_string_lossy().into_owned());
        media.push(f.parent().unwrap_or(Path::new(".")).into());
    }
    if let Some(f) = a.get("screen") {
        case.screen = Some(serde_json::from_slice(&read(f)?).map_err(|e| format!("{f}: {e}"))?);
    }
    case.at = Some(match a.get("at") {
        Some(t) => t.parse().map_err(|e| format!("--at: {e}"))?,
        None => jiff::Timestamp::now().to_zoned(eink_app::timezone("")),
    });
    let mode: PanelMode = serde_json::from_value(a.get("mode").unwrap_or("mono").into())
        .map_err(|_| "--mode: mono, gray4 or color6")?;
    let paths = Paths {
        sources: a.get("sources").unwrap_or("quellen-fehlen").into(),
        media,
        templates,
        base: ".".into(),
    };
    let r = case.render(&[mode], &paths)?.remove(0);
    if let Some(f) = a.get("boxes") {
        std::fs::write(f, serde_json::to_vec_pretty(&r.boxes).unwrap_or_default()).map_err(|e| format!("{f}: {e}"))?;
    }
    std::fs::write(out, cases::png(&r.frame)).map_err(|e| format!("{out}: {e}"))?;
    println!("{}", r.frame.hash());
    Ok(())
}

/// Öffnet eine Kopie, denn schon das Öffnen legt Ordner an.
fn run_check(args: &[String]) -> Result<(), String> {
    let a = Args::parse(args, &[], &["data"])?;
    let dir = data(&a);
    if !dir.is_dir() {
        return Err(format!("{} does not exist", dir.display()));
    }
    let temp = std::env::temp_dir().join(format!("eink-check-{}", std::process::id()));
    let result = (|| -> Result<(), String> {
        copy_json(&dir, &temp).map_err(|e| e.to_string())?;
        let store = Store::open(&temp).map_err(|e| format!("{e:?}"))?;
        let images = std::fs::read_dir(dir.join("uploaded_images"))
            .map(|d| d.flatten().filter(|e| e.path().is_file()).count())
            .unwrap_or(0);
        let s = store.settings();
        println!("Designs: {}", store.designs().len());
        println!("Active design: {}", store.active_id().unwrap_or("none".into()));
        println!("Pictures: {images}");
        println!("Display according to the settings: {}", s.display_type);
        println!("Refresh every {} s {}", s.refresh_interval, s.refresh_cron);
        println!("Password set: {}", if store.auth_hash().is_some() { "yes" } else { "no" });
        if !store.problems().is_empty() {
            return Err(store.problems().iter().map(|p| p.en.as_str()).collect::<Vec<_>>().join("\n"));
        }
        println!("Everything is readable.");
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&temp);
    result
}

fn run_optimize(args: &[String]) -> Result<(), String> {
    use eink_core::ports::{OptimizeResult, OptimizeState};
    let a = Args::parse(args, &["apply"], &["data", "port"])?;
    let dir = data(&a);
    if !dir.is_dir() {
        return Err(format!("{} does not exist", dir.display()));
    }
    // Zwei Programme auf einem Datenordner überschreiben sich gegenseitig.
    if a.has("apply") && serve::health(port(&a)?).is_ok() {
        return Err("The service is still running, please stop it first.".into());
    }
    let store = Store::open(&dir).map_err(|e| format!("{e:?}"))?;
    let state = OptimizeState { apply: a.has("apply"), ..Default::default() };
    let end = eink_app::upkeep::run(&store, state, |s| {
        if let Some(i) = s.items.last() {
            let what = match i.result {
                OptimizeResult::Smaller => "smaller",
                OptimizeResult::Kept => "kept",
                OptimizeResult::Differs => "kept, would look different",
                OptimizeResult::Failed => "unreadable or not replaced",
            };
            println!("{:>6} KB -> {:>6} KB  {what}  {}", i.before >> 10, i.after >> 10, i.name);
        }
        true
    });
    let sum = |f: fn(&eink_core::ports::OptimizeItem) -> u64| end.items.iter().map(f).sum::<u64>() >> 10;
    println!("total {} KB -> {} KB{}", sum(|i| i.before), sum(|i| i.after), if end.apply { "" } else { " (checked only)" });
    Ok(())
}

fn copy_json(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to.join("designs"))?;
    for sub in ["", "designs"] {
        let Ok(files) = std::fs::read_dir(from.join(sub)) else { continue };
        for f in files.flatten() {
            if f.path().is_file() && f.path().extension().is_some_and(|x| x == "json") {
                std::fs::copy(f.path(), to.join(sub).join(f.file_name()))?;
            }
        }
    }
    Ok(())
}

/// Auch für `eink-rescue`: Ende 0, wenn es nichts Neues gibt.
fn run_update(args: &[String]) -> Result<(), String> {
    let a = Args::parse(args, &[], &["data"])?;
    // Nur lesen; der Dienst arbeitet vielleicht gerade auf dem Ordner.
    let prefs = std::fs::read(data(&a).join("eink.json")).ok();
    let prefs: eink_core::Prefs = prefs.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    match eink_app::update::once(prefs.update_channel)? {
        Some(v) => println!("Version {v} is ready and starts with the next restart of the service."),
        None => println!("Nothing new."),
    }
    Ok(())
}

fn run_healthcheck(args: &[String]) -> Result<(), String> {
    serve::health(port(&Args::parse(args, &[], &["port"])?)?)
}

#[cfg(target_os = "linux")]
fn run_panel(args: &[String]) -> Result<(), String> {
    match args.first().map(String::as_str) {
        Some("detect") => {
            let mut t = eink_panel::LinuxTransport::open().map_err(|e| e.to_string())?;
            print!("{}", eink_app::detect::report(&mut t)?);
            Ok(())
        }
        _ => Err("eink panel detect".into()),
    }
}

#[cfg(not(target_os = "linux"))]
fn run_panel(_: &[String]) -> Result<(), String> {
    Err("A real display only works on Linux.".into())
}

/// Typ aus `EINK_DISPLAY_TYPE` oder dem alten Treibernamen.
fn client_type() -> &'static str {
    let (kind, driver) = (env("EINK_DISPLAY_TYPE"), env("EINK_DISPLAY_DRIVER"));
    let all = &eink_core::DisplayProfile::ALL;
    all.iter()
        .find(|p| p.kind == kind || p.driver == driver)
        .map_or(DISPLAY_7IN5_V2, |p| p.kind)
}

fn run_client(args: &[String]) -> Result<(), String> {
    Args::parse(args, &[], &[])?;
    let server = Some(env("EINK_SERVER_URL")).filter(|s| !s.is_empty()).ok_or("EINK_SERVER_URL is missing")?;
    let o = client::Options { server, token: env("EINK_CLIENT_TOKEN") };
    let kind = client_type();
    let model = panel::model(kind).ok_or("unknown display")?;
    let mode = client::mode(kind, env("EINK_PANEL_MODE") == "gray4");
    let signals = serve::block_signals();
    match Output::parse(&env("EINK_PANEL"))? {
        Output::Png(dir) | Output::PngAsk(dir, _) => {
            let port = panel::PngFile::new(dir, model).map_err(|e| e.to_string())?;
            std::thread::spawn(move || Client::new(port, o, mode).run());
        }
        Output::None => {
            std::thread::spawn(move || Client::new(panel::NoPanel(model), o, mode).run());
        }
        #[cfg(target_os = "linux")]
        Output::Hardware => {
            let mut t = eink_panel::LinuxTransport::open().map_err(|e| e.to_string())?;
            let (_, d) = eink_panel::detect(&mut t).map_err(|e| e.to_string())?;
            if let eink_panel::Verdict::Found { model: seen, confidence: eink_panel::Confidence::Certain, .. } = d.verdict {
                if seen != model {
                    return Err(format!("Connected is {seen:?}, configured is {model:?}. Check EINK_DISPLAY_TYPE."));
                }
            }
            let port = panel::Epd::new(eink_panel::Panel::with_transport(model, t));
            std::thread::spawn(move || Client::new(port, o, mode).run());
        }
        #[cfg(not(target_os = "linux"))]
        Output::Hardware => return Err("A real display only works on Linux.".into()),
    }
    serve::wait_for_stop(&signals);
    // Ein laufendes Bild wird noch fertig; die Sperre bleibt bis zum Ende.
    let _busy = eink_app::engine::lock(&client::PANEL);
    std::process::exit(0);
}

fn main() -> ExitCode {
    let _ = log::set_logger(&eink_app::logbook::Log);
    log::set_max_level(match env("EINK_LOG").as_str() {
        "debug" => log::LevelFilter::Debug,
        "warn" => log::LevelFilter::Warn,
        _ => log::LevelFilter::Info,
    });
    eink_app::report::watch_panics();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or(&[]);
    let result = match args.first().map(String::as_str) {
        Some("serve") => run_serve(rest),
        Some("client") => run_client(rest),
        Some("render") => run_render(rest),
        Some("panel") => run_panel(rest),
        Some("check") => run_check(rest),
        Some("optimize") => run_optimize(rest),
        Some("update") => run_update(rest),
        Some("released") => eink_app::update::released().map(|()| println!("Version {} is released and signed.", eink_core::VERSION)),
        Some("healthcheck") => run_healthcheck(rest),
        Some("--version") => {
            println!("eink {}", eink_core::VERSION);
            Ok(())
        }
        Some("--help" | "help") | None => {
            print!("{HELP}");
            Ok(())
        }
        Some(other) => Err(format!("{other} is unknown, see eink --help")),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
