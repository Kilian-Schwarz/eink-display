//! Messstrecke: ein Rahmen für einen Browser, ausgehandelt über stdin und stdout.
//! Rechnet auf Wunsch so langsam wie ein kleiner Pi: Nach jeder Arbeit schläft der
//! Faden `LANGSAM`-mal so lange, wie sie gedauert hat.
//!
//! Zeile hinein: die Anfrage als JSON oder „stand“. Heraus: Antwort oder verbrauchte CPU.

use std::cell::Cell;
use std::io::BufRead;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use eink_direkt::{dienst, Direkt, Fristen, Koerper};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper::{Request, Response, StatusCode};

fn faden() -> u64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: `t` ist gültig und gehört uns.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut t) };
    t.tv_sec as u64 * 1_000_000_000 + t.tv_nsec as u64
}

thread_local!(static ZULETZT: Cell<u64> = const { Cell::new(0) });

fn main() {
    let langsam: f64 = std::env::var("LANGSAM").ok().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let bau = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .on_thread_park(move || {
            let da = faden();
            let arbeit = da - ZULETZT.replace(da);
            if langsam > 0.0 && arbeit > 2_000 {
                std::thread::sleep(Duration::from_nanos((arbeit as f64 * langsam) as u64));
            }
        })
        .build()
        .unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    std::thread::spawn(move || std::io::stdin().lock().lines().map_while(Result::ok).try_for_each(|z| tx.send(z)));
    bau.block_on(async move {
        let d = Direkt::mit(|| vec![IpAddr::V4(Ipv4Addr::LOCALHOST)], |_| true, Fristen::default());
        let antworten = dienst(|q: Request<Koerper>| async move {
            let n = q.into_body().collect().await.map(|b| b.to_bytes().len());
            let s = if n.is_ok() { StatusCode::CREATED } else { StatusCode::BAD_REQUEST };
            Response::builder().status(s).body(Full::new(Bytes::from(format!("{{\"n\":{}}}", n.unwrap_or(0))))).unwrap()
        });
        while let Some(z) = rx.recv().await {
            if z == "stand" {
                println!("{{\"cpu\":{}}}", faden() as f64 / 1e6);
                continue;
            }
            let a = d.verbinden(serde_json::from_str(&z).unwrap(), "s".into(), antworten.clone()).await.unwrap();
            println!("{}", serde_json::to_string(&a).unwrap());
        }
    });
}
