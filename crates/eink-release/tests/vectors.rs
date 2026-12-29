#![allow(clippy::unwrap_used)]
use eink_release::addresses::{self, AddressState, SignedAddresses};
use eink_release::*;
use serde_json::{Value, json};

fn file() -> Value {
    serde_json::from_str(include_str!("../testdata/vectors.json")).unwrap()
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap()
}
fn list(v: &Value) -> &Vec<Value> {
    v.as_array().unwrap()
}
fn keys(v: &Value) -> Vec<[u8; 32]> {
    list(v).iter().map(|k| unhex(text(k)).unwrap()).collect()
}

#[test]
fn numbers_lots_filter_packages_interfaces() {
    let f = file();
    for c in list(&f["numbers"]) {
        assert_eq!(number_of(text(&c["version"])), c["number"].as_u64(), "{c}");
    }
    for c in list(&f["lots"]) {
        let l = lot(text(&c["secret"]), c["number"].as_u64().unwrap(), sha256);
        assert_eq!(u64::from(l), c["lot"].as_u64().unwrap());
    }
    for c in list(&f["text_filter"]) {
        assert_eq!(
            filter_notes(text(&c["input"])).as_deref(),
            c["output"].as_str(),
            "{c}"
        );
    }
    for c in list(&f["packages"]) {
        let mut out = Vec::new();
        let r = copy_package(
            text(&c["content"]).as_bytes(),
            &mut out,
            c["size"].as_u64().unwrap(),
            text(&c["sha256"]),
            Sha256::default(),
        );
        let got = match r {
            Ok(()) => "ok",
            Err(PackageError::TooLong) => "too_long",
            Err(PackageError::TooShort) => "too_short",
            Err(PackageError::Hash) => "hash",
            Err(PackageError::Io(_)) => "io",
        };
        assert_eq!(got, text(&c["expect"]), "{c}");
    }
    for c in list(&f["interfaces"]) {
        let m = |k: &str| serde_json::from_value::<Interfaces>(c[k].clone()).unwrap();
        let got = interface_conflict(
            &m("provides"),
            &m("requires"),
            &m("peer_provides"),
            &m("peer_requires"),
        );
        assert_eq!(got.as_deref(), c["conflict"].as_str(), "{c}");
    }
}

#[test]
fn selection() {
    let f = file();
    select(list(&f["selection"]));
}

#[test]
fn licensed_selection() {
    let f = file();
    select(list(&f["licensed_selection"]));
}

fn client_of(c: &Value) -> Client {
    let s = |k: &str| text(&c[k]).to_string();
    Client {
        app: s("app"),
        component: s("component"),
        platform: s("platform"),
        arch: s("arch"),
        channel: s("channel"),
        own_number: number_of(text(&c["own_version"])).unwrap(),
        keys: keys(&c["keys"]),
        allow_test_keys: c["allow_test_keys"].as_bool().unwrap(),
        secret: s("secret"),
        os_version: Some(s("os_version")),
        runtime_version: Some(s("runtime_version")),
        blocked: list(&c["blocked"])
            .iter()
            .map(|n| n.as_u64().unwrap())
            .collect(),
        require_signed_notes: c["require_signed_notes"].as_bool().unwrap(),
        security_only: c["security_only"].as_bool().unwrap(),
        licensed: c["licensed"].as_bool().unwrap(),
        updates_until: c["updates_until"].as_u64(),
        delegation: None,
        clock_unreliable: false,
        sha256,
    }
}

fn outcome_of(case: &Value, client: &Client, now: u64) -> Value {
    let outcome = match parse_response(text(&case["response"]).as_bytes()) {
        Ok(offers) => {
            let steps = |n: u64| {
                let body = case["steps"].get(n.to_string())?.as_str()?;
                parse_response(body.as_bytes()).ok()
            };
            match (case["usable"].as_bool(), case["refused"].as_bool()) {
                (Some(usable), Some(refused)) => {
                    client.resolve_licensed(&offers, now, usable, refused, steps)
                }
                _ => client.resolve(&offers, now, steps),
            }
        }
        Err(e) => Outcome::Nothing(Some(e)),
    };
    match outcome {
        Outcome::Install(c) => {
            json!({"outcome": "install", "number": c.manifest.number, "notes": c.notes})
        }
        Outcome::Nothing(r) => json!({"outcome": "none", "reason": r.map(Reject::code)}),
        Outcome::Step(n) => json!({"outcome": "step", "number": n}),
    }
}

#[test]
fn delegated_runs() {
    let f = file();
    for run in list(&f["delegated_runs"]) {
        let mut client = client_of(&run["client"]);
        for (i, visit) in list(&run["visits"]).iter().enumerate() {
            let name = format!("{} ({})", run["name"], i + 1);
            client.clock_unreliable = visit["clock_unreliable"].as_bool().unwrap();
            let before = client.delegation.clone();
            let changed = client.learn(text(&visit["response"]).as_bytes());
            assert_eq!(changed, before != client.delegation, "{name}");
            let known = client.delegation.as_ref().map(|d| {
                serde_json::from_str::<Delegation>(&d.delegation)
                    .unwrap()
                    .number
            });
            assert_eq!(known, visit["known"].as_u64(), "{name}");
            let got = outcome_of(visit, &client, visit["now"].as_u64().unwrap());
            assert_eq!(got, visit["expect"], "{name}");
        }
    }
}

fn select(cases: &[Value]) {
    for case in cases {
        let c = &case["client"];
        let client = client_of(c);
        let now = c["now"].as_u64().unwrap();
        let got = outcome_of(case, &client, now);
        assert_eq!(got, case["expect"], "{}", case["name"]);
    }
}

#[test]
fn address_list() {
    let f = file();
    let state = |v: &Value| serde_json::from_value::<AddressState>(v.clone()).unwrap();
    for c in list(&f["addresses"]["apply"]) {
        let signed: SignedAddresses = serde_json::from_value(c["signed"].clone()).unwrap();
        let got = addresses::open(&signed, &keys(&c["keys"]), true)
            .and_then(|d| state(&c["state"]).apply(&d, text(&c["app"]), false));
        let got = match got {
            Ok(s) => json!({"state": s}),
            Err(e) => json!({"error": e.code()}),
        };
        assert_eq!(got, c["expect"], "{}", c["name"]);
    }
    for c in list(&f["addresses"]["confirm"]) {
        assert_eq!(
            state(&c["state"]).confirmed(text(&c["answered"])),
            state(&c["expect"])
        );
    }
}

#[test]
fn creation_times() {
    let f = file();
    for c in list(&f["created"]) {
        assert_eq!(json!(created_unix(text(&c["created"]))), c["unix"], "{c}");
    }
}
