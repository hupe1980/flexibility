//! The `openadr` converter: capacity limits → limits, usage reports → power.
#![cfg(feature = "openadr")]

use flexibility::jiff::Timestamp;
use flexibility::jiff::tz::TimeZone;
use flexibility::openadr::{self, wire};
use flexibility::{
    Bounds, Envelope, Error, Grid, IspDuration, Limit, Provenance, Rounding, Window, kw, w,
};
use wire::model::{Event, Report};

fn t(s: &str) -> Timestamp {
    s.parse().unwrap()
}

fn vtn() -> Provenance {
    Provenance::new("vtn.example", "e1", t("2026-03-13T12:00:00Z"))
}

/// The `openadr` crate's own example (its `core` module docs): a VTN caps import at 7.56 kW,
/// then 5 kW, an hour each.
fn event(descriptors: &str, intervals: &str) -> Event {
    serde_json::from_str(&format!(
        r#"{{"id": "e1", "programID": "p1",
            "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
            "payloadDescriptors": [{descriptors}],
            "intervalPeriod": {{"start": "2026-03-14T00:00:00Z", "duration": "PT1H"}},
            "intervals": [{intervals}]}}"#
    ))
    .unwrap()
}

const KW_IMPORT: &str = r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}"#;
const TWO_CAPS: &str = r#"{"id": 0, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [7.56]}]},
                          {"id": 1, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}]}"#;

fn day() -> Window {
    Window::new(t("2026-03-14T00:00:00Z"), t("2026-03-15T00:00:00Z")).unwrap()
}

fn limits(e: &Event) -> Result<Vec<Limit>, Error> {
    openadr::limits(&e.content, None, day(), t("2026-03-14T00:00:00Z"), &vtn())
}

#[test]
fn the_crates_own_example_is_two_consumption_caps() {
    let caps = limits(&event(KW_IMPORT, TWO_CAPS)).unwrap();
    assert_eq!(caps.len(), 2);
    assert_eq!(caps[0].bounds(), Bounds::at_most(w!(7560)));
    assert_eq!(
        caps[0].window(),
        Window::new(t("2026-03-14T00:00:00Z"), t("2026-03-14T01:00:00Z")).unwrap()
    );
    assert_eq!(caps[1].bounds(), Bounds::at_most(kw!(5)));
    assert_eq!(caps[1].window().from(), t("2026-03-14T01:00:00Z"));
    // On a 15-minute grid each hour constrains its four quarters.
    let grid = Grid::new(
        t("2026-03-14T00:00:00Z"),
        IspDuration::FIFTEEN_MINUTES,
        8,
        TimeZone::UTC,
    )
    .unwrap();
    let e = caps
        .iter()
        .try_fold(Envelope::unbounded(grid), |e, l| e.apply(l))
        .unwrap();
    assert_eq!(e.bounds(4).unwrap().max(), Some(w!(7560)));
    assert_eq!(e.bounds(5).unwrap().max(), Some(kw!(5)));
}

#[test]
fn an_export_limit_is_a_feed_in_cap() {
    // OpenADR's export capacity is a magnitude; this crate's feed-in is negative.
    let e = event(
        r#"{"payloadType": "EXPORT_CAPACITY_LIMIT", "units": "KW"}"#,
        r#"{"id": 0, "payloads": [{"type": "EXPORT_CAPACITY_LIMIT", "values": [4]}]}"#,
    );
    let caps = limits(&e).unwrap();
    assert_eq!(caps[0].bounds(), Bounds::at_least(kw!(-4)));
}

#[test]
fn the_unit_is_required_and_must_be_kw() {
    for descriptor in [
        r#"{"payloadType": "IMPORT_CAPACITY_LIMIT"}"#,
        r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KWH"}"#,
    ] {
        let err = limits(&event(descriptor, TWO_CAPS)).unwrap_err();
        assert!(
            matches!(
                err,
                Error::Unrepresentable {
                    protocol: "OpenADR",
                    field: "units",
                    ..
                }
            ),
            "{err}"
        );
    }
}

#[test]
fn the_programme_supplies_the_unit_the_event_leaves_out() {
    let program: wire::model::Program = serde_json::from_str(
        r#"{"id": "p1", "programName": "depot", "createdDateTime": "2026-03-01T00:00:00Z",
            "modificationDateTime": "2026-03-01T00:00:00Z",
            "payloadDescriptors": [{"objectType": "EVENT_PAYLOAD_DESCRIPTOR",
                                    "payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}]}"#,
    )
    .unwrap();
    let bare = event(r#"{"payloadType": "PRICE"}"#, TWO_CAPS);
    let window = day();
    let at = t("2026-03-14T00:00:00Z");
    assert!(openadr::limits(&bare.content, None, window, at, &vtn()).is_err());
    let caps = openadr::limits(&bare.content, Some(&program), window, at, &vtn()).unwrap();
    assert_eq!(caps[0].bounds(), Bounds::at_most(w!(7560)));
    // The event's own descriptor wins whole, even without units.
    let own = event(r#"{"payloadType": "IMPORT_CAPACITY_LIMIT"}"#, TWO_CAPS);
    assert!(openadr::limits(&own.content, Some(&program), window, at, &vtn()).is_err());
    // A programme with another id contributes nothing.
    let mut other = program.clone();
    other.id = wire::model::ObjectId::new("p2").unwrap();
    assert!(openadr::limits(&bare.content, Some(&other), window, at, &vtn()).is_err());
}

#[test]
fn a_fraction_of_a_watt_or_a_negative_limit_is_refused() {
    let fraction =
        r#"{"id": 0, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [7.5605]}]}"#;
    let err = limits(&event(KW_IMPORT, fraction)).unwrap_err();
    assert!(err.to_string().contains("7.5605"), "{err}");
    let negative = r#"{"id": 0, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [-1]}]}"#;
    assert!(limits(&event(KW_IMPORT, negative)).is_err());
    let text = r#"{"id": 0, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": ["high"]}]}"#;
    assert!(limits(&event(KW_IMPORT, text)).is_err());
}

#[test]
fn prices_and_other_payloads_are_not_limits() {
    let price = r#"{"id": 0, "payloads": [{"type": "PRICE", "values": [0.25]}]}"#;
    assert_eq!(limits(&event(KW_IMPORT, price)).unwrap(), []);
}

#[test]
fn a_randomized_start_holds_the_limit_until_the_latest_start_ends() {
    let e: Event = serde_json::from_str(&format!(
        r#"{{"id": "e1", "programID": "p1",
            "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
            "payloadDescriptors": [{KW_IMPORT}],
            "intervalPeriod": {{"start": "2026-03-14T00:00:00Z", "duration": "PT1H", "randomizeStart": "PT10M"}},
            "intervals": [{{"id": 0, "payloads": [{{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}}]}}]}}"#
    ))
    .unwrap();
    let caps = limits(&e).unwrap();
    assert_eq!(caps[0].window().until(), t("2026-03-14T01:10:00Z"));
}

#[test]
fn an_open_ended_limit_lasts_until_the_window_ends() {
    let e: Event = serde_json::from_str(&format!(
        r#"{{"id": "e1", "programID": "p1",
            "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
            "payloadDescriptors": [{KW_IMPORT}],
            "intervalPeriod": {{"start": "2026-03-14T06:00:00Z", "duration": "P9999Y"}},
            "intervals": [{{"id": 0, "payloads": [{{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}}]}}]}}"#
    ))
    .unwrap();
    let caps = limits(&e).unwrap();
    assert_eq!(
        caps[0].window(),
        Window::new(t("2026-03-14T06:00:00Z"), day().until()).unwrap()
    );
}

fn report(units: &str, intervals: &str) -> Report {
    serde_json::from_str(&format!(
        r#"{{"id": "r1", "eventID": "e1", "clientName": "ven-1",
            "createdDateTime": "2026-03-14T02:00:00Z", "modificationDateTime": "2026-03-14T02:00:00Z",
            "payloadDescriptors": [{{"payloadType": "USAGE", "units": "{units}"}}],
            "resources": [{{"resourceName": "meter-1", "intervals": [{intervals}]}}]}}"#
    ))
    .unwrap()
}

fn hours() -> Grid {
    Grid::new(
        t("2026-03-14T00:00:00Z"),
        IspDuration::from_minutes(60).unwrap(),
        2,
        TimeZone::UTC,
    )
    .unwrap()
}

#[test]
fn usage_readings_are_average_power_per_isp() {
    // The crate's example: the reading carries only the event's interval id.
    let r = report(
        "KWH",
        r#"{"id": 0, "payloads": [{"type": "USAGE", "values": [3]}]},
           {"id": 1, "payloads": [{"type": "USAGE", "values": [4.2]}]}"#,
    );
    let e = event(KW_IMPORT, TWO_CAPS);
    let power = openadr::usage(
        &r.content,
        "meter-1",
        Some(&e.content),
        &hours(),
        Rounding::Exact,
    )
    .unwrap();
    assert_eq!(power.values(), [kw!(3), kw!(4.2)]);
}

#[test]
fn a_missing_or_doubled_reading_is_refused_not_invented() {
    let e = event(KW_IMPORT, TWO_CAPS);
    let one = report(
        "KWH",
        r#"{"id": 1, "payloads": [{"type": "USAGE", "values": [4.2]}]}"#,
    );
    let err = openadr::usage(
        &one.content,
        "meter-1",
        Some(&e.content),
        &hours(),
        Rounding::Exact,
    )
    .unwrap_err();
    assert!(err.to_string().contains("no USAGE reading"), "{err}");
    let twice = report(
        "KWH",
        r#"{"id": 0, "payloads": [{"type": "USAGE", "values": [3]}]},
           {"id": 0, "payloads": [{"type": "USAGE", "values": [3]}]},
           {"id": 1, "payloads": [{"type": "USAGE", "values": [4.2]}]}"#,
    );
    assert!(
        openadr::usage(
            &twice.content,
            "meter-1",
            Some(&e.content),
            &hours(),
            Rounding::Exact
        )
        .is_err()
    );
    assert!(
        openadr::usage(
            &one.content,
            "meter-2",
            Some(&e.content),
            &hours(),
            Rounding::Exact
        )
        .is_err()
    );
    let kw = report(
        "KW",
        r#"{"id": 0, "payloads": [{"type": "USAGE", "values": [3]}]}"#,
    );
    assert!(
        openadr::usage(
            &kw.content,
            "meter-1",
            Some(&e.content),
            &hours(),
            Rounding::Exact
        )
        .is_err()
    );
}

#[test]
fn a_reading_that_is_not_one_isp_or_rounds_is_refused_unless_named() {
    let e = event(KW_IMPORT, TWO_CAPS);
    let r = report(
        "KWH",
        r#"{"id": 0, "payloads": [{"type": "USAGE", "values": [3]}]},
           {"id": 1, "payloads": [{"type": "USAGE", "values": [4.2]}]}"#,
    );
    let quarters = Grid::new(
        t("2026-03-14T00:00:00Z"),
        IspDuration::FIFTEEN_MINUTES,
        8,
        TimeZone::UTC,
    )
    .unwrap();
    assert!(
        openadr::usage(
            &r.content,
            "meter-1",
            Some(&e.content),
            &quarters,
            Rounding::Exact
        )
        .is_err()
    );
    // 0.0001 kWh in an hour is 0.1 W.
    let tiny = report(
        "KWH",
        r#"{"id": 0, "payloads": [{"type": "USAGE", "values": [0.0001]}]},
           {"id": 1, "payloads": [{"type": "USAGE", "values": [0.0005]}]}"#,
    );
    assert!(matches!(
        openadr::usage(
            &tiny.content,
            "meter-1",
            Some(&e.content),
            &hours(),
            Rounding::Exact
        ),
        Err(Error::Inexact { .. })
    ));
    let rounded = openadr::usage(
        &tiny.content,
        "meter-1",
        Some(&e.content),
        &hours(),
        Rounding::HalfAwayFromZero,
    )
    .unwrap();
    assert_eq!(rounded.values(), [w!(0), w!(1)]);
}
