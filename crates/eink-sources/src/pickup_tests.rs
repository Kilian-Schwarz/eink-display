//! Kalenderdateien der Müllabfuhr, wie Entsorger sie üblicherweise liefern.
//! Alle Termine sind erfunden.
use super::*;

fn read(file: &str) -> Result<Vec<String>, FetchError> {
    bytes(file.replace('\n', "\r\n").as_bytes())
}

fn bytes(file: &[u8]) -> Result<Vec<String>, FetchError> {
    let now: Timestamp = "2026-12-28T10:00:00Z".parse().unwrap();
    let all = read_pickups(file, now, &TimeZone::get("Europe/Berlin").unwrap())?;
    Ok(all.iter().map(|p| format!("{} {}", p.day, p.title)).collect())
}

fn events(body: &str) -> String {
    format!("BEGIN:VCALENDAR\nVERSION:2.0\nPRODID:-//Muster//DE\n{body}END:VCALENDAR\n")
}

fn event(uid: &str, body: &str) -> String {
    format!("BEGIN:VEVENT\nUID:{uid}\n{body}\nEND:VEVENT\n")
}

#[test]
fn whole_days_with_alarm_and_past_ones() {
    let file = events(&[
        event("1", "DTSTART;VALUE=DATE:20261214\nDTEND;VALUE=DATE:20261215\nSUMMARY:Restmüll"),
        event("2", "DTSTART;VALUE=DATE:20261228\nSUMMARY:Abfuhr Restmülltonne 120 l\nBEGIN:VALARM\nACTION:DISPLAY\nDESCRIPTION:Rausstellen\nTRIGGER:-PT6H\nEND:VALARM"),
        event("3", "DTSTART;VALUE=DATE:20270105\nDTEND;VALUE=DATE:20270106\nSUMMARY:Papiertonne\\, blau"),
        event("4", "DTSTART;VALUE=DATE:20270105\nSUMMARY:Schadstoffmobil"),
    ].concat());
    assert_eq!(read(&file).unwrap(), ["2026-12-28 Restmüll", "2027-01-05 Papier", "2027-01-05 Schadstoffmobil"]);
}

#[test]
fn times_with_zone_in_utc_and_across_midnight() {
    let file = events(&[
        event("1", "DTSTART;TZID=Europe/Berlin:20270104T060000\nDTEND;TZID=Europe/Berlin:20270104T180000\nSUMMARY:Biotonne"),
        // 23:30 UTC ist in Berlin schon der nächste Tag.
        event("2", "DTSTART:20270106T233000Z\nDTEND:20270107T100000Z\nSUMMARY:Gelber Sack"),
    ].concat());
    assert_eq!(read(&file).unwrap(), ["2027-01-04 Bio", "2027-01-07 Gelber Sack"]);
}

#[test]
fn series_with_gaps_and_a_moved_day() {
    let file = events(&[
        event("s", "DTSTART;VALUE=DATE:20261201\nRRULE:FREQ=WEEKLY;INTERVAL=2;UNTIL=20270209\nEXDATE;VALUE=DATE:20261229\nSUMMARY:Restmüll"),
        event("s", "RECURRENCE-ID;VALUE=DATE:20270112\nDTSTART;VALUE=DATE:20270113\nSUMMARY:Restmüll"),
        event("r", "DTSTART;VALUE=DATE:20270108\nRDATE;VALUE=DATE:20270122,20270205\nSUMMARY:Altglas"),
    ].concat());
    assert_eq!(read(&file).unwrap(), [
        "2027-01-08 Glas", "2027-01-13 Restmüll", "2027-01-22 Glas", "2027-01-26 Restmüll", "2027-02-05 Glas", "2027-02-09 Restmüll",
    ]);
}

#[test]
fn a_mark_at_the_start_folded_lines_and_bare_line_ends() {
    let file = events(&event("1", "DTSTART;VALUE=DATE:20270104\nSUMMARY:Weihnachts\n baum-Abholung"));
    let marked = [b"\xef\xbb\xbf".as_slice(), file.as_bytes()].concat();
    assert_eq!(bytes(&marked).unwrap(), ["2027-01-04 Weihnachtsbaum"]);
    assert_eq!(bytes(file.as_bytes()).unwrap(), ["2027-01-04 Weihnachtsbaum"]);
}

#[test]
fn an_endless_series_stops_at_the_limit() {
    let file = events(&event("1", "DTSTART;VALUE=DATE:20200101\nRRULE:FREQ=DAILY\nSUMMARY:Bio"));
    let all = read(&file).unwrap();
    assert_eq!((all.len(), all[0].as_str()), (400, "2026-12-28 Bio"));
}

#[test]
fn foreign_broken_and_huge_files_are_refused() {
    let whole = events(&event("1", "DTSTART;VALUE=DATE:20270104\nSUMMARY:Bio"));
    for bad in [
        b"".as_slice(), b"\x89PNG\r\n\x1a\n", b"<!DOCTYPE html><p>Anmelden</p>", b"Datum;Tonne\n04.01.2027;Bio\n",
        // Mitten im Herunterladen abgebrochen.
        &whole.as_bytes()[..whole.len() - 20],
    ] {
        assert_eq!(bytes(bad), Err(FetchError::Invalid));
    }
    let mut huge = whole.clone().into_bytes();
    huge.splice(16..16, std::iter::repeat_n(b'x', 4 << 20));
    assert_eq!(bytes(&huge), Err(FetchError::TooLarge));
    // Ein leerer oder abgelaufener Kalender ist lesbar, hat aber nichts zu sagen.
    assert_eq!(read(&events("")).unwrap(), [""; 0]);
    assert_eq!(read(&whole.replace("2027", "2025")).unwrap(), [""; 0]);
}
