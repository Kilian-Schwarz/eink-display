//! A new frame shows its photos in turn until somebody chooses something.

use eink_core::*;
use eink_schedule::resolve;

#[test]
fn new_frame_shows_the_shipped_pictures_then_own_ones() {
    let dir = std::env::temp_dir().join(format!("eink-schedule-bundled-{}", std::process::id()));
    let store = Store::open(&dir).unwrap();
    store.mark_new_frame().unwrap();
    let now: jiff::Timestamp = "2026-12-27T12:00:00Z".parse().unwrap();
    let z = now.to_zoned(jiff::tz::TimeZone::UTC);
    let shown = |store: &Store| resolve(&store.plan().0, None, &z, store.active_id().as_deref(), store).target;

    store.place_bundled_if_waiting(now).unwrap();
    assert!(matches!(shown(&store), Target::Photo(n) if is_bundled(&n)), "{:?}", shown(&store));

    let mut png = Vec::new();
    png.extend_from_slice(include_bytes!("../../eink-core/bundled/bundled-dunes.jpg"));
    let own = store.add_image("eigen.jpg", &png, now).unwrap().filename;
    assert_eq!(shown(&store), Target::Photo(own));

    // A frame without that mark keeps showing its page.
    let other = dir.join("old");
    let old = Store::open(&other).unwrap();
    old.add_bundled(now).unwrap();
    assert_eq!(shown(&old), Target::Design("design_default".into()));
    std::fs::remove_dir_all(&dir).unwrap();
}
