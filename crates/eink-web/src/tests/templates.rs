use serde_json::json;

use super::support::*;

#[test]
fn own_templates_hold_nothing_private_and_survive_the_trash() {
    let s = Server::signed_in();
    let el = |id: &str, kind: &str, props: serde_json::Value| json!({ "id": id, "type": kind, "x": 0, "y": 0, "width": 90, "height": 40, "properties": props });
    let made = s.call("POST", "/api/templates", json!({ "name": "Küche", "elements": [
        el("a", "text", json!({ "text": "Hallo", "ask": "Wen grüßt du?", "slot": "a", "name": "Musterfrau", "occasions": [{ "on": "05-04", "texts": ["Glückstag"], "birthday": true }] })),
        el("b", "widget_calendar", json!({ "icalUrl": "https://example.org/geheim.ics" })),
        el("c", "widget_qr", json!({ "wifi": { "ssid": "Netz", "password": "streng-geheim" }, "content": "WIFI:T:WPA;S:Netz;P:streng-geheim;;" })),
        el("d", "widget_weather", json!({ "latitude": 52.1, "longitude": 9.1, "locationName": "Musterort" })),
    ] }));
    assert_eq!(made.status, 200);
    let id = made.json()["id"].as_str().unwrap().to_string();
    let one = format!("/api/templates/{id}");
    let text = s.get(&one).json().to_string();
    for secret in ["geheim", "Netz", "Musterort", "52.1", "Musterfrau", "Glückstag"] {
        assert!(!text.contains(secret), "{secret} steht in der Vorlage");
    }
    assert!(text.contains("Wen grüßt du?"));
    assert_eq!(s.call("POST", "/api/templates", json!({ "name": " " })).status, 400);
    assert_eq!(s.call("PATCH", &one, json!({ "name": "Flur" })).json()["elements"].as_array().unwrap().len(), 4);
    assert_eq!(s.call("POST", &format!("{one}/duplicate"), json!({})).json()["name"], "Kopie von Flur");
    assert_eq!(s.get("/api/templates").json().as_array().unwrap().len(), 2);
    // Weitergeben wie eine Seite.
    assert_eq!(s.get(&format!("/api/designs/{id}/file/info?private=0")).json()["name"], "Flur");
    assert_eq!(s.get(&format!("/api/designs/{id}/file?private=0")).status, 200);

    let gone = format!("/api/gone-templates/{id}");
    assert_eq!(s.call("DELETE", &gone, json!({})).status, 404, "nur aus dem Papierkorb");
    assert_eq!(s.call("DELETE", &one, json!({})).status, 200);
    assert_eq!(s.get(&one).status, 404);
    assert_eq!(s.get("/api/gone-templates").json()[0]["name"], "Flur");
    assert_eq!(s.call("POST", &format!("{gone}/restore"), json!({})).status, 200);
    assert_eq!(s.call("DELETE", &one, json!({})).status, 200);
    assert_eq!(s.call("DELETE", &gone, json!({})).status, 200);
    assert_eq!(s.get("/api/gone-templates").json(), json!([]));
}
