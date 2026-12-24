//! Bugs found by review, each pinned by the input that triggered it.

mod common;

use common::{berlin, day, day_of, dso, fuse, win};
use flexibility::baseline::{self, Adjustment, XofY};
use flexibility::jiff::Timestamp;
use flexibility::jiff::civil::date;
use flexibility::jiff::tz::TimeZone;
use flexibility::{
    Bounds, Deviation, EnergyEnvelope, Envelope, Error, Grid, IspDuration, Level, Limit,
    MeasurementPoint, Power, Provenance, Schedule, Series, Settlement, Window, kw, kwh, settle,
};

fn settled_text() -> String {
    let g = Grid::new(
        Timestamp::UNIX_EPOCH,
        IspDuration::FIFTEEN_MINUTES,
        2,
        TimeZone::UTC,
    )
    .unwrap();
    let all = Window::new(g.start(), g.end()).unwrap();
    let b = baseline::dprognosis(
        &Schedule::new(Series::filled(g.clone(), kw!(10)), dso()),
        all,
    )
    .unwrap();
    settle(
        &b,
        &Series::filled(g.clone(), kw!(9)),
        &Series::filled(g, Deviation::from_watts(-2_000)),
        MeasurementPoint::ConnectionPoint,
    )
    .unwrap()
    .canonical()
}

/// A received text with `"count":0` underflowed `count - 1` in `Grid::numbered`.
#[test]
fn a_receipt_with_zero_isps_is_refused_not_panicked() {
    let bad = settled_text().replacen("\"count\":2", "\"count\":0", 1);
    assert!(matches!(
        Settlement::from_canonical(&bad, TimeZone::UTC),
        Err(Error::Receipt { .. })
    ));
}

/// Extreme lines overflowed inside the rule and surfaced as `Error::Overflow`, not a receipt
/// error naming the text.
#[test]
fn an_overflowing_receipt_line_is_a_receipt_error() {
    let bad = settled_text()
        .replacen("\"actual\":9000", "\"actual\":9223372036854775807", 1)
        .replacen("\"baseline\":10000", "\"baseline\":-9223372036854775808", 1);
    assert!(matches!(
        Settlement::from_canonical(&bad, TimeZone::UTC),
        Err(Error::Receipt { .. })
    ));
}

/// The ratio adjustment multiplied without a check and could wrap in release builds.
#[test]
fn an_extreme_ratio_adjustment_is_refused() {
    let target = day();
    let history: Vec<_> = (1..=2)
        .map(|d| Series::filled(day_of(date(2026, 11, d)), Power::from_watts(i64::MAX / 2)))
        .collect();
    let today = Series::filled(target.clone(), Power::from_watts(i64::MAX));
    let r = baseline::xofy(
        &target,
        win(17, 0, 19, 0),
        &history,
        Some(&today),
        XofY {
            x: 2,
            y: 2,
            adjustment: Adjustment::Ratio {
                window: 60,
                gap: 0,
                cap_percent: 1_000,
            },
        },
    );
    assert!(r.is_err(), "{r:?}");
}

/// Two level bounds that leave no level were accepted, and every plan then failed.
#[test]
fn contradictory_level_bounds_are_refused() {
    let g = day().slice(69..=70).unwrap();
    let e = EnergyEnvelope::new(Envelope::unbounded(g.clone()), kwh!(0))
        .level_at(g.end(), Level::at_least(kwh!(10)), dso())
        .unwrap();
    let err = e
        .level_at(g.end(), Level::at_most(kwh!(5)), fuse())
        .unwrap_err();
    assert!(matches!(err, Error::EmptyLevel { .. }), "{err}");
    assert_eq!(
        err.to_string(),
        "after ISP 70 (17:15–17:30 +01:00) no level is allowed: minimum 10 kWh is above maximum 5 kWh"
    );
    assert!(e.level_always(Level::at_most(kwh!(5)), fuse()).is_err());
}

/// History series that were not day grids (a noon start) were averaged into the wrong hours.
#[test]
fn xofy_refuses_history_that_is_not_a_day() {
    let noon = Grid::new(
        "2026-11-30T11:00:00Z".parse().unwrap(),
        IspDuration::FIFTEEN_MINUTES,
        96,
        berlin(),
    )
    .unwrap();
    let history = vec![
        Series::filled(day_of(date(2026, 11, 29)), kw!(1)),
        Series::filled(noon, kw!(2)),
    ];
    let r = baseline::xofy(
        &day(),
        win(17, 0, 19, 0),
        &history,
        None,
        XofY {
            x: 1,
            y: 2,
            adjustment: Adjustment::None,
        },
    );
    let err = r.unwrap_err();
    assert!(
        err.to_string()
            .contains("does not cover the target's local times"),
        "{err}"
    );
}

/// A history day labelled in UTC is still the Berlin day it covers.
#[test]
fn xofy_reads_history_dates_in_the_target_zone() {
    let utc_label = day_of(date(2026, 11, 30)).with_zone(TimeZone::UTC);
    let history = vec![
        Series::filled(day_of(date(2026, 11, 29)), kw!(1)),
        Series::filled(utc_label, kw!(2)),
    ];
    let b = baseline::xofy(
        &day(),
        win(17, 0, 19, 0),
        &history,
        None,
        XofY {
            x: 1,
            y: 2,
            adjustment: Adjustment::None,
        },
    )
    .unwrap();
    assert_eq!(
        b.series().values()[0],
        kw!(2),
        "2026-11-30 is a different day from 2026-11-29"
    );
}

/// A limit whose minimum is in force but whose maximum is shadowed was not listed at all.
#[test]
fn explain_lists_the_shadowed_side_of_a_limit() {
    let g = day();
    let evening = win(17, 0, 19, 0);
    let env = Envelope::unbounded(g)
        .apply(&Limit::new(
            evening,
            Bounds::new(Some(kw!(-3)), Some(kw!(11))).unwrap(),
            fuse(),
        ))
        .unwrap()
        .apply(&Limit::consumption_cap(evening, kw!(4.2), dso()))
        .unwrap();
    let why = env.explain(69).unwrap();
    assert_eq!(why.min_source.as_ref(), Some(&fuse()));
    assert_eq!(why.shadowed, [(Bounds::at_most(kw!(11)), fuse())]);
    let _: Provenance = dso();
}

// --- Round 5 review ------------------------------------------------------------------------------

/// A target slice on the day after DST ended (17:00–19:00) took history slices by ISP number:
/// on 2026-10-25 ISPs 69–76 are 16:00–18:00, so the wrong hours were averaged.
#[test]
fn xofy_lines_history_up_by_local_time_across_dst() {
    let target = day_of(date(2026, 10, 26)).slice(69..=76).unwrap();
    let event = Window::new(target.start(), target.end()).unwrap();
    let params = XofY {
        x: 1,
        y: 2,
        adjustment: Adjustment::None,
    };
    // By ISP number: refused, the hours differ.
    let by_number = vec![
        Series::filled(day_of(date(2026, 10, 25)).slice(69..=76).unwrap(), kw!(10)),
        Series::filled(day_of(date(2026, 10, 24)).slice(69..=76).unwrap(), kw!(5)),
    ];
    assert!(baseline::xofy(&target, event, &by_number, None, params).is_err());
    // By local time (17:00–19:00 is ISPs 73–80 on the 100-quarter-hour day): accepted.
    let by_hour = vec![
        Series::filled(day_of(date(2026, 10, 25)).slice(73..=80).unwrap(), kw!(10)),
        Series::filled(day_of(date(2026, 10, 24)).slice(69..=76).unwrap(), kw!(5)),
    ];
    let b = baseline::xofy(&target, event, &by_hour, None, params).unwrap();
    assert_eq!(b.series().values()[0], kw!(10));
    // A full DST day against full normal days cannot line up: refused, with the remedy.
    let full = vec![
        Series::filled(day_of(date(2026, 10, 24)), kw!(1)),
        Series::filled(day_of(date(2026, 10, 23)), kw!(1)),
    ];
    let err = baseline::xofy(
        &day_of(date(2026, 10, 25)),
        win(17, 0, 19, 0),
        &full,
        None,
        params,
    );
    assert!(
        err.unwrap_err()
            .to_string()
            .contains("give the event's hours only")
    );
}

/// "5.0 W" and "1.0000 kW" are whole watts and were refused.
#[test]
fn trailing_zeros_are_whole_watts() {
    assert_eq!("5.0 W".parse::<Power>().unwrap(), Power::from_watts(5));
    assert_eq!(
        "1.0000 kW".parse::<Power>().unwrap(),
        Power::from_watts(1_000)
    );
    assert_eq!(kw!(1.0000), Power::from_watts(1_000));
    assert!("5.01 W".parse::<Power>().is_err());
    assert!("1.00001 kW".parse::<Power>().is_err());
}

// --- Round 4 review (specs 010–012) ----------------------------------------------------------

#[cfg(feature = "openadr")]
mod openadr_review {
    use flexibility::jiff::Timestamp;
    use flexibility::jiff::tz::TimeZone;
    use flexibility::openadr::{self, wire};
    use flexibility::{Error, Grid, IspDuration, Provenance, Rounding, Window};
    use wire::model::{Event, Report};

    fn t(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn event(period: &str, payloads: &str) -> Event {
        serde_json::from_str(&format!(
            r#"{{"id": "e1", "programID": "p1",
                "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
                "payloadDescriptors": [{{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}}],
                "intervalPeriod": {period}, "intervals": [{{"id": 0, "payloads": [{payloads}]}}]}}"#
        ))
        .unwrap()
    }

    fn limits(e: &Event) -> Result<Vec<flexibility::Limit>, Error> {
        let day = Window::new(t("2026-03-14T00:00:00Z"), t("2026-03-15T00:00:00Z")).unwrap();
        let p = Provenance::new("vtn.example", "e1", t("2026-03-14T00:00:00Z"));
        openadr::limits(&e.content, None, day, t("2026-03-14T00:00:00Z"), &p)
    }

    const CAP: &str = r#"{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}"#;

    /// A negative randomizeStart shortened the cap to half its interval.
    #[test]
    fn a_negative_randomization_is_refused() {
        let e = event(
            r#"{"start": "2026-03-14T00:00:00Z", "duration": "PT1H", "randomizeStart": "-PT30M"}"#,
            CAP,
        );
        assert!(matches!(
            limits(&e),
            Err(Error::Unrepresentable {
                field: "randomizeStart",
                ..
            })
        ));
    }

    /// A second, stricter cap in the same interval was silently dropped.
    #[test]
    fn two_caps_in_one_interval_are_refused() {
        let both = format!(r#"{CAP}, {{"type": "IMPORT_CAPACITY_LIMIT", "values": [3]}}"#);
        let e = event(
            r#"{"start": "2026-03-14T00:00:00Z", "duration": "PT1H"}"#,
            &both,
        );
        assert!(limits(&e).is_err());
    }

    fn report(resources: &str) -> Report {
        serde_json::from_str(&format!(
            r#"{{"id": "r1", "eventID": "e1", "clientID": "ven-client-1", "clientName": "ven-1",
                "createdDateTime": "2026-03-14T02:00:00Z", "modificationDateTime": "2026-03-14T02:00:00Z",
                "payloadDescriptors": [{{"payloadType": "USAGE", "units": "KWH"}}],
                "resources": [{resources}]}}"#
        ))
        .unwrap()
    }

    fn resource(name: &str, payloads: &str) -> String {
        format!(
            r#"{{"resourceName": "{name}", "intervalPeriod": {{"start": "2026-03-14T00:00:00Z", "duration": "PT1H"}},
                "intervals": [{{"id": 0, "payloads": [{payloads}]}}]}}"#
        )
    }

    fn hour() -> Grid {
        Grid::new(
            t("2026-03-14T00:00:00Z"),
            IspDuration::from_minutes(60).unwrap(),
            1,
            TimeZone::UTC,
        )
        .unwrap()
    }

    /// Two USAGE payloads in one interval, or two resources of one name: the first was read.
    #[test]
    fn a_doubled_reading_or_resource_is_refused() {
        let two = resource(
            "m",
            r#"{"type": "USAGE", "values": [1]}, {"type": "USAGE", "values": [9]}"#,
        );
        assert!(
            openadr::usage(&report(&two).content, "m", None, &hour(), Rounding::Exact).is_err()
        );
        let one = resource("m", r#"{"type": "USAGE", "values": [1]}"#);
        let twice = format!("{one}, {one}");
        assert!(
            openadr::usage(&report(&twice).content, "m", None, &hour(), Rounding::Exact).is_err()
        );
        assert!(openadr::usage(&report(&one).content, "m", None, &hour(), Rounding::Exact).is_ok());
    }

    /// -0.0004 kWh rounded to 0 W before the sign was checked.
    #[test]
    fn a_small_negative_reading_is_refused_before_rounding() {
        let r = report(&resource("m", r#"{"type": "USAGE", "values": [-0.0004]}"#));
        let err =
            openadr::usage(&r.content, "m", None, &hour(), Rounding::HalfAwayFromZero).unwrap_err();
        assert!(err.to_string().contains("negative"), "{err}");
    }

    /// An open-ended reading was an `EmptyWindow`, not the documented refusal.
    #[test]
    fn an_open_ended_reading_is_not_one_isp() {
        let r = report(
            r#"{"resourceName": "m", "intervalPeriod": {"start": "2026-03-14T00:00:00Z", "duration": "P9999Y"},
                "intervals": [{"id": 0, "payloads": [{"type": "USAGE", "values": [1]}]}]}"#,
        );
        assert!(matches!(
            openadr::usage(&r.content, "m", None, &hour(), Rounding::Exact),
            Err(Error::Unrepresentable {
                field: "intervalPeriod",
                ..
            })
        ));
    }
}

#[cfg(feature = "s2")]
mod s2_review {
    use flexibility::jiff::Timestamp;
    use flexibility::jiff::tz::TimeZone;
    use flexibility::s2::{self, wire};
    use flexibility::{Grid, IspDuration, Provenance, Rounding};
    use wire::types::ppbc::{PowerSequence, PowerSequenceElement};
    use wire::types::{CommodityQuantity, Duration, Id, PowerForecastValue};

    fn plan(watts: f64, rounding: Rounding) -> Result<Vec<i64>, flexibility::Error> {
        let start: Timestamp = "2026-12-01T16:00:00Z".parse().unwrap();
        let grid = Grid::new(start, IspDuration::FIFTEEN_MINUTES, 1, TimeZone::UTC).unwrap();
        let seq = PowerSequence {
            id: Id::new_const("seq-1"),
            elements: vec![PowerSequenceElement {
                duration: Duration::from_secs(900),
                power_values: vec![PowerForecastValue::expected(
                    watts,
                    CommodityQuantity::ElectricPowerL1,
                )],
            }],
            is_interruptible: false,
            max_pause_before: None,
            abnormal_condition_only: false,
        };
        let p = Provenance::new("ems.example", "seq-1", start);
        s2::schedule(
            &seq,
            CommodityQuantity::ElectricPowerL1,
            start,
            &grid,
            rounding,
            p,
        )
        .map(|s| s.series().values().iter().map(|v| v.watts()).collect())
    }

    /// 1e-40 W with a named rounding was refused for "more digits"; it is 0 W.
    #[test]
    fn a_tiny_value_rounds_to_zero_when_asked() {
        assert_eq!(plan(1e-40, Rounding::HalfAwayFromZero).unwrap(), [0]);
        assert!(plan(1e-40, Rounding::Exact).is_err());
    }

    /// 1e300 was refused with a 301-character text and the wrong reason.
    #[test]
    fn a_huge_value_is_out_of_range_in_a_short_message() {
        let err = plan(1e300, Rounding::HalfAwayFromZero)
            .unwrap_err()
            .to_string();
        assert!(
            err.contains("outside the range of watts") && err.len() < 120,
            "{err}"
        );
    }
}

/// An mbma@1 baseline over the after-window alone was accepted and read the order's reduced
/// ISPs as "before": 4.5 kWh of rebound instead of 2.
#[test]
fn a_rebound_baseline_must_cover_the_order() {
    use flexibility::baseline::Mbma;
    use flexibility::jiff::civil::time;
    let grid = day();
    let measured = Series::new(
        grid.clone(),
        grid.numbers()
            .map(|isp| match isp {
                69..=76 => kw!(4.5),
                77..=80 => kw!(9),
                _ => kw!(7),
            })
            .collect(),
    )
    .unwrap();
    let evening = grid.window(time(17, 0, 0, 0), time(19, 0, 0, 0)).unwrap();
    let after = grid.window(time(19, 0, 0, 0), time(20, 0, 0, 0)).unwrap();
    let mbma = Mbma { n: 4, gap: 1 };
    let actual = measured.over(evening).unwrap();
    let ordered = Series::filled(actual.grid().clone(), Deviation::from_watts(-3_000));
    let s = settle(
        &baseline::mbma(&measured, evening, mbma).unwrap(),
        &actual,
        &ordered,
        MeasurementPoint::ConnectionPoint,
    )
    .unwrap();
    let alone = baseline::mbma(&measured, after, mbma).unwrap();
    let err = s
        .rebound(
            &alone,
            &measured.over(after).unwrap(),
            MeasurementPoint::ConnectionPoint,
        )
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("compute it over the order and the window together"),
        "{err}"
    );
    let through = Window::new(evening.from(), after.until()).unwrap();
    let ok = s
        .rebound(
            &baseline::mbma(&measured, through, mbma).unwrap(),
            &measured.over(after).unwrap(),
            MeasurementPoint::ConnectionPoint,
        )
        .unwrap();
    assert_eq!(ok.total(), kwh!(2));
}

/// A store starting at 20 kWh with a 9 kWh capacity was not reported.
#[test]
fn an_initial_level_outside_an_always_level_is_refused() {
    let night = day().slice(1..=4).unwrap();
    let e = EnergyEnvelope::new(Envelope::unbounded(night), kwh!(20));
    let err = e.level_always(Level::at_most(kwh!(9)), fuse()).unwrap_err();
    assert!(matches!(err, Error::InitialLevel { .. }), "{err}");
    assert!(err.hint().is_some());
}

#[cfg(feature = "iec104")]
mod iec104_review {
    use flexibility::iec104::{self, Direction, Point, Scale, wire};
    use flexibility::{Provenance, Rounding, Window, w};
    use wire::types::{Normalized, SetpointFloat, SetpointNormalized};

    fn read(
        s: impl Into<iec104::Setpoint>,
        point: Point,
        rounding: Rounding,
    ) -> Result<flexibility::Limit, flexibility::Error> {
        let window = Window::new(
            "2026-12-01T16:00:00Z".parse().unwrap(),
            "2026-12-01T17:00:00Z".parse().unwrap(),
        )
        .unwrap();
        iec104::limit(
            s,
            point,
            window,
            rounding,
            Provenance::new("tso.example", "IOA 1", window.from()),
        )
    }

    /// −0.4 W (and a normalized −1 step) rounded to a 0 W cap instead of being refused.
    #[test]
    fn a_small_negative_set_point_is_refused_before_rounding() {
        let unit = Point {
            direction: Direction::Consumption,
            scale: Scale::Float { unit: w!(1) },
        };
        assert!(read(SetpointFloat::new(-0.4), unit, Rounding::TowardZero).is_err());
        let ten = Point {
            direction: Direction::FeedIn,
            scale: Scale::Normalized { full_scale: w!(10) },
        };
        assert!(
            read(
                SetpointNormalized::new(Normalized(-1)),
                ten,
                Rounding::TowardZero
            )
            .is_err()
        );
    }

    /// A subnormal float was refused for "not whole watts" even with a rounding named.
    #[test]
    fn a_tiny_float_is_zero_when_a_rounding_is_named() {
        let unit = Point {
            direction: Direction::Consumption,
            scale: Scale::Float { unit: w!(1) },
        };
        assert_eq!(
            read(SetpointFloat::new(1e-40), unit, Rounding::TowardZero)
                .unwrap()
                .bounds()
                .max(),
            Some(w!(0))
        );
        assert!(read(SetpointFloat::new(1e-40), unit, Rounding::Exact).is_err());
    }
}

#[cfg(feature = "cls")]
#[test]
fn a_sub_second_instant_names_the_real_reason() {
    use flexibility::{Limit, Window, kw};
    let window = Window::new(
        "2026-12-01T16:00:00Z".parse().unwrap(),
        "2026-12-02T00:00:00Z".parse().unwrap(),
    )
    .unwrap();
    let cap = Limit::consumption_cap(window, kw!(4.2), dso());
    let err =
        flexibility::cls::control(&cap, "2026-12-01T16:00:00.5Z".parse().unwrap()).unwrap_err();
    assert!(
        err.to_string()
            .contains("whole number of seconds from the instant given"),
        "{err}"
    );
}

/// Parse errors quoted the text received as it came: a terminal escape or a line break in a
/// power, digest or method id reached the message (found by the Python package's SR-003 test).
#[test]
fn parse_errors_escape_control_characters() {
    let messages = [
        "4\n kW".parse::<Power>().unwrap_err().to_string(),
        "sha256:\u{1b}[2J"
            .parse::<flexibility::Digest>()
            .unwrap_err()
            .to_string(),
        "mbma\r@1"
            .parse::<baseline::MethodId>()
            .unwrap_err()
            .to_string(),
    ];
    for m in messages {
        assert!(!m.chars().any(char::is_control), "{m:?}");
    }
}
