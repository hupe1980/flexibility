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

/// A programme in 1.1.0 form: `eventPayloadDescriptors` holds the event defaults.
fn programme(descriptors: &str) -> wire::model::Program {
    serde_json::from_str(&format!(
        r#"{{"id": "p1", "programName": "depot", "createdDateTime": "2026-03-01T00:00:00Z",
            "modificationDateTime": "2026-03-01T00:00:00Z",
            "eventPayloadDescriptors": [{descriptors}]}}"#
    ))
    .unwrap()
}

#[test]
fn the_programme_supplies_the_unit_the_event_leaves_out() {
    let program = programme(KW_IMPORT);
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
fn a_programme_in_3_0_form_is_refused_when_read() {
    // 1.1.0 renamed `payloadDescriptors` to `eventPayloadDescriptors`; `openadr` 0.15 refuses
    // the old key naming the new ones, so a 3.0 programme never reaches `limits` without units.
    let old = serde_json::from_str::<wire::model::Program>(&format!(
        r#"{{"id": "p1", "programName": "depot", "createdDateTime": "2026-03-01T00:00:00Z",
            "modificationDateTime": "2026-03-01T00:00:00Z", "payloadDescriptors": [{KW_IMPORT}]}}"#
    ))
    .unwrap_err()
    .to_string();
    assert!(old.contains("eventPayloadDescriptors"), "{old}");
}

// ── Payload labels (OpenADR 3 1.1.0) ────────────────────────────────────────

const FEEDER: &str =
    r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "payloadLabel": "feeder", "units": "KW"}"#;
const FEEDER_CAP: &str = r#"{"id": 0, "payloads": [{"type": "feeder", "values": [7.56]}]}"#;

#[test]
fn a_labelled_cap_is_the_cap_its_label_names() {
    let caps = limits(&event(FEEDER, FEEDER_CAP)).unwrap();
    assert_eq!(caps.len(), 1);
    assert_eq!(caps[0].bounds(), Bounds::at_most(w!(7560)));
    // The label's descriptor may come from the programme.
    let bare = event(r#"{"payloadType": "PRICE"}"#, FEEDER_CAP);
    let caps = openadr::limits(
        &bare.content,
        Some(&programme(FEEDER)),
        day(),
        day().from(),
        &vtn(),
    )
    .unwrap();
    assert_eq!(caps[0].bounds(), Bounds::at_most(w!(7560)));
}

#[test]
fn a_labelled_descriptor_is_reached_only_by_its_label() {
    let bare = r#"{"id": 0, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}]}"#;
    let err = limits(&event(FEEDER, bare)).unwrap_err();
    assert!(
        matches!(err, Error::Unrepresentable { field: "units", .. }),
        "{err}"
    );
}

#[test]
fn two_caps_of_one_type_in_an_interval_are_refused_naming_both() {
    let both = r#"{"id": 0, "payloads": [{"type": "feeder", "values": [7]},
                                         {"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}]}"#;
    let err = limits(&event(&format!("{FEEDER}, {KW_IMPORT}"), both)).unwrap_err();
    let Error::Unrepresentable { field, value, .. } = &err else {
        panic!("{err}")
    };
    assert_eq!(*field, "IMPORT_CAPACITY_LIMIT");
    assert_eq!(value, "feeder and IMPORT_CAPACITY_LIMIT");
}

#[test]
fn a_label_is_what_its_descriptor_says() {
    // A label no descriptor carries is its own type: not a limit.
    let unknown = r#"{"id": 0, "payloads": [{"type": "PRICE_X", "values": [5]}]}"#;
    assert_eq!(limits(&event(KW_IMPORT, unknown)).unwrap(), []);
    // A label wins over the enumerated type it spells: this payload is a price.
    let price =
        r#"{"payloadType": "PRICE", "payloadLabel": "IMPORT_CAPACITY_LIMIT", "units": "KW"}"#;
    let spelled = r#"{"id": 0, "payloads": [{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}]}"#;
    assert_eq!(limits(&event(price, spelled)).unwrap(), []);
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
fn a_randomized_start_holds_the_limit_from_the_earliest_start_to_the_latest_end() {
    let e: Event = serde_json::from_str(&format!(
        r#"{{"id": "e1", "programID": "p1",
            "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
            "payloadDescriptors": [{KW_IMPORT}],
            "intervalPeriod": {{"start": "2026-03-14T00:00:00Z", "duration": "PT1H", "randomizeStart": "PT10M"}},
            "intervals": [{{"id": 0, "payloads": [{{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}}]}}]}}"#
    ))
    .unwrap();
    // A VEN draws its offset in either direction: held from 10 minutes early until 10 late.
    let caps = limits(&e).unwrap();
    assert_eq!(
        caps[0].window(),
        Window::new(t("2026-03-13T23:50:00Z"), t("2026-03-14T01:10:00Z")).unwrap()
    );
}

/// An event of consecutive caps of 1, 2, 3 … kW, each with its own period or none, that starts at
/// midnight if `period` says so.
fn randomized(period: &str, own: &[Option<&str>], duration: &str) -> EventRequest {
    let intervals: Vec<_> = own
        .iter()
        .enumerate()
        .map(|(i, own)| {
            let own = own.map_or(String::new(), |p| format!(r#""intervalPeriod": {{{p}}},"#));
            format!(
                r#"{{"id": {i}, {own} "payloads": [{{"type": "IMPORT_CAPACITY_LIMIT", "values": [{}]}}]}}"#,
                i + 1
            )
        })
        .collect();
    serde_json::from_str(&format!(
        r#"{{"programID": "p1", "payloadDescriptors": [{KW_IMPORT}], {duration}
            "intervalPeriod": {{{period}}}, "intervals": [{}]}}"#,
        intervals.join(",")
    ))
    .unwrap()
}

/// The limits over `day()` as minutes from midnight.
fn minutes(e: &EventRequest) -> Vec<(i64, i64)> {
    let minute = |at: Timestamp| (at.as_second() - day().from().as_second()) / 60;
    openadr::limits(e, None, day(), day().from(), &vtn())
        .unwrap()
        .iter()
        .map(|l| (minute(l.window().from()), minute(l.window().until())))
        .collect()
}

#[test]
fn a_drawn_offset_moves_the_intervals_after_it_too() {
    let hourly = r#""start": "2026-03-14T06:00:00Z", "duration": "PT1H""#;
    // Only the first interval names a range; the third names its own.
    let ten = r#""randomizeStart": "PT10M""#;
    let own = [Some(ten), None, Some(r#""randomizeStart": "PT2M""#), None];
    let e = randomized(hourly, &own, "");
    assert_eq!(
        minutes(&e),
        [(350, 430), (410, 490), (478, 542), (538, 602)]
    );
    // The event's default range reaches every interval without its own.
    let e = randomized(&format!("{hourly}, {ten}"), &[None, None], "");
    assert_eq!(minutes(&e), [(350, 430), (410, 490)]);
}

#[test]
fn a_cap_a_ven_may_move_into_the_window_is_held() {
    // 23:00 to 24:00 the day before, and 00:00 to 01:00 the day after, 10 minutes either way.
    for (start, held) in [
        ("2026-03-13T23:00:00Z", (-70, 10)),
        ("2026-03-15T00:00:00Z", (1_430, 1_510)),
    ] {
        let period = format!(r#""start": "{start}", "duration": "PT1H""#);
        assert_eq!(minutes(&randomized(&period, &[None], "")), []);
        let period = format!(r#"{period}, "randomizeStart": "PT10M""#);
        assert_eq!(minutes(&randomized(&period, &[None], "")), [held]);
    }
}

#[test]
fn a_range_without_a_fixed_length_is_refused_only_on_a_cap() {
    for r in ["P1M", "-PT1M"] {
        let period = format!(
            r#""start": "2026-03-14T06:00:00Z", "duration": "PT1H", "randomizeStart": "{r}""#
        );
        let mut e = randomized(&period, &[None], "");
        let refused = openadr::limits(&e, None, day(), day().from(), &vtn()).unwrap_err();
        assert!(refused.to_string().contains("randomizeStart"), "{refused}");
        e.intervals.as_mut().unwrap()[0].payloads[0].value_type = "PRICE".parse().unwrap();
        assert_eq!(minutes(&e), []);
    }
}

#[test]
fn a_programme_label_divides_a_cap_like_the_events_own() {
    let label =
        r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "payloadLabel": "GRID_CAP", "units": "KW"}"#;
    let caps = r#"{"id": 0, "payloads": [{"type": "GRID_CAP", "values": [4, 6]}]}"#;
    let own = limits(&event(label, caps)).unwrap();
    assert_eq!(own.len(), 2);
    let e = event("", caps);
    let from_programme = openadr::limits(
        &e.content,
        Some(&programme(label)),
        day(),
        day().from(),
        &vtn(),
    );
    assert_eq!(from_programme.unwrap(), own);
}

proptest! {
    /// Whatever offset a VEN draws, the `openadr` crate's own reader never applies a cap at a
    /// time no limit of that value holds.
    #[test]
    fn every_ven_stays_within_the_limits_read(
        start in -90i64..1_500,
        length in 1u32..90,
        default in prop::option::of(0u32..120),
        own in prop::collection::vec(prop::option::of(0u32..120), 1..5),
        lifespan in prop::option::of(1u32..2_000),
        seeds in prop::collection::vec(any::<u64>(), 8),
    ) {
        let range = |r: u32| format!(r#""randomizeStart": "PT{r}M""#);
        let from = day().from() + flexibility::jiff::SignedDuration::from_mins(start);
        let mut period = format!(r#""start": "{from}", "duration": "PT{length}M""#);
        if let Some(r) = default {
            period = format!("{period}, {}", range(r));
        }
        let own: Vec<_> = own.into_iter().map(|r| r.map(range)).collect();
        let own: Vec<_> = own.iter().map(Option::as_deref).collect();
        let lifespan = lifespan.map_or(String::new(), |m| format!(r#""duration": "PT{m}M","#));
        let e = randomized(&period, &own, &lifespan);
        let caps = openadr::limits(&e, None, day(), day().from(), &vtn()).unwrap();
        let received: wire::model::Timestamp = day().from().into();
        for seed in seeds {
            let ven = wire::core::IntervalExpander::at(received)
                .with_jitter(wire::core::StartJitter::new(seed, "e1", received));
            let applied = ven
                .expand_window(&e, day().from().into(), day().until().into())
                .unwrap();
            for i in applied {
                let (from, until): (Timestamp, Timestamp) = (i.start.into(), i.end.unwrap().into());
                let kw = Power::from_watts(1_000 * (i64::try_from(i.index).unwrap() + 1));
                prop_assert!(
                    caps.iter().any(|c| c.bounds().max() == Some(kw)
                        && c.window().from() <= from
                        && until <= c.window().until()),
                    "{from} to {until} at {kw}: {caps:?}"
                );
            }
        }
    }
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
    report_with(
        &format!(r#"{{"payloadType": "USAGE", "units": "{units}"}}"#),
        intervals,
    )
}

fn report_with(descriptor: &str, intervals: &str) -> Report {
    serde_json::from_str(&format!(
        r#"{{"id": "r1", "eventID": "e1", "clientID": "ven-client-1", "clientName": "ven-1",
            "createdDateTime": "2026-03-14T02:00:00Z", "modificationDateTime": "2026-03-14T02:00:00Z",
            "payloadDescriptors": [{descriptor}],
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
fn labelled_usage_readings_are_read_as_unlabelled() {
    // The `openadr` crate's VEN runtime labels its report payloads.
    let r = report_with(
        r#"{"payloadType": "USAGE", "payloadLabel": "meter", "units": "KWH"}"#,
        r#"{"id": 0, "payloads": [{"type": "meter", "values": [3]}]},
           {"id": 1, "payloads": [{"type": "meter", "values": [4.2]}]}"#,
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

// ── Towards the VEN: `event` ────────────────────────────────────────────────

use flexibility::Power;
use proptest::prelude::*;
use wire::model::{EventRequest, ObjectId, Unit, Value};

fn program() -> ObjectId {
    ObjectId::new("site-caps").unwrap()
}

fn hour(h: i8) -> Window {
    let from = t("2026-03-14T00:00:00Z") + flexibility::jiff::SignedDuration::from_hours(h.into());
    Window::new(
        from,
        from + flexibility::jiff::SignedDuration::from_hours(1),
    )
    .unwrap()
}

/// `limits` of `event`, in memory and through the JSON the `openadr` crate writes.
fn read_back(e: &EventRequest) -> [Vec<Limit>; 2] {
    let read = |e: &EventRequest| {
        openadr::limits(e, None, day(), t("2026-03-14T00:00:00Z"), &vtn()).unwrap()
    };
    let json: EventRequest = serde_json::from_str(&serde_json::to_string(e).unwrap()).unwrap();
    [read(e), read(&json)]
}

#[test]
fn a_cap_goes_out_in_exact_kw_and_reads_back() {
    let cap = Limit::consumption_cap(hour(16), w!(250_001), vtn());
    let e = openadr::event(program(), std::slice::from_ref(&cap)).unwrap();
    let json = serde_json::to_value(&e).unwrap();
    assert_eq!(
        json["intervals"][0]["payloads"][0]["type"],
        "IMPORT_CAPACITY_LIMIT"
    );
    assert_eq!(
        json["intervals"][0]["payloads"][0]["values"][0].to_string(),
        "250.001"
    );
    assert_eq!(json["payloadDescriptors"][0]["units"], "KW");
    assert_eq!(json["intervalPeriod"]["duration"], "PT1H");
    assert_eq!(json["programID"], "site-caps");
    assert_eq!(read_back(&e), [vec![cap.clone()], vec![cap]]);
    // A whole number of kW is a JSON integer.
    let whole = openadr::event(
        program(),
        &[Limit::consumption_cap(hour(16), kw!(250), vtn())],
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(&whole).unwrap()["intervals"][0]["payloads"][0]["values"][0],
        250
    );
}

#[test]
fn a_feed_in_cap_is_an_export_limit_of_its_magnitude() {
    let cap = Limit::feed_in_cap(hour(12), kw!(4), vtn()).unwrap();
    let e = openadr::event(program(), std::slice::from_ref(&cap)).unwrap();
    let interval = &e.intervals.as_ref().unwrap()[0];
    assert_eq!(
        interval.payloads[0].value_type.as_str(),
        "EXPORT_CAPACITY_LIMIT"
    );
    assert_eq!(interval.payloads[0].values, [Value::Integer(4)]);
    let d = e.payload_descriptor("EXPORT_CAPACITY_LIMIT").unwrap();
    assert_eq!(d.units, Some(Unit::Kw));
    assert!(e.payload_descriptor("IMPORT_CAPACITY_LIMIT").is_none());
    assert_eq!(read_back(&e)[1], [cap]);
}

#[test]
fn contiguous_caps_share_the_period_and_others_carry_their_own() {
    let quarters: Vec<Limit> = (0..4)
        .map(|q| {
            let from =
                t("2026-03-14T16:00:00Z") + flexibility::jiff::SignedDuration::from_mins(15 * q);
            let w = Window::new(
                from,
                from + flexibility::jiff::SignedDuration::from_mins(15),
            )
            .unwrap();
            Limit::consumption_cap(w, Power::from_watts(100_000 + q), vtn())
        })
        .collect();
    let e = openadr::event(program(), &quarters).unwrap();
    assert!(e.interval_period.is_some());
    assert!(
        e.intervals
            .as_ref()
            .unwrap()
            .iter()
            .all(|i| i.interval_period.is_none())
    );
    assert_eq!(read_back(&e)[1], quarters);

    // A gap, an import and an export over one hour, and the order kept.
    let mixed = vec![
        Limit::consumption_cap(hour(18), kw!(50), vtn()),
        Limit::consumption_cap(hour(16), kw!(80), vtn()),
        Limit::feed_in_cap(hour(16), kw!(30), vtn()).unwrap(),
    ];
    let e = openadr::event(program(), &mixed).unwrap();
    assert!(e.interval_period.is_none());
    assert!(
        e.intervals
            .as_ref()
            .unwrap()
            .iter()
            .all(|i| i.interval_period.is_some())
    );
    assert_eq!(e.payload_descriptors.as_ref().unwrap().len(), 2);
    assert_eq!(read_back(&e), [mixed.clone(), mixed]);
}

#[test]
fn targets_name_and_report_descriptors_are_the_callers() {
    let e = openadr::event(
        program(),
        &[Limit::consumption_cap(hour(16), kw!(250), vtn())],
    )
    .unwrap();
    assert_eq!(e.targets, []);
    assert!(e.event_name.is_none() && e.report_descriptors.is_none());
    let named = e
        .clone()
        .with_targets(vec!["VEN_NAME:depot".parse().unwrap()]);
    assert_eq!(read_back(&named)[1], read_back(&e)[1]);
}

#[test]
fn what_a_capacity_limit_cannot_carry_is_refused() {
    let w = hour(16);
    let refused = |l: Limit| {
        matches!(
            openadr::event(program(), &[l]),
            Err(Error::Unrepresentable {
                field: "bounds",
                ..
            })
        )
    };
    assert!(refused(Limit::band(w, kw!(1), kw!(10), vtn()).unwrap()));
    assert!(refused(Limit::consumption_floor(w, kw!(1), vtn())));
    assert!(refused(Limit::feed_in_floor(w, kw!(1), vtn()).unwrap()));
    assert!(refused(Limit::consumption_cap(w, kw!(-1), vtn())));
    assert!(refused(Limit::new(w, Bounds::at_least(kw!(1)), vtn())));
    assert!(refused(Limit::new(w, Bounds::default(), vtn())));
    assert!(matches!(
        openadr::event(program(), &[]),
        Err(Error::Unrepresentable {
            field: "intervals",
            ..
        })
    ));
}

#[test]
fn a_kw_fraction_json_would_round_is_refused_and_whole_kw_of_any_size_is_written() {
    let w = hour(16);
    let at = |watts| {
        openadr::event(
            program(),
            &[Limit::consumption_cap(w, Power::from_watts(watts), vtn())],
        )
    };
    assert!(matches!(
        at(1_000_000_000_000_001),
        Err(Error::Unrepresentable {
            field: "IMPORT_CAPACITY_LIMIT",
            ..
        })
    ));
    for watts in [999_999_999_999_999, 9_000_000_000_000_000_000] {
        let e = at(watts).unwrap();
        assert_eq!(
            read_back(&e)[1][0].bounds().max(),
            Some(Power::from_watts(watts))
        );
    }
}

proptest! {
    /// Any list of caps OpenADR can carry goes out and reads back as itself, through JSON.
    #[test]
    fn caps_round_trip_through_json(
        caps in prop::collection::vec((0i64..=999_999_999_999_999, any::<bool>(), 0i64..96, 1i64..=8), 1..12),
        contiguous in any::<bool>(),
    ) {
        let start = t("2026-03-14T00:00:00Z");
        let mut next = start;
        let limits: Vec<Limit> = caps
            .iter()
            .map(|&(watts, feed_in, quarter, quarters)| {
                let len = flexibility::jiff::SignedDuration::from_mins(15 * if contiguous { 4 } else { quarters });
                let from = if contiguous { next } else { start + flexibility::jiff::SignedDuration::from_mins(15 * quarter) };
                next = from + len;
                let w = Window::new(from, from + len).unwrap();
                let p = Power::from_watts(watts);
                if feed_in { Limit::feed_in_cap(w, p, vtn()).unwrap() } else { Limit::consumption_cap(w, p, vtn()) }
            })
            .collect();
        let e = openadr::event(program(), &limits).unwrap();
        let len = |l: &Limit| l.window().from().duration_until(l.window().until());
        let shared = limits.windows(2).all(|p| {
            p[1].window().from() == p[0].window().until() && len(&p[1]) == len(&p[0])
        });
        prop_assert!(!contiguous || shared);
        prop_assert_eq!(e.interval_period.is_some(), shared);
        let [memory, json] = read_back(&e);
        prop_assert_eq!(&memory, &limits);
        prop_assert_eq!(&json, &limits);
    }
}

#[test]
fn a_window_is_written_as_a_vtn_writes_it() {
    let at = |from: &str, until: &str| {
        let e = openadr::event(
            program(),
            &[Limit::consumption_cap(
                Window::new(t(from), t(until)).unwrap(),
                kw!(1),
                vtn(),
            )],
        )
        .unwrap();
        (
            serde_json::to_value(&e).unwrap()["intervalPeriod"]["duration"]
                .as_str()
                .unwrap()
                .to_owned(),
            read_back(&e)[1][0].window(),
        )
    };
    assert_eq!(
        at("2026-03-14T16:00:00Z", "2026-03-14T16:15:00Z").0,
        "PT15M"
    );
    assert_eq!(
        at("2026-03-14T00:00:00Z", "2026-03-15T00:00:00Z").0,
        "PT24H"
    );
    let (text, w) = at("2026-03-14T16:00:00Z", "2026-03-14T17:30:00.5Z");
    assert_eq!(text, "PT1H30M0.5S");
    assert_eq!(
        w,
        Window::new(t("2026-03-14T16:00:00Z"), t("2026-03-14T17:30:00.5Z")).unwrap()
    );
}

#[test]
fn a_start_off_a_whole_second_is_refused() {
    // OpenADR 3 1.1.0 timestamps carry whole seconds; the cap would be published early.
    let w = Window::new(t("2026-03-14T16:00:00.5Z"), t("2026-03-14T17:00:00Z")).unwrap();
    let err = openadr::event(program(), &[Limit::consumption_cap(w, kw!(1), vtn())]).unwrap_err();
    let Error::Unrepresentable { field, value, .. } = &err else {
        panic!("{err}")
    };
    assert_eq!(*field, "start");
    assert!(value.contains("16:00:00.5"), "{value}");
}

/// audit-and-harden/SR-002: only measured energy is read as metered power.
#[test]
fn sr_032_002_a_forecast_is_not_a_measurement() {
    let read = |kind: &str| {
        let r = report_with(
            &format!(r#"{{"payloadType": "USAGE", "units": "KWH"{kind}}}"#),
            r#"{"id": 0, "payloads": [{"type": "USAGE", "values": [3]}]},
               {"id": 1, "payloads": [{"type": "USAGE", "values": [4.2]}]}"#,
        );
        let e = event(KW_IMPORT, TWO_CAPS);
        openadr::usage(
            &r.content,
            "meter-1",
            Some(&e.content),
            &hours(),
            Rounding::Exact,
        )
    };
    assert!(read("").is_ok());
    for kind in ["DIRECT_READ", "ESTIMATED", "SUMMED"] {
        let power = read(&format!(r#", "readingType": "{kind}""#)).unwrap();
        assert_eq!(power.values(), [kw!(3), kw!(4.2)], "{kind}");
    }
    for kind in [
        "FORECAST", "PEAK", "MEAN", "AVERAGE", "NORMAL", "ERROR", "X-OURS",
    ] {
        let err = read(&format!(r#", "readingType": "{kind}""#)).unwrap_err();
        assert!(
            matches!(&err, Error::Unrepresentable { field: "readingType", value, .. } if value == kind),
            "{kind}: {err}"
        );
    }
}
