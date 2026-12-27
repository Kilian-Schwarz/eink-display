use serde_json::json;

use super::support::Server;

#[test]
fn shipped_pictures_on_request() {
    let s = Server::signed_in();
    let counts = || {
        let a = s.get("/api/photos?limit=1").json();
        (a["total"].clone(), a["own"].clone(), a["bundled_missing"].clone())
    };
    let (before, own, missing) = counts();
    assert_eq!((&before, &missing), (&own, &json!(16)));
    let total = json!(before.as_u64().unwrap() + 16);
    let added = s.call("POST", "/api/photos/bundled", json!({}));
    assert_eq!((added.status, added.json()), (200, json!({ "added": 16 })));
    assert_eq!(counts(), (total, own, json!(0)));
    assert_eq!(s.get("/api/media/images/thumb/bundled-dunes.jpg").status, 200);
}
