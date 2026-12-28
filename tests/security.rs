//! One test per security requirement of the threat model.

mod common;

use common::{at, day, day_of, dso, fuse, win};
use flexibility::jiff::civil::date;
use flexibility::jiff::tz::TimeZone;
use flexibility::{
    Bounds, Envelope, Error, Grid, IspDuration, Limit, MAX_ISPS, Power, Schedule, Series, Window,
};

fn w(watts: i64) -> Power {
    Power::from_watts(watts)
}

/// units-and-shapes/SR-001: combining never widens, in either order.
#[test]
fn sr_001_combination_never_widens() {
    let a = Envelope::unbounded(day())
        .apply(&Limit::new(
            win(16, 0, 20, 0),
            Bounds::new(Some(w(-2_000)), Some(w(9_000))).unwrap(),
            fuse(),
        ))
        .unwrap();
    let b = Envelope::unbounded(day())
        .apply(&Limit::new(
            win(17, 0, 19, 0),
            Bounds::new(Some(w(-5_000)), Some(w(4_200))).unwrap(),
            dso(),
        ))
        .unwrap();
    for c in [a.combine(&b).unwrap(), b.combine(&a).unwrap()] {
        for isp in 1..=96 {
            let (ab, bb, cb) = (
                a.bounds(isp).unwrap(),
                b.bounds(isp).unwrap(),
                c.bounds(isp).unwrap(),
            );
            for side in [ab, bb] {
                if let Some(max) = side.max() {
                    assert!(cb.max().is_some_and(|m| m <= max), "ISP {isp}: max widened");
                }
                if let Some(min) = side.min() {
                    assert!(cb.min().is_some_and(|m| m >= min), "ISP {isp}: min widened");
                }
            }
        }
        assert_eq!(
            c.bounds(70).unwrap(),
            Bounds::new(Some(w(-2_000)), Some(w(4_200))).unwrap()
        );
    }
}

/// units-and-shapes/SR-001: a window overlapping an ISP partly constrains it.
#[test]
fn sr_001_partial_overlap_constrains() {
    let cap = Limit::consumption_cap(win(17, 5, 17, 20), w(1_000), dso());
    let env = Envelope::unbounded(day()).apply(&cap).unwrap();
    assert_eq!(env.bounds(69).unwrap().max(), Some(w(1_000)), "17:00 ISP");
    assert_eq!(env.bounds(70).unwrap().max(), Some(w(1_000)), "17:15 ISP");
}

/// units-and-shapes/SR-002: an empty range fails, naming the ISP and both bounds.
#[test]
fn sr_002_empty_range_is_never_resolved() {
    let max = Limit::consumption_cap(win(17, 15, 17, 30), w(1_000), dso());
    let min = Limit::new(win(17, 15, 17, 30), Bounds::at_least(w(2_000)), fuse());
    for (first, second) in [(&max, &min), (&min, &max)] {
        let err = Envelope::unbounded(day())
            .apply(first)
            .unwrap()
            .apply(second)
            .unwrap_err();
        let Error::EmptyRange { isp, min, max } = err else {
            panic!("expected EmptyRange, got {err}")
        };
        assert_eq!((isp.isp(), min, max), (70, w(2_000), w(1_000)));
    }
    assert!(Bounds::new(Some(w(2_000)), Some(w(1_000))).is_err());
}

/// units-and-shapes/SR-003: overflow fails, and direction comes from the constructors.
#[test]
fn sr_003_checked_power() {
    assert!(matches!(
        w(i64::MAX).checked_add(w(1)),
        Err(Error::Overflow { .. })
    ));
    assert!(matches!(
        w(i64::MIN).checked_neg(),
        Err(Error::Overflow { .. })
    ));
    assert!(matches!(
        w(i64::MIN).checked_sub(w(1)),
        Err(Error::Overflow { .. })
    ));
    let f = Power::feed_in(500).unwrap();
    assert_eq!(f.watts(), -500);
    assert_eq!(f.direction(), flexibility::Direction::FeedIn);
    assert!(Power::consumption(u64::MAX).is_err());
}

/// units-and-shapes/SR-004: values on different grids are refused; DST counts are right.
#[test]
fn sr_004_grids_must_match() {
    let today = Envelope::unbounded(day());
    let tomorrow = day_of(date(2026, 12, 2));
    let plan = Schedule::new(Series::filled(tomorrow.clone(), w(0)), dso());
    assert!(matches!(
        plan.check(&today),
        Err(Error::GridMismatch { .. })
    ));
    assert!(matches!(
        today.combine(&Envelope::unbounded(tomorrow)),
        Err(Error::GridMismatch { .. })
    ));
    let hourly = Grid::day(
        date(2026, 12, 1),
        &common::berlin(),
        IspDuration::from_minutes(60).unwrap(),
    )
    .unwrap();
    assert!(today.combine(&Envelope::unbounded(hourly)).is_err());
    assert_eq!(day_of(date(2026, 3, 29)).count(), 92);
    assert_eq!(day_of(date(2026, 10, 25)).count(), 100);
}

/// units-and-shapes/SR-005: a grid above the cap is refused before allocation.
#[test]
fn sr_005_grid_cap() {
    let isp = IspDuration::from_minutes(1).unwrap();
    assert_eq!(
        Grid::new(at(0, 0), isp, MAX_ISPS + 1, TimeZone::UTC).unwrap_err(),
        Error::GridSize {
            count: u64::from(MAX_ISPS) + 1
        }
    );
    assert!(Grid::new(at(0, 0), isp, u32::MAX, TimeZone::UTC).is_err());
    // The largest grid is accepted and usable.
    let year = Grid::new(at(0, 0), isp, MAX_ISPS, TimeZone::UTC).unwrap();
    assert_eq!(
        Envelope::unbounded(year).bounds(MAX_ISPS),
        Some(Bounds::UNBOUNDED)
    );
}

/// units-and-shapes/SR-006: extreme values return errors, never panic. The generated cases
/// are in tests/properties.rs; these are the hand-picked edges.
#[test]
fn sr_006_edges_do_not_panic() {
    let far = flexibility::jiff::Timestamp::MAX;
    let near = flexibility::jiff::Timestamp::MIN;
    assert!(Grid::new(far, IspDuration::FIFTEEN_MINUTES, 1, TimeZone::UTC).is_err());
    assert!(Grid::new(near, IspDuration::FIFTEEN_MINUTES, 1, TimeZone::UTC).is_ok());
    assert!(
        Grid::day(
            date(9999, 12, 31),
            &common::berlin(),
            IspDuration::FIFTEEN_MINUTES
        )
        .is_err()
    );
    let grid = day();
    assert_eq!(grid.isps(Window::new(near, far).unwrap()), Some(1..=96));
    assert_eq!(grid.isp_at(far), None);
    assert_eq!(grid.isp_at(near), None);
    assert_eq!(grid.interval(u32::MAX), None);
    let env = Envelope::unbounded(grid);
    assert_eq!(env.bounds(0), None);
    assert_eq!(env.max_source(u32::MAX), None);
    let lim = Limit::new(
        Window::new(near, far).unwrap(),
        Bounds::new(Some(w(i64::MIN)), Some(w(i64::MAX))).unwrap(),
        dso(),
    );
    assert!(env.apply(&lim).is_ok());
}

/// units-and-shapes/SR-007: per-ISP provenance of the binding bound, every input kept once.
#[test]
fn sr_007_provenance_per_isp() {
    let fuse_cap = Limit::consumption_cap(win(0, 0, 23, 0), w(11_000), fuse());
    let dso_cap = Limit::consumption_cap(win(17, 0, 19, 0), w(4_200), dso());
    let a = Envelope::unbounded(day()).apply(&fuse_cap).unwrap();
    let b = Envelope::unbounded(day()).apply(&dso_cap).unwrap();
    let c = a.combine(&b).unwrap().combine(&b).unwrap();
    assert_eq!(c.provenances(), &[fuse(), dso()], "each provenance once");
    assert_eq!(
        c.max_source(70),
        Some(&dso()),
        "the stricter limit names itself"
    );
    assert_eq!(c.max_source(10), Some(&fuse()));
}

// --- 002 ergonomics-and-explain ----------------------------------------------------------------

use flexibility::jiff::civil::time;
use flexibility::{Deviation, Energy, Guarantee, Provenance, kw};

/// ergonomics-and-explain/SR-001: skipped and repeated local times are refused, never guessed.
#[test]
fn sr_002_001_gaps_and_folds_are_refused() {
    for (d, t, word) in [
        (date(2026, 3, 29), time(2, 30, 0, 0), "skipped"),
        (date(2026, 10, 25), time(2, 30, 0, 0), "ambiguous"),
    ] {
        let grid = day_of(d);
        for err in [
            grid.local(t).unwrap_err(),
            grid.window(t, time(5, 0, 0, 0)).unwrap_err(),
            grid.window(time(0, 0, 0, 0), t).unwrap_err(),
        ] {
            assert!(
                matches!(&err, Error::LocalTime { time, reason, .. } if *time == t && reason.starts_with(word)),
                "{err}"
            );
        }
    }
}

/// ergonomics-and-explain/SR-002: power text is exact or refused; display round-trips.
#[test]
fn sr_002_002_power_text_is_exact_or_refused() {
    for bad in ["4.0001 kW", "4 kWh", "4,2 kW", "1e3 W", "4.2 kw", ""] {
        assert!(
            matches!(bad.parse::<Power>(), Err(Error::ParsePower { .. })),
            "{bad}"
        );
    }
    for watts in [
        0,
        1,
        -1,
        999,
        1_000,
        4_200,
        -3_300,
        1_500_000,
        i64::MAX,
        i64::MIN,
    ] {
        let p = Power::from_watts(watts);
        assert_eq!(p.to_string().parse::<Power>().unwrap(), p, "{p}");
        let d = Deviation::from_watts(watts);
        assert_eq!(d.to_string().parse::<Deviation>().unwrap(), d, "{d}");
    }
}

/// ergonomics-and-explain/SR-003: a guarantee holds through apply and combine, in either order.
#[test]
fn sr_002_003_guarantees_hold_on_every_path() {
    let rule = Provenance::new("bnetza", "§ 14a minimum", at(0, 0));
    let g = Guarantee::consumption(win(0, 0, 23, 45), kw!(4.2), rule.clone()).unwrap();
    let guaranteed = Envelope::unbounded(day()).guarantee(&g).unwrap();
    let cap = Limit::consumption_cap(win(17, 0, 19, 0), kw!(3), dso());
    let capped = Envelope::unbounded(day()).apply(&cap).unwrap();
    for err in [
        guaranteed.apply(&cap).unwrap_err(),
        guaranteed.combine(&capped).unwrap_err(),
        capped.combine(&guaranteed).unwrap_err(),
        capped.guarantee(&g).unwrap_err(),
    ] {
        let Error::GuaranteeBreached(b) = &err else {
            panic!("{err}")
        };
        assert_eq!(b.isp.isp(), 69);
        assert_eq!((&b.limit, &b.guarantee), (&dso(), &rule));
    }
}

/// ergonomics-and-explain/SR-004: deviations are their own type; headroom is signed.
#[test]
fn sr_002_004_absolute_and_relative_do_not_mix() {
    let d = kw!(4.1).deviation_from(kw!(7.4)).unwrap();
    assert_eq!(d.to_string(), "-3.3 kW");
    assert_eq!(kw!(7.4).checked_add_deviation(d).unwrap(), kw!(4.1));
    let env = Envelope::unbounded(day())
        .apply(&Limit::consumption_cap(win(17, 0, 19, 0), kw!(4.2), dso()))
        .unwrap();
    let room = env
        .headroom(&Schedule::new(Series::filled(day(), kw!(2)), dso()))
        .unwrap();
    assert_eq!(room.get(69).unwrap().up, Some(Deviation::from_watts(2_200)));
}

/// ergonomics-and-explain/SR-005: explanations name each bound's source and every other limit.
#[test]
fn sr_002_005_explanations_attribute_correctly() {
    let agr = Provenance::new("agr.example", "plan-7", at(12, 0));
    let env = Envelope::unbounded(day())
        .apply(&Limit::consumption_cap(win(0, 0, 23, 0), kw!(11), fuse()))
        .unwrap()
        .apply(&Limit::consumption_cap(win(17, 0, 19, 0), kw!(4.2), dso()))
        .unwrap()
        .apply(&Limit::consumption_cap(
            win(16, 0, 20, 0),
            kw!(7.4),
            agr.clone(),
        ))
        .unwrap();
    let why = env.explain(69).unwrap();
    assert_eq!(why.max_source, Some(dso()));
    let shadowed: Vec<_> = why.shadowed.iter().map(|(_, p)| p.clone()).collect();
    assert_eq!(shadowed, vec![fuse(), agr]);
}

/// ergonomics-and-explain/SR-006: over-long power text is refused before parsing.
#[test]
fn sr_002_006_long_text_is_refused_first() {
    let long = "9".repeat(1_000_000) + " W";
    let err = long.parse::<Power>().unwrap_err();
    assert_eq!(
        err,
        Error::ParsePower {
            text: format!("{} bytes", long.len()),
            reason: "longer than 64 bytes"
        }
    );
}

/// ergonomics-and-explain/SR-007: energy and deviations never wrap or panic.
#[test]
fn sr_002_007_energy_and_deviation_are_checked() {
    let max = Power::from_watts(i64::MAX);
    assert!(
        max.energy(IspDuration::from_minutes(1440).unwrap())
            .is_err()
    );
    assert!(Energy::from_wh(i64::MAX).is_err());
    assert!(
        Energy::from_watt_seconds(i64::MAX)
            .checked_add(Energy::from_watt_seconds(1))
            .is_err()
    );
    assert!(
        Power::from_watts(i64::MIN)
            .deviation_from(Power::from_watts(1))
            .is_err()
    );
    assert!(Deviation::from_watts(i64::MIN).checked_neg().is_err());
    let full = Series::filled(day(), max);
    assert!(full.energy().is_err());
    assert_eq!(day().label(u32::MAX), None);
}

/// ergonomics-and-explain/SR-008: feature 002 added no runtime dependency (003 added sha2, see
/// `sr_003_008_only_sha2_is_new`).
#[test]
fn sr_002_008_no_new_runtime_dependency() {
    let manifest = include_str!("../Cargo.toml");
    let deps = manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|rest| rest.split("\n[").next())
        .unwrap_or_default();
    let names: Vec<&str> = deps
        .lines()
        .filter(|l| {
            !l.trim_start().starts_with('#') && l.contains('=') && !l.contains("optional = true")
        })
        .filter_map(|l| l.split('=').next().map(str::trim))
        .filter(|n| *n != "sha2")
        .collect();
    assert_eq!(names, vec!["jiff"], "runtime dependencies: {names:?}");
}

// --- 003 baselines-and-settlement ---------------------------------------------------------------

use flexibility::baseline::{self, Adjustment, Mbma, XofY};
use flexibility::{Digest, settle};

fn uftp_rows(actuals: &[i64], base: i64, order: i64) -> Vec<(i64, i64)> {
    let g = Grid::new(
        flexibility::jiff::Timestamp::UNIX_EPOCH,
        IspDuration::FIFTEEN_MINUTES,
        u32::try_from(actuals.len()).unwrap(),
        TimeZone::UTC,
    )
    .unwrap();
    let all = Window::new(g.start(), g.end()).unwrap();
    let declared = Schedule::new(Series::filled(g.clone(), w(base)), dso());
    let b = baseline::dprognosis(&declared, all).unwrap();
    let actual = Series::new(g.clone(), actuals.iter().map(|&a| w(a)).collect()).unwrap();
    let ordered = Series::filled(g, Deviation::from_watts(order));
    settle(
        &b,
        &actual,
        &ordered,
        flexibility::MeasurementPoint::ConnectionPoint,
    )
    .unwrap()
    .lines()
    .iter()
    .map(|l| (l.delivered.watts(), l.deficiency.watts()))
    .collect()
}

/// baselines-and-settlement/SR-001: capped delivery, single-sided deficiency, mirrored signs.
#[test]
fn sr_003_001_settlement_follows_uftp() {
    let m = 1_000_000;
    let rows = uftp_rows(&[7 * m, 8 * m, 9 * m, 10 * m, 11 * m], 10 * m, -2 * m);
    assert_eq!(
        rows,
        [(-2 * m, 0), (-2 * m, 0), (-m, m), (0, 2 * m), (0, 3 * m)]
    );
    let mirrored = uftp_rows(&[-7 * m, -8 * m, -9 * m, -10 * m, -11 * m], -10 * m, 2 * m);
    let flipped: Vec<_> = rows.iter().map(|&(d, f)| (-d, f)).collect();
    assert_eq!(mirrored, flipped);
}

/// baselines-and-settlement/SR-002: the snapshot suite exists and covers every method id.
#[test]
fn sr_003_002_every_method_has_a_snapshot() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/snapshots");
    for method in flexibility::MethodId::ALL {
        assert!(dir.join(format!("{method}.json")).is_file(), "{method}");
    }
}

/// baselines-and-settlement/SR-003: the canonical text is unambiguous and any SHA-256 tool
/// reproduces the digest.
#[test]
fn sr_003_003_canonical_text_is_injective_and_reproducible() {
    let tricky = Provenance::new("a\"b\\c\nd\u{1}é", "r\te", at(0, 0));
    let plan = Schedule::new(Series::filled(day(), w(1)), tricky);
    let b = baseline::schedule(&plan, win(17, 0, 19, 0)).unwrap();
    let text = b.canonical();
    assert!(text.contains(r#""issuer":"a\"b\\c\nd\u0001é""#), "{text}");
    assert!(text.contains(r#""reference":"r\te""#), "{text}");
    let other = Schedule::new(Series::filled(day(), w(2)), dso());
    assert_ne!(
        baseline::schedule(&other, win(17, 0, 19, 0))
            .unwrap()
            .digest(),
        b.digest()
    );
    assert_eq!(
        Digest::of(b"abc").to_string(),
        "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    let file = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("baseline.json");
    std::fs::write(&file, &text).unwrap();
    let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/digest.sh");
    let out = std::process::Command::new("bash")
        .arg(script)
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8(out.stdout).unwrap().trim(),
        b.digest().to_string()
    );
}

/// baselines-and-settlement/SR-004: windows end before the event, ties are fixed, caps hold.
#[test]
fn sr_003_004_methods_resist_gaming() {
    let mut values = vec![w(5_000); 96];
    values[67] = w(50_000); // ISP 68, the ISP just before 17:00
    let measured = Series::new(day(), values).unwrap();
    let b = baseline::mbma(&measured, win(17, 0, 19, 0), Mbma { n: 4, gap: 1 }).unwrap();
    assert_eq!(b.series().values()[0], w(5_000));

    let same = |d| Series::filled(day_of(date(2026, 11, d)), w(5_000));
    let p = XofY {
        x: 1,
        y: 2,
        adjustment: Adjustment::None,
    };
    for order in [[same(20), same(21)], [same(21), same(20)]] {
        let b = baseline::xofy(&day(), win(17, 0, 19, 0), &order, None, p).unwrap();
        let baseline::Derivation::XofY { days, .. } = b.derivation() else {
            panic!()
        };
        assert_eq!(days, &[date(2026, 11, 21)]);
    }

    let today = Series::filled(day(), w(6_000));
    let capped = XofY {
        x: 2,
        y: 2,
        adjustment: Adjustment::Additive {
            window: 2,
            gap: 1,
            cap: Some(w(500)),
        },
    };
    let b = baseline::xofy(
        &day(),
        win(17, 0, 19, 0),
        &[same(20), same(21)],
        Some(&today),
        capped,
    )
    .unwrap();
    assert_eq!(b.series().values()[0], w(5_500));
}

/// baselines-and-settlement/SR-005: insufficient or inconsistent history is refused by name.
#[test]
fn sr_003_005_insufficient_history_is_refused() {
    let days: Vec<_> = (21..=29)
        .map(|d| Series::filled(day_of(date(2026, 11, d)), w(1)))
        .collect();
    let err = baseline::xofy(
        &day(),
        win(17, 0, 19, 0),
        &days,
        None,
        XofY {
            x: 5,
            y: 10,
            adjustment: Adjustment::None,
        },
    )
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("needs y = 10 comparable days, got 9"),
        "{err}"
    );
    let measured = Series::filled(day(), w(1));
    let err = baseline::mbma(&measured, win(0, 15, 1, 0), Mbma { n: 4, gap: 1 }).unwrap_err();
    assert!(matches!(err, Error::Method { .. }), "{err}");
    let zero: Vec<_> = (20..=21)
        .map(|d| Series::filled(day_of(date(2026, 11, d)), w(0)))
        .collect();
    let ratio = XofY {
        x: 2,
        y: 2,
        adjustment: Adjustment::Ratio {
            window: 2,
            gap: 1,
            cap_percent: 20,
        },
    };
    let err = baseline::xofy(&day(), win(17, 0, 19, 0), &zero, Some(&measured), ratio).unwrap_err();
    assert!(err.to_string().contains("no positive baseline"), "{err}");
}

/// baselines-and-settlement/SR-006: Y above 366 is refused before any day is read.
#[test]
fn sr_003_006_y_is_bounded() {
    let err = baseline::xofy(
        &day(),
        win(17, 0, 19, 0),
        &[],
        None,
        XofY {
            x: 1,
            y: 367,
            adjustment: Adjustment::None,
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("y = 367 is above 366"), "{err}");
}

/// baselines-and-settlement/SR-007: edges give errors, never panics or wrapped values.
#[test]
fn sr_003_007_edges_are_errors() {
    let g = Grid::new(
        flexibility::jiff::Timestamp::UNIX_EPOCH,
        IspDuration::FIFTEEN_MINUTES,
        2,
        TimeZone::UTC,
    )
    .unwrap();
    let all = Window::new(g.start(), g.end()).unwrap();
    // A baseline beyond ±2^53 W has no exact canonical text: refused, not rounded.
    assert!(matches!(
        baseline::dprognosis(
            &Schedule::new(Series::filled(g.clone(), w(i64::MAX)), dso()),
            all,
        ),
        Err(Error::Unrepresentable { .. })
    ));
    let edge = i64::try_from(flexibility::MAX_EXACT).unwrap();
    let b = baseline::dprognosis(
        &Schedule::new(Series::filled(g.clone(), w(edge)), dso()),
        all,
    )
    .unwrap();
    // The deviation, -2^54 W, fits an i64 but not the canonical text.
    let actual = Series::filled(g.clone(), w(-edge));
    let ordered = Series::filled(g.clone(), Deviation::from_watts(-edge));
    assert!(
        settle(
            &b,
            &actual,
            &ordered,
            flexibility::MeasurementPoint::ConnectionPoint
        )
        .is_err()
    );
    let huge = Series::filled(g, w(i64::MAX));
    let tiny = Series::new(huge.grid().clone(), vec![w(i64::MIN), w(i64::MIN)]).unwrap();
    let _ = flexibility::accuracy::score([(&huge, &tiny)]);
}

/// baselines-and-settlement/SR-008: sha2 is the only new runtime dependency.
#[test]
fn sr_003_008_only_sha2_is_new() {
    let manifest = include_str!("../Cargo.toml");
    let deps = manifest
        .split("[dependencies]")
        .nth(1)
        .and_then(|r| r.split("\n[").next())
        .unwrap_or_default();
    let names: Vec<&str> = deps
        .lines()
        .filter(|l| {
            !l.trim_start().starts_with('#') && l.contains('=') && !l.contains("optional = true")
        })
        .filter_map(|l| l.split('=').next().map(str::trim))
        .collect();
    assert_eq!(names, vec!["jiff", "sha2"]);
}

// --- 004 uftp-settlement -------------------------------------------------------------------------

#[cfg(feature = "uftp")]
mod uftp_settlement {
    use flexibility::uftp::{self, FlexSign, Kind, wire};

    const MW: i64 = 1_000_000;

    fn element(
        start: u32,
        duration: u32,
        base: i64,
        ordered: i64,
        actual: i64,
        delivered: i64,
        deficiency: i64,
    ) -> wire::SettlementIsp {
        wire::SettlementIsp {
            span: wire::IspSpan::new(start, duration).unwrap(),
            baseline_power: base,
            ordered_flex_power: ordered,
            actual_power: actual,
            delivered_flex_power: delivered,
            power_deficiency: deficiency,
        }
    }

    fn message(isps: Vec<wire::SettlementIsp>) -> wire::FlexOrderSettlement {
        wire::FlexOrderSettlement {
            order_reference: None,
            period: flexibility::jiff::civil::date(2026, 12, 1),
            contract_id: None,
            d_prognosis_message_id: None,
            baseline_reference: None,
            congestion_point: "ean.871685900012345678".parse().unwrap(),
            price: wire::Amount::ZERO,
            penalty: wire::Amount::ZERO,
            net_settlement: wire::Amount::ZERO,
            isps,
        }
    }

    /// uftp-settlement/SR-001: ordered in UFTP's sign; delivered in the named reading; a
    /// reduction (feed-in direction) and an increase (consumption direction) both check.
    #[test]
    fn sr_004_001_signs_are_explicit() {
        let down = message(vec![element(1, 1, 10 * MW, -2 * MW, 8 * MW, 2 * MW, 0)]);
        assert_eq!(uftp::check(&down, FlexSign::Magnitude).unwrap(), []);
        let as_signed = uftp::check(&down, FlexSign::AsOrdered).unwrap();
        assert!(
            matches!(as_signed[0].kind, Kind::Field { field: "DeliveredFlexPower", sent, expected } if sent == 2 * MW && expected == -2 * MW)
        );
        let up = message(vec![element(1, 1, 10 * MW, 2 * MW, 12 * MW, 2 * MW, 0)]);
        assert_eq!(uftp::check(&up, FlexSign::Magnitude).unwrap(), []);
        assert_eq!(uftp::check(&up, FlexSign::AsOrdered).unwrap(), []);
    }

    /// uftp-settlement/SR-002: every ISP of every element; duplicates reported.
    #[test]
    fn sr_004_002_nothing_passes_silently() {
        let wrong = message(vec![element(10, 3, 10 * MW, -2 * MW, 9 * MW, MW, 0)]);
        assert_eq!(uftp::check(&wrong, FlexSign::Magnitude).unwrap().len(), 3);
        let twice = message(vec![
            element(70, 1, 0, 0, 0, 0, 0),
            element(70, 1, 0, 0, 0, 0, 0),
        ]);
        let found = uftp::check(&twice, FlexSign::Magnitude).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].isp, found[0].kind), (70, Kind::Duplicate));
    }

    /// uftp-settlement/SR-003: expansion is bounded before anything is allocated.
    #[test]
    fn sr_004_003_expansion_is_bounded() {
        let huge = message(vec![element(1, u32::MAX, 0, 0, 0, 0, 0)]);
        assert!(matches!(
            uftp::check(&huge, FlexSign::Magnitude),
            Err(flexibility::Error::GridSize { .. })
        ));
        assert!(
            uftp::check(
                &message(vec![element(1, flexibility::MAX_ISPS, 0, 0, 0, 0, 0)]),
                FlexSign::AsOrdered
            )
            .is_ok()
        );
    }
}

/// uftp-settlement/SR-004: uftp is optional and only the `uftp` feature names it.
#[test]
fn sr_004_004_uftp_is_optional() {
    let manifest = include_str!("../Cargo.toml");
    let line = manifest
        .lines()
        .find(|l| l.starts_with("uftp = {"))
        .unwrap();
    assert!(line.contains("optional = true"), "{line}");
    assert!(manifest.contains("uftp = [\"dep:uftp\"]"));
    let features = manifest
        .split("[features]")
        .nth(1)
        .and_then(|r| r.split("\n[").next())
        .unwrap();
    assert!(
        !features.contains("default"),
        "no default features: {features}"
    );
}

// --- 005 relative-shapes -------------------------------------------------------------------------

/// relative-shapes/SR-002: every misfit is reported, including a deviation where nothing was
/// requested; a band never has its minimum above its maximum.
#[test]
fn sr_005_002_every_misfit_is_reported() {
    use flexibility::{Band, Deviation, DeviationEnvelope, Disposition};
    let d = Deviation::from_watts;
    let g = day().slice(69..=70).unwrap();
    let need = Band::new(d(-30_000), d(-10_000), Disposition::Requested).unwrap();
    let env = DeviationEnvelope::new(
        Series::new(g.clone(), vec![Some(need), None]).unwrap(),
        dso(),
    );
    let found = env
        .check(&Series::new(g, vec![d(-5_000), d(1_000)]).unwrap())
        .unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(
        found[0].kind,
        flexibility::MisfitKind::Outside {
            offered: d(-5_000),
            band: need
        }
    );
    assert_eq!(
        found[1].kind,
        flexibility::MisfitKind::Unrequested { offered: d(1_000) }
    );
    assert!(matches!(
        Band::new(d(1_000), d(-1_000), Disposition::Requested),
        Err(Error::InvertedBand { .. })
    ));
}

#[cfg(feature = "uftp")]
mod relative_shapes {
    use flexibility::baseline;
    use flexibility::jiff::Timestamp;
    use flexibility::uftp::{self, FlexSign, wire};
    use flexibility::{Error, Power, Provenance, Rounding, Schedule, Series, Window};
    use wire::rust_decimal::Decimal;

    fn header() -> wire::FlexHeader {
        let now: Timestamp = "2026-11-30T12:00:00Z".parse().unwrap();
        let id = wire::MessageUuid::from_bytes([5; 16]);
        wire::FlexHeader::new(
            wire::Metadata::new(
                "dso.example".parse().unwrap(),
                "agr.example".parse().unwrap(),
                now,
                id,
            ),
            "Europe/Amsterdam".parse().unwrap(),
            "2026-12-01".parse().unwrap(),
            "ean.871685900012636543".parse().unwrap(),
        )
    }

    fn order(power: i64, hundredths: i64) -> wire::FlexOrder {
        wire::FlexOrder {
            header: header(),
            isps: vec![wire::PowerIsp {
                span: wire::IspSpan::single(69).unwrap(),
                power,
            }],
            unsolicited: Some(true),
            flex_offer_message_id: None,
            service_type: None,
            contract_id: None,
            d_prognosis_message_id: None,
            baseline_reference: None,
            price: "1.00".parse().unwrap(),
            currency: wire::Currency::EUR,
            order_reference: "ORD-1".into(),
            option_reference: None,
            activation_factor: wire::ActivationFactor::new(Decimal::new(hundredths, 2)).unwrap(),
        }
    }

    fn settled(o: &wire::FlexOrder, base: i64, actual: i64) -> flexibility::Settlement {
        let ordered = uftp::ordered(o, Rounding::HalfAwayFromZero).unwrap();
        let g = ordered.grid().clone();
        let who = Provenance::new("agr.example", "d-prognosis", Timestamp::UNIX_EPOCH);
        let b = baseline::dprognosis(
            &Schedule::new(Series::filled(g.clone(), Power::from_watts(base)), who),
            Window::new(g.start(), g.end()).unwrap(),
        )
        .unwrap();
        flexibility::settle(
            &b,
            &Series::filled(g, Power::from_watts(actual)),
            &ordered,
            flexibility::MeasurementPoint::ConnectionPoint,
        )
        .unwrap()
    }

    /// relative-shapes/SR-001: delivered and deficiency follow the named reading together.
    #[test]
    fn sr_005_001_delivered_and_deficiency_share_the_reading() {
        let ours = settled(&order(-300_000, 100), 400_000, 120_000);
        let e = uftp::isps(&ours, FlexSign::AsOrdered).unwrap()[0];
        assert_eq!(
            (e.delivered_flex_power, e.power_deficiency),
            (-280_000, -20_000)
        );
        let e = uftp::isps(&ours, FlexSign::Magnitude).unwrap()[0];
        assert_eq!(
            (e.delivered_flex_power, e.power_deficiency),
            (280_000, 20_000)
        );
        let up = settled(&order(2_000_000, 100), 0, 2_000_000);
        for sign in [FlexSign::AsOrdered, FlexSign::Magnitude] {
            let e = uftp::isps(&up, sign).unwrap()[0];
            assert_eq!((e.delivered_flex_power, e.power_deficiency), (2_000_000, 0));
        }
    }

    /// relative-shapes/SR-003: the factor once, in integers, rounded as named; the item passes
    /// the uftp crate's own settlement check.
    #[test]
    fn sr_005_003_the_factor_is_applied_once_exactly() {
        assert!(matches!(
            uftp::ordered(&order(-333, 50), Rounding::Exact),
            Err(Error::Inexact { .. })
        ));
        let o = uftp::ordered(&order(-333, 50), Rounding::HalfAwayFromZero).unwrap();
        assert_eq!(o.values()[0].watts(), -167);
        let ord = order(-300_000, 37);
        let item =
            uftp::settlement(&ord, &settled(&ord, 400_000, 300_000), FlexSign::AsOrdered).unwrap();
        assert_eq!(item.isps[0].ordered_flex_power, -111_000);
        let s = wire::FlexSettlement::new(
            ord.header.meta.clone(),
            ord.header.period,
            ord.header.period,
            wire::Currency::EUR,
            vec![item],
        );
        assert_eq!(
            s.check_against([&ord]).unwrap()[0].disposition,
            wire::AcceptedDisputed::Accepted
        );
    }

    /// relative-shapes/SR-004: another method or day is refused.
    #[test]
    fn sr_005_004_the_item_settles_the_order_it_names() {
        let mut o = order(-300_000, 100);
        let ours = settled(&o, 400_000, 120_000);
        o.baseline_reference = Some("xofy@1".into());
        assert!(matches!(
            uftp::settlement(&o, &ours, FlexSign::AsOrdered),
            Err(Error::Mismatch {
                field: "BaselineReference",
                ..
            })
        ));
        o.baseline_reference = None;
        o.header.period = "2026-12-02".parse().unwrap();
        assert!(matches!(
            uftp::settlement(&o, &ours, FlexSign::AsOrdered),
            Err(Error::Mismatch {
                field: "Period",
                ..
            })
        ));
    }

    /// relative-shapes/SR-005: expansion bounded before allocation; an ISP named twice refused.
    #[test]
    fn sr_005_005_conversion_is_bounded() {
        let huge = [wire::PowerIsp {
            span: wire::IspSpan::new(1, u32::MAX).unwrap(),
            power: 1,
        }];
        assert!(matches!(
            uftp::profile(&header(), &huge),
            Err(Error::GridSize { .. })
        ));
        let mut req =
            wire::FlexRequest::new(header(), "2026-11-30T18:00:00Z".parse().unwrap(), vec![]);
        req.isps = vec![
            wire::FlexRequestIsp::requested(wire::IspSpan::single(70).unwrap(), -1, 0),
            wire::FlexRequestIsp::available(wire::IspSpan::new(69, 2).unwrap(), -1, 1),
        ];
        assert!(matches!(
            uftp::request(&req),
            Err(Error::Unrepresentable { .. })
        ));
    }
}

/// relative-shapes/SR-006: uftp 0.5, optional; CI tests every feature on the MSRV.
#[test]
fn sr_005_006_uftp_is_pinned_and_tested_on_the_msrv() {
    let manifest = include_str!("../Cargo.toml");
    let line = manifest
        .lines()
        .find(|l| l.starts_with("uftp = {"))
        .unwrap();
    assert!(
        line.contains("version = \"0.5\"") && line.contains("optional = true"),
        "{line}"
    );
    let ci = include_str!("../.github/workflows/ci.yml");
    // The msrv job alone: up to the next job key (two spaces, then a name).
    let rest = ci.split("\n  msrv:").nth(1).unwrap();
    let end = rest
        .match_indices("\n  ")
        .find(|(i, _)| rest[i + 3..].starts_with(|c: char| c.is_ascii_alphabetic()))
        .map_or(rest.len(), |(i, _)| i);
    let job = &rest[..end];
    assert!(job.contains("cargo test --locked --all-features"), "{job}");
    let just = include_str!("../justfile");
    assert!(just.contains("RUSTUP_TOOLCHAIN={{ msrv }} cargo test --all-features"));
}

// --- 006 eebus-and-metering ----------------------------------------------------------------------

#[cfg(feature = "eebus")]
mod eebus_limits {
    use super::*;
    use flexibility::Rounding;
    use flexibility::eebus::wire::model::ScaledNumber;
    use flexibility::eebus::{self, Direction, LimitWrite};
    use std::time::Duration;

    /// eebus-and-metering/SR-001: LPC is a consumption maximum, LPP a feed-in minimum, both ways.
    #[test]
    fn sr_006_001_lpc_and_lpp_keep_their_sign() {
        let lpp = LimitWrite::active(3_000);
        let cap = eebus::limit(
            Direction::Production,
            &lpp,
            at(12, 0),
            at(13, 0),
            Rounding::Exact,
            dso(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (cap.bounds().min(), cap.bounds().max()),
            (Some(w(-3_000)), None)
        );
        let (direction, write) = eebus::write(&cap, at(12, 0)).unwrap();
        assert_eq!(
            (direction, write.value.to_i64()),
            (Direction::Production, Some(3_000))
        );
        let lpc = LimitWrite::active(3_000);
        let cap = eebus::limit(
            Direction::Consumption,
            &lpc,
            at(12, 0),
            at(13, 0),
            Rounding::Exact,
            dso(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(
            (cap.bounds().min(), cap.bounds().max()),
            (None, Some(w(3_000)))
        );
    }

    /// eebus-and-metering/SR-002: fractions, negatives, out-of-range durations and bands refused.
    #[test]
    fn sr_006_002_nothing_is_rounded_or_stretched() {
        let read = |write: LimitWrite| {
            eebus::limit(
                Direction::Consumption,
                &write,
                at(17, 0),
                at(23, 0),
                Rounding::Exact,
                dso(),
            )
        };
        let half = read(LimitWrite::active(ScaledNumber::new(42_005, -1))).unwrap_err();
        assert!(half.to_string().contains("4200.5"), "{half}");
        assert!(read(LimitWrite::active(-1)).is_err());
        assert!(matches!(
            read(LimitWrite::active_for(1, Duration::MAX)),
            Err(Error::Unrepresentable {
                field: "duration",
                ..
            })
        ));
        let band = Limit::new(
            Window::new(at(17, 0), at(19, 0)).unwrap(),
            Bounds::new(Some(w(-1)), Some(w(1))).unwrap(),
            dso(),
        );
        assert!(matches!(
            eebus::write(&band, at(17, 0)),
            Err(Error::Unrepresentable {
                protocol: "EEBUS",
                ..
            })
        ));
    }
}

#[cfg(feature = "metering")]
mod metering_data {
    use super::*;
    use flexibility::Rounding;
    use flexibility::metering::{self, wire};
    use wire::grid::para14a::{
        Anlage, Para14aConfig, SteuVeFallgruppe, mindestleistung_direktansteuerung,
        steuerbare_verbrauchseinrichtungen,
    };
    use wire::prelude::Decimal;
    use wire::{DayBoundary, MeterInterval, ObisCode, QualityFlag, Resolution};

    fn kwh(text: &str) -> Decimal {
        text.parse().unwrap()
    }

    fn lastgang(grid: &Grid, channel: ObisCode, values: &[&str], q: QualityFlag) -> wire::Series {
        let intervals = grid
            .numbers()
            .zip(values)
            .map(|(isp, v)| {
                let iv = grid.interval(isp).unwrap();
                MeterInterval::new(iv.from(), iv.until(), kwh(v), q)
                    .unwrap()
                    .with_obis(channel)
            })
            .collect();
        wire::Series::new(Resolution::QUARTER_HOUR, DayBoundary::Strom, intervals).unwrap()
    }

    /// eebus-and-metering/SR-001: export energy is negative power.
    #[test]
    fn sr_006_001_export_is_negative() {
        let g = day().slice(69..=69).unwrap();
        let out = lastgang(
            &g,
            ObisCode::STROM_EINSPEISUNG_LASTGANG,
            &["0.25"],
            QualityFlag::Measured,
        );
        let p = metering::power(&[&out], &g, Rounding::Exact).unwrap();
        assert_eq!(p.values(), [w(-1_000)]);
    }

    /// eebus-and-metering/SR-003: the § 14a minimum is rounded up.
    #[test]
    fn sr_006_003_the_minimum_is_never_understated() {
        let steuve = steuerbare_verbrauchseinrichtungen(&[Anlage::new(
            SteuVeFallgruppe::Waermepumpe,
            kwh("20.001"),
        )])
        .unwrap();
        let m =
            mindestleistung_direktansteuerung(&steuve[0], &Para14aConfig::bk6_22_300()).unwrap();
        let g = day();
        let all = Window::new(g.start(), g.end()).unwrap();
        assert_eq!(
            metering::guarantee(m, all, dso()).unwrap().power(),
            w(8_001)
        );
    }

    /// eebus-and-metering/SR-004: gaps, Faulty quarters and wrong channels are refused.
    #[test]
    fn sr_006_004_no_quarter_is_invented() {
        let g = day().slice(69..=70).unwrap();
        let one = lastgang(
            &g.slice(69..=69).unwrap(),
            ObisCode::STROM_BEZUG_LASTGANG,
            &["1"],
            QualityFlag::Measured,
        );
        let err = metering::power(&[&one], &g, Rounding::Exact).unwrap_err();
        assert!(
            err.to_string().contains("missing electricity quarter"),
            "{err}"
        );
        let faulty = lastgang(
            &g,
            ObisCode::STROM_BEZUG_LASTGANG,
            &["1", "1"],
            QualityFlag::Faulty,
        );
        assert!(metering::power(&[&faulty], &g, Rounding::Exact).is_err());
        let register = lastgang(
            &g,
            ObisCode::STROM_BEZUG_TOTAL,
            &["1", "1"],
            QualityFlag::Measured,
        );
        assert!(matches!(
            metering::power(&[&register], &g, Rounding::Exact),
            Err(Error::Unrepresentable {
                field: "channel",
                ..
            })
        ));
    }

    /// eebus-and-metering/SR-005: netted exactly, then rounded once.
    #[test]
    fn sr_006_005_net_then_round() {
        let g = day().slice(69..=69).unwrap();
        let import = lastgang(
            &g,
            ObisCode::STROM_BEZUG_LASTGANG,
            &["0.00035"],
            QualityFlag::Measured,
        );
        let export = lastgang(
            &g,
            ObisCode::STROM_EINSPEISUNG_LASTGANG,
            &["0.00015"],
            QualityFlag::Measured,
        );
        let p = metering::power(&[&import, &export], &g, Rounding::HalfAwayFromZero).unwrap();
        assert_eq!(p.values(), [w(1)], "0.8 W net, not 1 W - 1 W");
    }
}

/// eebus-and-metering/SR-006: both optional, default features off, named only by their feature.
#[test]
fn sr_006_006_eebus_and_metering_are_optional() {
    let manifest = include_str!("../Cargo.toml");
    for name in ["eebus", "metering"] {
        let line = manifest
            .lines()
            .find(|l| l.starts_with(&format!("{name} = {{")))
            .unwrap();
        assert!(
            line.contains("optional = true") && line.contains("default-features = false"),
            "{line}"
        );
        assert!(manifest.contains(&format!("{name} = [\"dep:{name}\"]")));
    }
}

// --- 007 storage-and-pools -----------------------------------------------------------------------

mod storage_and_pools {
    use super::*;
    use flexibility::pool::{self, Aggregate};
    use flexibility::{Energy, EnergyEnvelope, Level, LevelBroken, Provenance, kw, kwh};

    fn who(r: &str) -> Provenance {
        Provenance::new("emob.example", r, at(0, 0))
    }

    fn boxed(grid: &Grid, min: Power, max: Power) -> EnergyEnvelope {
        let all = Window::new(grid.start(), grid.end()).unwrap();
        EnergyEnvelope::new(
            Envelope::unbounded(grid.clone())
                .apply(&Limit::new(
                    all,
                    Bounds::new(Some(min), Some(max)).unwrap(),
                    who("box"),
                ))
                .unwrap(),
            kwh!(0),
        )
    }

    fn plan(grid: &Grid, p: &[Power]) -> Schedule {
        Schedule::new(Series::new(grid.clone(), p.to_vec()).unwrap(), who("plan"))
    }

    /// storage-and-pools/SR-001: every boundary from the given initial level.
    #[test]
    fn sr_007_001_every_boundary_is_checked() {
        let night = day().slice(1..=28).unwrap();
        let ev = boxed(&night, kw!(0), kw!(11))
            .level_at(night.end(), Level::at_least(kwh!(30)), who("departure"))
            .unwrap();
        let r = ev.check(&plan(&night, &[kw!(4); 28])).unwrap();
        assert_eq!((r.level.len(), r.level[0].level), (1, kwh!(28)));
        let g = day().slice(69..=76).unwrap();
        let battery = EnergyEnvelope::new(boxed(&g, kw!(-5), kw!(5)).power().clone(), kwh!(5))
            .level_always(Level::between(kwh!(1), kwh!(9)).unwrap(), who("soc"))
            .unwrap();
        let r = battery.check(&plan(&g, &[kw!(-4); 8])).unwrap();
        assert_eq!(r.level.len(), 4);
        assert!(
            r.level
                .iter()
                .all(|v| matches!(v.broken, LevelBroken::Below(_)))
        );
    }

    /// storage-and-pools/SR-002: off-boundary instants and inverted levels refused.
    #[test]
    fn sr_007_002_boundaries_are_not_snapped() {
        let g = day().slice(1..=28).unwrap();
        assert!(matches!(
            boxed(&g, kw!(0), kw!(11)).level_at(at(7, 5), Level::at_least(kwh!(1)), who("x")),
            Err(Error::NotABoundary { .. })
        ));
        assert!(matches!(
            Level::between(kwh!(2), kwh!(1)),
            Err(Error::InvertedLevel { .. })
        ));
    }

    /// storage-and-pools/SR-003: no wrap at the edge of the energy range.
    #[test]
    fn sr_007_003_levels_do_not_wrap() {
        let g = day().slice(69..=69).unwrap();
        let full = EnergyEnvelope::new(
            Envelope::unbounded(g.clone()),
            Energy::from_watt_seconds(i64::MAX - 1),
        );
        assert!(matches!(
            full.check(&plan(&g, &[kw!(1)])),
            Err(Error::Overflow { .. })
        ));
        let huge = EnergyEnvelope::new(
            Envelope::unbounded(g.clone()),
            Energy::from_watt_seconds(i64::MAX),
        );
        assert!(matches!(
            pool::aggregate(&[huge.clone(), huge], who("pool")),
            Err(Error::Overflow { .. })
        ));
    }

    /// storage-and-pools/SR-004: Exact only without level bounds.
    #[test]
    fn sr_007_004_exactness_is_in_the_type() {
        let g = day().slice(69..=70).unwrap();
        let a = boxed(&g, kw!(0), kw!(10));
        assert!(matches!(
            pool::aggregate(&[a.clone(), a.clone()], who("pool")),
            Ok(Aggregate::Exact(_))
        ));
        let car = a
            .level_at(g.end(), Level::at_least(kwh!(5)), who("departure"))
            .unwrap();
        assert!(matches!(
            pool::aggregate(&[car, a], who("pool")),
            Ok(Aggregate::Outer(_))
        ));
    }

    /// storage-and-pools/SR-005: every sum mismatch and every misfitting device, by index.
    #[test]
    fn sr_007_005_a_split_is_checked_completely() {
        let g = day().slice(69..=70).unwrap();
        let a = boxed(&g, kw!(0), kw!(10));
        let car = a
            .level_at(g.end(), Level::at_least(kwh!(5)), who("departure"))
            .unwrap();
        let pool_plan = plan(&g, &[kw!(10), kw!(10)]);
        let r = pool::check_split(
            &pool_plan,
            &[
                (&a, &plan(&g, &[kw!(5), w(4_999)])),
                (&car, &plan(&g, &[kw!(5), kw!(5)])),
            ],
        )
        .unwrap();
        assert_eq!(r.sums.len(), 1);
        assert_eq!(r.sums[0].label.isp(), 70);
        assert_eq!(r.devices.len(), 1);
        assert_eq!(r.devices[0].0, 1);
        assert!(!r.fits());
    }
}

// --- 008 receipt-interchange ---------------------------------------------------------------------

mod receipt_interchange {
    use super::*;
    use flexibility::{Deviation, Settlement, baseline, settle};

    fn text() -> String {
        let g = day().slice(69..=70).unwrap();
        let all = Window::new(g.start(), g.end()).unwrap();
        let base = baseline::dprognosis(
            &Schedule::new(Series::filled(g.clone(), w(10_000_000)), dso()),
            all,
        )
        .unwrap();
        let actual = Series::new(g.clone(), vec![w(9_000_000), w(8_000_000)]).unwrap();
        settle(
            &base,
            &actual,
            &Series::filled(g, Deviation::from_watts(-2_000_000)),
            flexibility::MeasurementPoint::ConnectionPoint,
        )
        .unwrap()
        .canonical()
    }

    fn read(t: &str) -> Result<Settlement, Error> {
        Settlement::from_canonical(t, common::berlin())
    }

    /// receipt-interchange/SR-001: exactly canonical or refused.
    #[test]
    fn sr_008_001_only_canonical_bytes_are_read() {
        let t = text();
        assert!(read(&t).is_ok());
        let spaced = t.replacen(':', ": ", 1);
        let duplicated = t.replacen(
            "\"method\":\"dprognosis@1\"",
            "\"method\":\"dprognosis@1\",\"method\":\"dprognosis@1\"",
            1,
        );
        let extra = t.replacen("{\"grid\"", "{\"a\":1,\"grid\"", 1);
        let escaped = t.replacen("settlement", "\\u0073ettlement", 1);
        for bad in [spaced, duplicated, extra, escaped] {
            assert!(matches!(read(&bad), Err(Error::Receipt { .. })), "{bad}");
        }
    }

    /// receipt-interchange/SR-002: version, kind, method and the rule, each by path.
    #[test]
    fn sr_008_002_what_it_claims_is_checked() {
        let t = text();
        let path = |bad: String| match read(&bad) {
            Err(Error::Receipt { path, .. }) => path,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            path(t.replace("flexibility.settlement@1", "flexibility.settlement@2")),
            "profile"
        );
        // ISP 69: deviation -1 MW of -2 MW ordered: deficiency 1 MW.
        let bad = t.replacen("\"deficiency\":1000000", "\"deficiency\":0", 1);
        let err = read(&bad).unwrap_err();
        assert_eq!(
            err.to_string(),
            "receipt at `lines[0].deficiency`: sent 0, the rule gives 1000000"
        );
        let delivered: i64 = -(1_000_000 * 900 + 2_000_000 * 900);
        assert_eq!(
            path(t.replace(
                &format!("\"delivered_ws\":{delivered}"),
                "\"delivered_ws\":0"
            )),
            "totals.delivered_ws"
        );
    }

    /// receipt-interchange/SR-003: size, depth and integer length bounded; no panic.
    #[test]
    fn sr_008_003_the_reader_is_bounded() {
        assert!(read(&"[".repeat(100_000)).is_err());
        assert!(read(&"{".repeat(50_000)).is_err());
        assert!(read(&format!("[{}]", "1".repeat(1_000))).is_err());
        let huge = " ".repeat(flexibility::MAX_RECEIPT_BYTES + 1);
        assert!(read(&huge).unwrap_err().to_string().contains("more than"));
        for junk in [
            "",
            "\"",
            "{\"",
            "[1,",
            "-",
            "--1",
            "01",
            "\"\\u12\"",
            "\u{0}",
        ] {
            assert!(read(junk).is_err(), "{junk:?}");
        }
    }

    /// receipt-interchange/SR-004: received text is quoted escaped and short.
    #[test]
    fn sr_008_004_refusals_are_safe_to_log() {
        let hostile = text().replace("dprognosis@1", &format!("x\ny\r{}", "z".repeat(500)));
        let msg = read(&hostile).unwrap_err().to_string();
        assert!(!msg.contains('\n') && !msg.contains('\r'), "{msg}");
        assert!(msg.chars().count() < 160, "{msg}");
    }
}

// --- 009 measurement-and-rebound -----------------------------------------------------------------

mod measurement_and_rebound {
    use super::*;
    use flexibility::baseline::{self, Mbma};
    use flexibility::{Deviation, Difference, MeasurementPoint, Settlement, settle};

    const MBMA: Mbma = Mbma { n: 4, gap: 1 };

    fn measured(during: i64, after: i64) -> Series<Power> {
        let g = day();
        Series::new(
            g.clone(),
            g.numbers()
                .map(|isp| match isp {
                    69..=76 => w(during),
                    77..=80 => w(after),
                    _ => w(7_000),
                })
                .collect(),
        )
        .unwrap()
    }

    fn settled(m: &Series<Power>, order: i64, at: MeasurementPoint) -> Settlement {
        let ev = win(17, 0, 19, 0);
        let actual = m.over(ev).unwrap();
        let ordered = Series::filled(actual.grid().clone(), Deviation::from_watts(order));
        settle(&baseline::mbma(m, ev, MBMA).unwrap(), &actual, &ordered, at).unwrap()
    }

    fn rebound(m: &Series<Power>, s: &Settlement) -> Result<flexibility::Rebound, Error> {
        s.rebound(
            &baseline::mbma(m, win(17, 0, 20, 0), MBMA).unwrap(),
            &m.over(win(19, 0, 20, 0)).unwrap(),
            s.measured_at().clone(),
        )
    }

    /// measurement-and-rebound/SR-001: the point is hashed, restored and diffed.
    #[test]
    fn sr_009_001_the_meter_is_in_the_receipt() {
        let m = measured(4_500, 7_000);
        let fiscal = settled(&m, -3_000, MeasurementPoint::ConnectionPoint);
        let sub = settled(&m, -3_000, MeasurementPoint::device("hp-1").unwrap());
        assert_ne!(fiscal.digest(), sub.digest());
        assert!(matches!(
            fiscal.diff(&sub),
            Some(Difference::MeasurementPoint { .. })
        ));
        let back = Settlement::from_canonical(&sub.canonical(), common::berlin()).unwrap();
        assert_eq!(back.measured_at(), sub.measured_at());
    }

    /// measurement-and-rebound/SR-002: device ids 1–64 characters, no control characters.
    #[test]
    fn sr_009_002_device_ids_are_bounded() {
        for bad in [String::new(), "x".repeat(65), "a\nb".into()] {
            let err = MeasurementPoint::device(&bad).unwrap_err();
            assert!(matches!(err, Error::DeviceId { .. }));
            assert!(!err.to_string().contains('\n'));
        }
    }

    /// measurement-and-rebound/SR-003: opposite to the order, clamped at 0; one direction.
    #[test]
    fn sr_009_003_rebound_has_the_right_sign() {
        let back = measured(4_500, 9_000);
        let r = rebound(
            &back,
            &settled(&back, -3_000, MeasurementPoint::ConnectionPoint),
        )
        .unwrap();
        assert!(r.lines().iter().all(|l| l.rebound == w(2_000)));
        let still = measured(4_500, 5_000);
        let r = rebound(
            &still,
            &settled(&still, -3_000, MeasurementPoint::ConnectionPoint),
        )
        .unwrap();
        assert!(r.lines().iter().all(|l| l.rebound == w(0)));
        let up = measured(10_000, 6_000);
        let r = rebound(&up, &settled(&up, 3_000, MeasurementPoint::ConnectionPoint)).unwrap();
        assert!(r.lines().iter().all(|l| l.rebound == w(1_000)));
        let none = settled(&back, 0, MeasurementPoint::ConnectionPoint);
        assert!(matches!(rebound(&back, &none), Err(Error::Method { .. })));
    }

    /// measurement-and-rebound/SR-004: anchored to the settlement end, method and point; the
    /// digest covers the settlement digest.
    #[test]
    fn sr_009_004_rebound_is_anchored() {
        let m = measured(4_500, 9_000);
        let s = settled(&m, -3_000, MeasurementPoint::ConnectionPoint);
        let ext = baseline::mbma(&m, win(17, 0, 20, 0), MBMA).unwrap();
        assert!(
            s.rebound(
                &ext,
                &m.over(win(19, 15, 20, 0)).unwrap(),
                MeasurementPoint::ConnectionPoint
            )
            .is_err()
        );
        assert!(
            s.rebound(
                &ext,
                &m.over(win(19, 0, 20, 0)).unwrap(),
                MeasurementPoint::device("x").unwrap()
            )
            .is_err()
        );
        let declared = baseline::dprognosis(
            &Schedule::new(Series::filled(day(), w(7_000)), dso()),
            win(17, 0, 20, 0),
        )
        .unwrap();
        assert!(
            s.rebound(
                &declared,
                &m.over(win(19, 0, 20, 0)).unwrap(),
                MeasurementPoint::ConnectionPoint
            )
            .is_err()
        );
        // Two settlements that differ in one line give rebound reports with different digests.
        let mut m2 = m.values().to_vec();
        m2[70] = w(4_400);
        let m2 = Series::new(day(), m2).unwrap();
        let s2 = settled(&m2, -3_000, MeasurementPoint::ConnectionPoint);
        let a = rebound(&m, &s).unwrap();
        let b = rebound(&m2, &s2).unwrap();
        assert_eq!(a.total(), b.total());
        assert_ne!(a.digest(), b.digest());
    }
}

#[cfg(feature = "s2")]
mod s2_conversion {
    use super::*;
    use flexibility::s2::{self, wire};
    use flexibility::{Envelope, Limit, Rounding};
    use wire::types::pebc::{Instruction, PowerEnvelope, PowerEnvelopeElement};
    use wire::types::ppbc::{PowerSequence, PowerSequenceElement};
    use wire::types::{CommodityQuantity, Duration, Id, PowerForecastValue};

    const L1: CommodityQuantity = CommodityQuantity::ElectricPowerL1;

    fn instruction(elements: Vec<PowerEnvelopeElement>) -> Instruction {
        Instruction {
            message_id: Id::new_const("m-1"),
            id: Id::new_const("i-1"),
            execution_time: at(17, 0).into(),
            abnormal_condition: false,
            power_constraints_id: Id::new_const("pc-1"),
            power_envelopes: vec![PowerEnvelope {
                id: Id::new_const("pe-1"),
                commodity_quantity: L1,
                power_envelope_elements: elements,
            }],
        }
    }

    fn element(lower: f64, upper: f64) -> PowerEnvelopeElement {
        PowerEnvelopeElement::new(Duration::from_secs(900), lower, upper)
    }

    /// convert-s2/SR-001: S2's sign is this crate's; nothing is negated.
    #[test]
    fn sr_010_001_signs_pass_through() {
        let pv = s2::limits(&instruction(vec![element(-2_000.0, 0.0)]), L1, &dso()).unwrap();
        assert_eq!(pv[0].bounds().min(), Some(w(-2_000)));
        assert_eq!(pv[0].bounds().max(), Some(w(0)));
        let heat = s2::limits(&instruction(vec![element(0.0, 3_000.0)]), L1, &dso()).unwrap();
        assert_eq!(heat[0].bounds().max(), Some(w(3_000)));
    }

    /// convert-s2/SR-002: a bound is whole watts as written, or refused; a sequence rounds only
    /// as named.
    #[test]
    fn sr_010_002_numbers_are_exact() {
        for bad in [-2_000.5, f64::INFINITY, f64::NAN, 1e30] {
            assert!(
                matches!(
                    s2::limits(&instruction(vec![element(bad, 0.0)]), L1, &dso()),
                    Err(Error::Unrepresentable { protocol: "S2", .. })
                ),
                "{bad}"
            );
        }
        // 0.1 + 0.2 is not 0.3 in binary; the shortest decimal of 2000.3 is still 2000.3.
        let seq = PowerSequence {
            id: Id::new_const("seq-1"),
            elements: vec![PowerSequenceElement {
                duration: Duration::from_secs(900),
                power_values: vec![PowerForecastValue::expected(2_000.3, L1)],
            }],
            is_interruptible: false,
            max_pause_before: None,
            abnormal_condition_only: false,
        };
        assert!(s2::schedule(&seq, L1, at(17, 0), &day(), Rounding::Exact, dso()).is_err());
        let plan = s2::schedule(
            &seq,
            L1,
            at(17, 0),
            &day(),
            Rounding::HalfAwayFromZero,
            dso(),
        )
        .unwrap();
        assert_eq!(plan.series().values(), [w(2_000)]);
    }

    /// convert-s2/SR-003: time is placed exactly; what S2 cannot carry is refused.
    #[test]
    fn sr_010_003_nothing_is_placed_or_dropped_silently() {
        let limits = s2::limits(
            &instruction(vec![element(-1.0, 0.0), element(-2.0, 0.0)]),
            L1,
            &dso(),
        )
        .unwrap();
        assert_eq!(
            limits[1].window(),
            Window::new(at(17, 15), at(17, 30)).unwrap()
        );
        let half = Limit::consumption_cap(win(17, 0, 18, 0), w(5_000), dso());
        let open = Envelope::unbounded(day()).apply(&half).unwrap();
        assert!(s2::power_envelope(&open, Id::new_const("pe"), L1).is_err());
    }

    /// convert-s2/SR-004 and ems-device-path/SR-004: s2-kit 0.9, optional, without default features.
    #[test]
    fn sr_010_004_s2_kit_is_pinned_and_light() {
        let manifest = include_str!("../Cargo.toml");
        let line = manifest
            .lines()
            .find(|l| l.starts_with("s2-kit = {"))
            .unwrap();
        assert!(
            line.contains("version = \"0.9\"")
                && line.contains("default-features = false")
                && line.contains("optional = true"),
            "{line}"
        );
    }
}

#[cfg(feature = "openadr")]
mod openadr_conversion {
    use super::*;
    use flexibility::Rounding;
    use flexibility::jiff::Timestamp;
    use flexibility::openadr::{self, wire};
    use wire::model::{Event, Report};

    fn t(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn event(descriptor: &str, period: &str, values: &str) -> Event {
        serde_json::from_str(&format!(
            r#"{{"id": "e1", "programID": "p1",
                "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
                "payloadDescriptors": [{descriptor}], "intervalPeriod": {period},
                "intervals": [{{"id": 0, "payloads": [{{"type": "IMPORT_CAPACITY_LIMIT", "values": [{values}]}}]}}]}}"#
        ))
        .unwrap()
    }

    const KW: &str = r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}"#;
    const HOUR: &str = r#"{"start": "2026-03-14T00:00:00Z", "duration": "PT1H"}"#;

    fn day() -> Window {
        Window::new(t("2026-03-14T00:00:00Z"), t("2026-03-15T00:00:00Z")).unwrap()
    }

    fn limits(e: &Event) -> Result<Vec<flexibility::Limit>, Error> {
        openadr::limits(&e.content, None, day(), t("2026-03-14T00:00:00Z"), &dso())
    }

    /// convert-openadr/SR-001: the unit is the descriptor's, and required.
    #[test]
    fn sr_011_001_units_are_never_guessed() {
        assert!(limits(&event(KW, HOUR, "5")).is_ok());
        let none = r#"{"payloadType": "IMPORT_CAPACITY_LIMIT"}"#;
        assert!(matches!(
            limits(&event(none, HOUR, "5")),
            Err(Error::Unrepresentable { field: "units", .. })
        ));
    }

    /// convert-openadr/SR-002: a capacity limit is a non-negative whole number of watts.
    #[test]
    fn sr_011_002_limits_are_exact_magnitudes() {
        assert_eq!(
            limits(&event(KW, HOUR, "7.56")).unwrap()[0].bounds().max(),
            Some(w(7_560))
        );
        // Two values split the interval in two (the expander's subdivision): two caps, not one.
        assert_eq!(limits(&event(KW, HOUR, "1, 2")).unwrap().len(), 2);
        for bad in ["7.5605", "-1", "\"x\""] {
            assert!(limits(&event(KW, HOUR, bad)).is_err(), "{bad}");
        }
    }

    /// convert-openadr/SR-003: a limit is held for every instant any VEN may apply it.
    #[test]
    fn sr_011_003_time_is_read_strictly() {
        let random =
            r#"{"start": "2026-03-14T00:00:00Z", "duration": "PT1H", "randomizeStart": "PT10M"}"#;
        assert_eq!(
            limits(&event(KW, random, "5")).unwrap()[0].window(),
            Window::new(t("2026-03-13T23:50:00Z"), t("2026-03-14T01:10:00Z")).unwrap()
        );
        let forever = r#"{"start": "2026-03-14T06:00:00Z", "duration": "P9999Y"}"#;
        assert_eq!(
            limits(&event(KW, forever, "5")).unwrap()[0]
                .window()
                .until(),
            day().until()
        );
    }

    /// convert-openadr/SR-004: usage has one reading per ISP; a gap is refused, not invented.
    #[test]
    fn sr_011_004_usage_is_complete_or_refused() {
        let report: Report = serde_json::from_str(
            r#"{"id": "r1", "eventID": "e1", "clientID": "ven-client-1", "clientName": "ven-1",
                "createdDateTime": "2026-03-14T02:00:00Z", "modificationDateTime": "2026-03-14T02:00:00Z",
                "payloadDescriptors": [{"payloadType": "USAGE", "units": "KWH"}],
                "resources": [{"resourceName": "m", "intervalPeriod": {"start": "2026-03-14T00:00:00Z", "duration": "PT15M"},
                  "intervals": [{"id": 0, "payloads": [{"type": "USAGE", "values": [1]}]}]}]}"#,
        )
        .unwrap();
        let one = Grid::new(
            t("2026-03-14T00:00:00Z"),
            IspDuration::FIFTEEN_MINUTES,
            1,
            TimeZone::UTC,
        )
        .unwrap();
        assert_eq!(
            openadr::usage(&report.content, "m", None, &one, Rounding::Exact)
                .unwrap()
                .values(),
            [w(4_000)]
        );
        let two = Grid::new(
            t("2026-03-14T00:00:00Z"),
            IspDuration::FIFTEEN_MINUTES,
            2,
            TimeZone::UTC,
        )
        .unwrap();
        assert!(openadr::usage(&report.content, "m", None, &two, Rounding::Exact).is_err());
    }

    /// convert-openadr/SR-005: a hostile event cannot expand without bound; openadr without defaults.
    #[test]
    fn sr_011_005_expansion_is_bounded_and_the_crate_pinned() {
        let event: Event = serde_json::from_str(&format!(
            r#"{{"id": "e1", "programID": "p1", "duration": "P9999Y",
                "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
                "payloadDescriptors": [{KW}],
                "intervalPeriod": {{"start": "2026-03-14T00:00:00Z", "duration": "PT1S"}},
                "intervals": [{{"id": 0, "payloads": [{{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}}]}}]}}"#
        ))
        .unwrap();
        assert!(matches!(
            limits(&event),
            Err(Error::Unrepresentable {
                field: "intervals",
                ..
            })
        ));
        let manifest = include_str!("../Cargo.toml");
        let line = manifest
            .lines()
            .find(|l| l.starts_with("openadr = {"))
            .unwrap();
        // The version line is pinned by openadr_1_1::sr_020_006.
        assert!(line.contains("default-features = false"), "{line}");
    }
}

#[cfg(feature = "openadr")]
mod openadr_event {
    use super::*;
    use flexibility::jiff::Timestamp;
    use flexibility::openadr::{self, wire};
    use flexibility::{Limit, Power};
    use wire::model::{EventRequest, ObjectId};

    fn t(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn hour() -> Window {
        Window::new(t("2026-03-14T16:00:00Z"), t("2026-03-14T17:00:00Z")).unwrap()
    }

    fn event(l: Limit) -> Result<EventRequest, Error> {
        openadr::event(ObjectId::new("p1").unwrap(), &[l])
    }

    /// What the VEN reads from the JSON it receives.
    fn received(e: &EventRequest) -> Vec<Limit> {
        let json: EventRequest = serde_json::from_str(&serde_json::to_string(e).unwrap()).unwrap();
        let day = Window::new(t("2026-03-14T00:00:00Z"), t("2026-03-15T00:00:00Z")).unwrap();
        openadr::limits(&json, None, day, t("2026-03-14T00:00:00Z"), &dso()).unwrap()
    }

    /// openadr-event/SR-001: consumption caps import, feed-in caps export, each its magnitude.
    #[test]
    fn sr_017_001_directions_are_kept() {
        let feed_in = Limit::feed_in_cap(hour(), kw!(4), dso()).unwrap();
        let e = event(feed_in.clone()).unwrap();
        let payload = &e.intervals.as_ref().unwrap()[0].payloads[0];
        assert_eq!(payload.value_type.as_str(), "EXPORT_CAPACITY_LIMIT");
        assert_eq!(received(&e), [feed_in]);
        let import = Limit::consumption_cap(hour(), kw!(4), dso());
        assert_eq!(received(&event(import.clone()).unwrap()), [import]);
    }

    /// openadr-event/SR-002: a cap reaches the VEN's JSON exactly, or is refused.
    #[test]
    fn sr_017_002_the_json_carries_the_watt() {
        let cap = Limit::consumption_cap(hour(), Power::from_watts(250_001), dso());
        assert_eq!(received(&event(cap.clone()).unwrap()), [cap]);
        let beyond =
            Limit::consumption_cap(hour(), Power::from_watts(1_000_000_000_000_001), dso());
        assert!(matches!(event(beyond), Err(Error::Unrepresentable { .. })));
    }

    /// openadr-event/SR-003: a band, a floor, an unbounded limit or a negative cap is refused.
    #[test]
    fn sr_017_003_nothing_is_sent_in_part() {
        for l in [
            Limit::band(hour(), kw!(0), kw!(10), dso()).unwrap(),
            Limit::consumption_floor(hour(), kw!(1), dso()),
            Limit::consumption_cap(hour(), kw!(-1), dso()),
            Limit::new(hour(), Bounds::default(), dso()),
        ] {
            assert!(matches!(
                event(l),
                Err(Error::Unrepresentable {
                    field: "bounds",
                    ..
                })
            ),);
        }
    }
}

mod stack_digest {
    use super::*;
    use flexibility::{MAX_EXACT, MeasurementPoint, Settlement, canonical_series};

    fn settlement() -> flexibility::Settlement {
        let base = baseline::dprognosis(
            &Schedule::new(Series::filled(day(), w(7_000)), dso()),
            win(17, 0, 18, 0),
        )
        .unwrap();
        let actual = Series::filled(base.series().grid().clone(), w(4_500));
        let ordered = Series::filled(base.series().grid().clone(), Deviation::from_watts(-3_000));
        settle(&base, &actual, &ordered, MeasurementPoint::ConnectionPoint).unwrap()
    }

    /// stack-digest/SR-001: every integer is within ±2^53, built or read.
    #[test]
    fn sr_012_001_integers_are_exact_for_any_rfc_8785_library() {
        let edge = i64::try_from(MAX_EXACT).unwrap();
        let g = Grid::new(
            flexibility::jiff::Timestamp::UNIX_EPOCH,
            IspDuration::FIFTEEN_MINUTES,
            1,
            TimeZone::UTC,
        )
        .unwrap();
        assert!(canonical_series(&Series::filled(g.clone(), w(edge))).is_ok());
        assert!(matches!(
            canonical_series(&Series::filled(g, w(edge + 1))),
            Err(Error::Unrepresentable {
                protocol: "canon@1",
                ..
            })
        ));
        let text = settlement().canonical();
        let beyond = text.replacen("\"actual\":4500", "\"actual\":9007199254740993", 1);
        assert!(matches!(
            Settlement::from_canonical(&beyond, common::berlin()),
            Err(Error::Receipt { .. })
        ));
    }

    /// stack-digest/SR-002: every document names its profile; one kind never reads as another.
    #[test]
    fn sr_012_002_documents_name_their_profile() {
        let s = settlement();
        assert!(
            s.canonical()
                .contains(r#""profile":"flexibility.settlement@1""#)
        );
        let base = baseline::dprognosis(
            &Schedule::new(Series::filled(day(), w(7_000)), dso()),
            win(17, 0, 18, 0),
        )
        .unwrap();
        assert!(
            base.canonical()
                .contains(r#""profile":"flexibility.baseline@1""#)
        );
        let err = Settlement::from_canonical(&base.canonical(), common::berlin()).unwrap_err();
        assert!(
            matches!(err, Error::Receipt { ref path, .. } if path == "profile"),
            "{err}"
        );
    }

    /// stack-digest/SR-003: a digest is written and read as `sha256:` and 64 hex digits.
    #[test]
    fn sr_012_003_digests_carry_their_algorithm() {
        let d = settlement().digest();
        let text = d.to_string();
        assert!(text.starts_with("sha256:") && text.len() == 71, "{text}");
        assert_eq!(text.parse::<Digest>().unwrap(), d);
        assert!(text["sha256:".len()..].parse::<Digest>().is_err());
        assert!(text.replace("sha256", "sha512").parse::<Digest>().is_err());
        assert!(settlement().canonical().contains("\"baseline\":\"sha256:"));
    }

    /// stack-digest/SR-004: a second encoder (`serde_json`, sorted keys, compact) gives the same
    /// bytes for every document this crate writes.
    #[test]
    fn sr_012_004_a_second_encoder_agrees_byte_for_byte() {
        let s = settlement();
        let base = baseline::dprognosis(
            &Schedule::new(Series::filled(day(), w(7_000)), dso()),
            win(17, 0, 18, 0),
        )
        .unwrap();
        let weird = Provenance::new("a\"b\\c\nd\u{1}é", "r\te", at(0, 0));
        let odd = baseline::schedule(
            &Schedule::new(Series::filled(day(), w(-1)), weird),
            win(17, 0, 18, 0),
        )
        .unwrap();
        let series = canonical_series(base.series()).unwrap();
        for text in [s.canonical(), base.canonical(), odd.canonical(), series] {
            let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
            assert_eq!(serde_json::to_string(&parsed).unwrap(), text);
        }
    }
}

#[cfg(feature = "csip")]
mod csip_conversion {
    use super::*;
    use flexibility::csip::{self, wire};
    use wire::csip_aus::{ActivePower, Mode};
    use wire::schedule::{Event, Offset, Overlap, Window as Interval};

    fn noon() -> i64 {
        at(12, 0).as_second()
    }

    fn event(id: u128, mode: Mode, kw: i16, primacy: u8, created: i64) -> Event<Mode, ActivePower> {
        Event {
            id,
            mode,
            value: ActivePower {
                value: kw,
                multiplier: 3,
            },
            primacy,
            created,
            received: created,
            window: Interval::new(noon(), 3_600, Offset::default(), Offset::default()).unwrap(),
            terminated: None,
        }
    }

    fn grid() -> Grid {
        Grid::new(at(12, 0), IspDuration::FIFTEEN_MINUTES, 4, TimeZone::UTC).unwrap()
    }

    /// convert-csip/SR-001: import caps consumption, export caps feed-in.
    #[test]
    fn sr_013_001_signs_follow_the_connection_point() {
        let e = csip::envelope(
            &[
                event(1, Mode::Import, 7, 1, noon() - 60),
                event(2, Mode::Export, 3, 1, noon() - 60),
            ],
            Overlap::Resume,
            &[],
            &grid(),
            &dso(),
        )
        .unwrap();
        assert_eq!(e.bounds(1).unwrap().max(), Some(w(7_000)));
        assert_eq!(e.bounds(1).unwrap().min(), Some(w(-3_000)));
    }

    /// convert-csip/SR-002: the control in force is CSIP's (primacy, newest, mRID), not the tightest.
    #[test]
    fn sr_013_002_supersession_is_the_protocols() {
        let e = csip::envelope(
            &[
                event(1, Mode::Export, 1, 1, noon() - 120),
                event(2, Mode::Export, 4, 1, noon() - 60),
            ],
            Overlap::Resume,
            &[],
            &grid(),
            &dso(),
        )
        .unwrap();
        assert_eq!(e.bounds(1).unwrap().min(), Some(w(-4_000)));
        // One mRID for two controls has no order; equal ranks do (the greater mRID).
        let twice = csip::envelope(
            &[
                event(1, Mode::Export, 1, 1, noon() - 60),
                event(1, Mode::Export, 4, 1, noon() - 60),
            ],
            Overlap::Resume,
            &[],
            &grid(),
            &dso(),
        );
        assert!(twice.is_err());
    }

    /// convert-csip/SR-003: a control changing inside an ISP constrains the whole ISP.
    #[test]
    fn sr_013_003_the_strictest_instant_of_an_isp_holds() {
        let mut late = event(1, Mode::Import, 1, 1, noon() - 60);
        late.window =
            Interval::new(noon() + 600, 60, Offset::default(), Offset::default()).unwrap();
        let defaults = [(
            Mode::Import,
            ActivePower {
                value: 9,
                multiplier: 3,
            },
        )];
        let e = csip::envelope(&[late], Overlap::Resume, &defaults, &grid(), &dso()).unwrap();
        assert_eq!(e.bounds(1).unwrap().max(), Some(w(1_000)));
        assert_eq!(e.bounds(2).unwrap().max(), Some(w(9_000)));
    }

    /// convert-csip/SR-004: exact watts; bounded work; pinned.
    #[test]
    fn sr_013_004_values_and_work_are_bounded() {
        let mut frac = event(1, Mode::Import, 1, 1, noon() - 60);
        frac.value = ActivePower {
            value: 15,
            multiplier: -1,
        };
        assert!(csip::envelope(&[frac], Overlap::Resume, &[], &grid(), &dso()).is_err());
        let many: Vec<_> = (0..=csip::MAX_CONTROLS)
            .map(|i| {
                event(
                    u128::try_from(i).unwrap(),
                    Mode::Import,
                    1,
                    1,
                    noon() - 60 - i64::try_from(i).unwrap(),
                )
            })
            .collect();
        assert!(csip::envelope(&many, Overlap::Resume, &[], &grid(), &dso()).is_err());
        let line = include_str!("../Cargo.toml")
            .lines()
            .find(|l| l.starts_with("ieee2030-5 = {"))
            .unwrap();
        assert!(
            line.contains("version = \"0.3\"") && line.contains("default-features = false"),
            "{line}"
        );
    }
}

mod limits_and_fixes {
    use super::*;
    use flexibility::baseline::{Adjustment, XofY};
    use flexibility::{EnergyEnvelope, Level, kwh};

    /// limits-and-fixes/SR-001: X-of-Y history lines up by local time, or is refused.
    #[test]
    fn sr_014_001_history_lines_up_by_local_time() {
        let target = day_of(date(2026, 10, 26)).slice(69..=76).unwrap();
        let event = Window::new(target.start(), target.end()).unwrap();
        let params = XofY {
            x: 1,
            y: 2,
            adjustment: Adjustment::None,
        };
        let by_number = [
            Series::filled(
                day_of(date(2026, 10, 25)).slice(69..=76).unwrap(),
                w(10_000),
            ),
            Series::filled(day_of(date(2026, 10, 24)).slice(69..=76).unwrap(), w(5_000)),
        ];
        assert!(baseline::xofy(&target, event, &by_number, None, params).is_err());
    }

    /// limits-and-fixes/SR-002: a rebound baseline must cover the order.
    #[test]
    fn sr_014_002_rebound_needs_the_order_covered() {
        let m = Series::filled(day(), w(7_000));
        let b = baseline::mbma(&m, win(17, 0, 18, 0), baseline::Mbma { n: 4, gap: 1 }).unwrap();
        let actual = m.over(win(17, 0, 18, 0)).unwrap();
        let ordered = Series::filled(actual.grid().clone(), Deviation::from_watts(-1_000));
        let s = settle(
            &b,
            &actual,
            &ordered,
            flexibility::MeasurementPoint::ConnectionPoint,
        )
        .unwrap();
        let alone = baseline::mbma(&m, win(18, 0, 19, 0), baseline::Mbma { n: 4, gap: 1 }).unwrap();
        assert!(
            s.rebound(
                &alone,
                &m.over(win(18, 0, 19, 0)).unwrap(),
                flexibility::MeasurementPoint::ConnectionPoint
            )
            .is_err()
        );
    }

    /// limits-and-fixes/SR-003: an impossible initial level is refused, not passed.
    #[test]
    fn sr_014_003_the_initial_level_is_checked() {
        let e = EnergyEnvelope::new(Envelope::unbounded(day().slice(1..=4).unwrap()), kwh!(20));
        assert!(matches!(
            e.level_always(Level::at_most(kwh!(9)), fuse()),
            Err(Error::InitialLevel { .. })
        ));
    }

    /// limits-and-fixes/SR-004: floors and bands keep the sign convention; trailing zeros are whole watts.
    #[test]
    fn sr_014_004_named_limits_and_text_are_exact() {
        let window = win(17, 0, 18, 0);
        assert_eq!(
            Limit::consumption_floor(window, w(2_000), dso())
                .bounds()
                .min(),
            Some(w(2_000))
        );
        assert_eq!(
            Limit::feed_in_floor(window, w(2_000), dso())
                .unwrap()
                .bounds()
                .max(),
            Some(w(-2_000))
        );
        assert!(Limit::feed_in_floor(window, w(-1), dso()).is_err());
        assert!(Limit::band(window, w(2), w(1), dso()).is_err());
        assert_eq!("5.0 W".parse::<flexibility::Power>().unwrap(), w(5));
        assert!("5.5 W".parse::<flexibility::Power>().is_err());
    }
}

#[cfg(feature = "iec104")]
mod iec104_conversion {
    use super::*;
    use flexibility::Rounding;
    use flexibility::iec104::{self, Direction, Point, Scale, wire};
    use wire::types::{Normalized, SetpointFloat, SetpointNormalized, SetpointScaled};

    const PARK: Point = Point {
        direction: Direction::FeedIn,
        scale: Scale::Normalized {
            full_scale: flexibility::mw!(10),
        },
    };
    const SITE: Point = Point {
        direction: Direction::Consumption,
        scale: Scale::Scaled {
            step: flexibility::kw!(1),
        },
    };

    /// convert-iec104/SR-001: the point list decides direction and scale; signs hold.
    #[test]
    fn sr_015_001_the_point_list_decides() {
        let park = iec104::limit(
            SetpointNormalized::new(Normalized(16_384)),
            PARK,
            win(17, 0, 18, 0),
            Rounding::Exact,
            dso(),
        )
        .unwrap();
        assert_eq!(park.bounds().min(), Some(w(-5_000_000)));
        assert!(
            iec104::limit(
                SetpointFloat::new(5.0),
                SITE,
                win(17, 0, 18, 0),
                Rounding::Exact,
                dso()
            )
            .is_err()
        );
    }

    /// convert-iec104/SR-002: a select sets nothing.
    #[test]
    fn sr_015_002_only_an_execute_sets_a_value() {
        assert!(
            iec104::limit(
                SetpointScaled::new(10).select(),
                SITE,
                win(17, 0, 18, 0),
                Rounding::Exact,
                dso()
            )
            .is_err()
        );
    }

    /// convert-iec104/SR-003: rounding is named, and toward zero never loosens a cap.
    #[test]
    fn sr_015_003_rounding_is_named_and_strict() {
        let thirty = SetpointNormalized::new(Normalized(9_830));
        assert!(iec104::limit(thirty, PARK, win(17, 0, 18, 0), Rounding::Exact, dso()).is_err());
        let s = iec104::setpoint(w(3_000_000), PARK, Rounding::TowardZero).unwrap();
        let back = iec104::limit(s, PARK, win(17, 0, 18, 0), Rounding::TowardZero, dso()).unwrap();
        assert!(back.bounds().min().unwrap() >= w(-3_000_000));
    }

    /// convert-iec104/SR-004: floats are read as typed; iec60870 without default features.
    #[test]
    fn sr_015_004_floats_are_exact_and_the_crate_light() {
        let kw_point = Point {
            direction: Direction::Consumption,
            scale: Scale::Float {
                unit: flexibility::kw!(1),
            },
        };
        assert_eq!(
            iec104::limit(
                SetpointFloat::new(4.2),
                kw_point,
                win(17, 0, 18, 0),
                Rounding::Exact,
                dso()
            )
            .unwrap()
            .bounds()
            .max(),
            Some(w(4_200))
        );
        assert!(
            iec104::limit(
                SetpointFloat::new(f32::INFINITY),
                kw_point,
                win(17, 0, 18, 0),
                Rounding::Exact,
                dso()
            )
            .is_err()
        );
        let line = include_str!("../Cargo.toml")
            .lines()
            .find(|l| l.starts_with("iec60870 = {"))
            .unwrap();
        // The version line is pinned by `bronze_bar::sr_029_004`.
        assert!(line.contains("default-features = false"), "{line}");
    }
}

#[cfg(feature = "cls")]
mod cls_conversion {
    use super::*;
    use flexibility::cls::{self, wire};

    fn control(json: &str) -> wire::wire::Control {
        serde_json::from_str(json).unwrap()
    }

    /// convert-cls/SR-001: consumption caps consumption, production caps feed-in.
    #[test]
    fn sr_016_001_signs_follow_the_direction() {
        let c = control(
            r#"{"limits": {"power": {"active": {"production": {"value": 3000, "active": true}}}}}"#,
        );
        assert_eq!(
            cls::limits(&c, at(17, 0), at(23, 0), &dso()).unwrap()[0]
                .bounds()
                .min(),
            Some(w(-3_000))
        );
    }

    /// convert-cls/SR-002: what CLS.EEDI refuses is refused; inactive sets nothing.
    #[test]
    fn sr_016_002_protocol_rules_hold() {
        for bad in [
            r#"{"limits": {"power": {"active": {"consumption": {"value": 0, "active": true}}}}}"#,
            r#"{"limits": {"power": {"active": {"consumption": {"value": 1, "active": true, "duration": 0}}}}}"#,
            r#"{"limits": {"power": {"active": {"consumption": {"value": -5, "active": true}}}}}"#,
        ] {
            assert!(
                cls::limits(&control(bad), at(17, 0), at(23, 0), &dso()).is_err(),
                "{bad}"
            );
        }
    }

    /// convert-cls/SR-003: a cap below the § 14a minimum is refused when applied.
    #[test]
    fn sr_016_003_the_guarantee_holds() {
        let c = control(
            r#"{"limits": {"power": {"active": {"consumption": {"value": 3000, "active": true}}}}}"#,
        );
        let all = Window::new(day().start(), day().end()).unwrap();
        let env = Envelope::unbounded(day())
            .guarantee(&flexibility::Guarantee::consumption(all, w(4_200), fuse()).unwrap())
            .unwrap();
        assert!(
            env.apply(&cls::limits(&c, at(17, 0), at(23, 0), &dso()).unwrap()[0])
                .is_err()
        );
    }

    /// convert-cls/SR-004 and ems-device-path/SR-004: cls-eedi 0.7, optional, without default features.
    #[test]
    fn sr_016_004_the_crate_is_pinned() {
        let line = include_str!("../Cargo.toml")
            .lines()
            .find(|l| l.starts_with("cls-eedi = {"))
            .unwrap();
        assert!(
            line.contains("version = \"0.7\"")
                && line.contains("default-features = false")
                && line.contains("optional = true"),
            "{line}"
        );
    }
}

// --- 018 offers from a pool -----------------------------------------------------------------------

mod pool_offers {
    use super::*;
    use flexibility::{
        Band, DeviationEnvelope, Disposition, EnergyEnvelope, Envelope, Level, Limit, MisfitKind,
        Power, Schedule, kwh,
    };

    fn battery(g: &Grid) -> EnergyEnvelope {
        let all = Window::new(g.start(), g.end()).unwrap();
        let power = Envelope::unbounded(g.clone())
            .apply(&Limit::band(all, kw!(-5), kw!(5), dso()).unwrap())
            .unwrap();
        EnergyEnvelope::new(power, kwh!(5))
            .level_always(Level::between(kwh!(1), kwh!(9)).unwrap(), dso())
            .unwrap()
    }

    /// pool-offers/SR-001: an ISP the offer does not name is never an offered 0 W.
    #[test]
    fn sr_018_001_a_gap_is_not_an_offered_zero() {
        let g = day().slice(69..=72).unwrap();
        let need = Band::new(
            Deviation::from_watts(-50_000),
            Deviation::from_watts(-10_000),
            Disposition::Requested,
        )
        .unwrap();
        let env = DeviationEnvelope::new(Series::filled(g.clone(), Some(need)), dso());
        let o = |w| Some(Deviation::from_watts(w));
        let gap = Series::new(g.clone(), vec![o(-20_000), o(-20_000), None, o(-20_000)]).unwrap();
        let m = env.check(&gap).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(
            (m[0].label.isp(), m[0].kind),
            (71, MisfitKind::NotOffered { band: need })
        );
        let zero = Series::new(g, vec![o(-20_000), o(-20_000), o(0), o(-20_000)]).unwrap();
        assert!(matches!(
            env.check(&zero).unwrap()[0].kind,
            MisfitKind::Outside { .. }
        ));
    }

    /// pool-offers/SR-002: no deviation in the steady headroom breaks a bound, inside or after
    /// the window.
    #[test]
    fn sr_018_002_the_steady_headroom_never_lets_a_level_out() {
        let g = day().slice(69..=76).unwrap();
        let b = battery(&g);
        let idle = Schedule::new(Series::filled(g.clone(), kw!(0)), dso());
        let hour = Window::new(g.start(), g.interval(72).unwrap().until()).unwrap();
        let h = b.steady_headroom(&idle, hour).unwrap().unwrap();
        assert_eq!(h.up, Some(Deviation::from_watts(4_000)));
        let shifted = |d: i64| {
            let values = g
                .numbers()
                .map(|isp| Power::from_watts(if isp <= 72 { d } else { 0 }))
                .collect();
            Schedule::new(Series::new(g.clone(), values).unwrap(), dso())
        };
        assert!(b.check(&shifted(4_000)).unwrap().fits());
        assert!(!b.check(&shifted(4_001)).unwrap().fits());
        assert!(b.check(&shifted(-4_000)).unwrap().fits());
        assert!(!b.check(&shifted(-4_001)).unwrap().fits());
    }

    /// pool-offers/SR-003: an end outside the deviation range is an error, never wrapped.
    #[test]
    fn sr_018_003_the_steady_headroom_overflows_loudly() {
        let g = day().slice(69..=69).unwrap();
        let all = Window::new(g.start(), g.end()).unwrap();
        let wide = EnergyEnvelope::new(
            Envelope::unbounded(g.clone())
                .apply(&Limit::consumption_cap(
                    all,
                    Power::from_watts(i64::MAX),
                    dso(),
                ))
                .unwrap(),
            kwh!(0),
        );
        let plan = Schedule::new(Series::filled(g, Power::from_watts(-1)), dso());
        assert!(matches!(
            wide.steady_headroom(&plan, all),
            Err(Error::Overflow { .. })
        ));
    }
}

// --- 019 the ems device path ----------------------------------------------------------------------

#[cfg(feature = "eebus")]
mod ems_device_path {
    use super::*;
    use flexibility::Rounding;
    use flexibility::eebus::wire::model::ScaledNumber;
    use flexibility::eebus::{self, Direction, LimitWrite};

    fn read(direction: Direction, value: ScaledNumber, rounding: Rounding) -> Result<Limit, Error> {
        eebus::limit(
            direction,
            &LimitWrite::active(value),
            at(17, 0),
            at(23, 0),
            rounding,
            dso(),
        )
        .map(Option::unwrap)
    }

    /// ems-device-path/SR-001: toward zero never loosens an acknowledged fraction; exact refuses it.
    #[test]
    fn sr_019_001_an_acknowledged_fraction_never_loosens_the_cap() {
        let ack = ScaledNumber::new(42_005, -1);
        let lpc = read(Direction::Consumption, ack, Rounding::TowardZero).unwrap();
        assert_eq!(lpc.bounds().max(), Some(w(4_200)));
        let lpp = read(Direction::Production, ack, Rounding::TowardZero).unwrap();
        assert_eq!(lpp.bounds().min(), Some(w(-4_200)));
        let exact = read(Direction::Consumption, ack, Rounding::Exact).unwrap_err();
        assert!(
            matches!(
                exact,
                Error::Unrepresentable {
                    protocol: "EEBUS",
                    field: "limit",
                    ..
                }
            ) && exact.to_string().contains("4200.5"),
            "{exact}"
        );
    }

    /// ems-device-path/SR-002: an open-ended write refuses what a timed one refuses and carries
    /// the same use case and magnitude.
    #[test]
    fn sr_019_002_an_open_ended_write_carries_what_a_timed_one_does() {
        let evening = win(17, 0, 19, 0);
        let band = Limit::new(
            evening,
            flexibility::Bounds::new(Some(w(-1)), Some(w(1))).unwrap(),
            dso(),
        );
        for (limit, when) in [
            (band, at(17, 0)),
            (Limit::consumption_cap(evening, w(-1), dso()), at(17, 0)),
            (Limit::consumption_cap(evening, w(4_200), dso()), at(19, 0)),
        ] {
            assert!(matches!(
                eebus::write_open(&limit, when),
                Err(Error::Unrepresentable { .. })
            ));
        }
        let feed_in = Limit::feed_in_cap(win(12, 0, 13, 0), w(3_000), dso()).unwrap();
        assert_eq!(
            eebus::write_open(&feed_in, at(12, 0)).unwrap(),
            (Direction::Production, LimitWrite::active(3_000))
        );
    }

    /// ems-device-path/SR-003: a scale beyond the range of watts is an error, never wrapped.
    #[test]
    fn sr_019_003_an_extreme_scale_is_refused_not_wrapped() {
        for value in [
            ScaledNumber::new(1, 19),
            ScaledNumber::new(i64::MAX, i16::MAX),
        ] {
            for rounding in [Rounding::Exact, Rounding::TowardZero] {
                assert!(matches!(
                    read(Direction::Consumption, value, rounding),
                    Err(Error::Unrepresentable { .. })
                ));
            }
        }
        let tiny = read(
            Direction::Consumption,
            ScaledNumber::new(5, i16::MIN),
            Rounding::TowardZero,
        )
        .unwrap();
        assert_eq!(tiny.bounds().max(), Some(Power::ZERO));
    }
}

#[cfg(feature = "openadr")]
mod openadr_1_1 {
    use super::*;
    use flexibility::jiff::Timestamp;
    use flexibility::openadr::{self, wire};
    use flexibility::{Limit, Rounding};
    use wire::model::{Event, ObjectId, Program, Report};

    fn t(s: &str) -> Timestamp {
        s.parse().unwrap()
    }

    fn day() -> Window {
        Window::new(t("2026-03-14T00:00:00Z"), t("2026-03-15T00:00:00Z")).unwrap()
    }

    fn event(descriptors: &str, payloads: &str, period: &str) -> Event {
        serde_json::from_str(&format!(
            r#"{{"id": "e1", "programID": "p1",
                "createdDateTime": "2026-03-13T12:00:00Z", "modificationDateTime": "2026-03-13T12:00:00Z",
                "payloadDescriptors": [{descriptors}], "intervalPeriod": {period},
                "intervals": [{{"id": 0, "payloads": [{payloads}]}}]}}"#
        ))
        .unwrap()
    }

    const HOUR: &str = r#"{"start": "2026-03-14T00:00:00Z", "duration": "PT1H"}"#;
    const FEEDER: &str =
        r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "payloadLabel": "feeder", "units": "KW"}"#;

    fn limits(e: &Event, program: Option<&Program>) -> Result<Vec<Limit>, Error> {
        openadr::limits(&e.content, program, day(), day().from(), &dso())
    }

    /// openadr-1-1/SR-001: a labelled capacity limit is read, never skipped.
    #[test]
    fn sr_020_001_a_labelled_cap_is_read() {
        let feeder = r#"{"type": "feeder", "values": [7.56]}"#;
        let caps = limits(&event(FEEDER, feeder, HOUR), None).unwrap();
        assert_eq!(caps[0].bounds().max(), Some(w(7_560)));
        let program: Program = serde_json::from_str(&format!(
            r#"{{"id": "p1", "programName": "p", "createdDateTime": "2026-03-01T00:00:00Z",
                "modificationDateTime": "2026-03-01T00:00:00Z", "eventPayloadDescriptors": [{FEEDER}]}}"#
        ))
        .unwrap();
        let bare = event(r#"{"payloadType": "PRICE"}"#, feeder, HOUR);
        assert_eq!(limits(&bare, Some(&program)).unwrap(), caps);
    }

    /// openadr-1-1/SR-002: two payloads of one resolved capacity type are refused, naming both.
    #[test]
    fn sr_020_002_two_caps_of_one_type_are_refused() {
        let kw = r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}"#;
        let both = r#"{"type": "feeder", "values": [7]}, {"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}"#;
        let err = limits(&event(&format!("{FEEDER}, {kw}"), both, HOUR), None).unwrap_err();
        assert!(
            err.to_string().contains("feeder and IMPORT_CAPACITY_LIMIT"),
            "{err}"
        );
    }

    /// openadr-1-1/SR-003: a labelled USAGE reading is read with its label's units.
    #[test]
    fn sr_020_003_labelled_usage_is_read() {
        let report: Report = serde_json::from_str(
            r#"{"id": "r1", "eventID": "e1", "clientID": "ven-client-1", "clientName": "ven-1",
                "createdDateTime": "2026-03-14T02:00:00Z", "modificationDateTime": "2026-03-14T02:00:00Z",
                "payloadDescriptors": [{"payloadType": "USAGE", "payloadLabel": "meter", "units": "KWH"}],
                "resources": [{"resourceName": "m",
                    "intervalPeriod": {"start": "2026-03-14T00:00:00Z", "duration": "PT1H"},
                    "intervals": [{"id": 0, "payloads": [{"type": "meter", "values": [3]}]}]}]}"#,
        )
        .unwrap();
        let grid = Grid::new(
            t("2026-03-14T00:00:00Z"),
            IspDuration::from_minutes(60).unwrap(),
            1,
            flexibility::jiff::tz::TimeZone::UTC,
        )
        .unwrap();
        let power = openadr::usage(&report.content, "m", None, &grid, Rounding::Exact).unwrap();
        assert_eq!(power.values(), [kw!(3)]);
    }

    /// openadr-1-1/SR-004: a start off a whole second is refused, not published floored.
    #[test]
    fn sr_020_004_a_start_is_a_whole_second() {
        let w = Window::new(t("2026-03-14T16:00:00.5Z"), t("2026-03-14T17:00:00Z")).unwrap();
        let cap = Limit::consumption_cap(w, kw!(1), dso());
        assert!(matches!(
            openadr::event(ObjectId::new("p1").unwrap(), &[cap]),
            Err(Error::Unrepresentable { field: "start", .. })
        ));
    }

    /// openadr-1-1/SR-005: a 3.0 programme (`payloadDescriptors`) gives no unit: `openadr`
    /// refuses it when read, naming the 1.1.0 keys, so no cap is read with a guessed unit.
    #[test]
    fn sr_020_005_no_unit_from_a_3_0_programme() {
        let old = serde_json::from_str::<Program>(
            r#"{"id": "p1", "programName": "p", "createdDateTime": "2026-03-01T00:00:00Z",
                "modificationDateTime": "2026-03-01T00:00:00Z",
                "payloadDescriptors": [{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}]}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(old.contains("eventPayloadDescriptors"), "{old}");
    }

    /// openadr-1-1/SR-006: one `openadr`, the 1.1.0 line, reachable as `flexibility::openadr::wire`.
    #[test]
    fn sr_020_006_one_openadr_of_the_1_1_0_line() {
        let manifest = include_str!("../Cargo.toml");
        assert!(
            manifest
                .lines()
                .any(|l| l.starts_with(r#"openadr = { version = "0.16""#)),
            "openadr is not on the 0.16 (OpenADR 3 1.1.0) line"
        );
        let lock = include_str!("../Cargo.lock");
        assert_eq!(lock.matches("name = \"openadr\"").count(), 1);
        assert_eq!(wire::SPEC_VERSION, "1.1.0");
    }

    /// fuzz-received-bytes/SR-003: a report that does not name its client is refused.
    #[test]
    fn sr_031_003_a_report_names_its_client() {
        let without = r#"{"id": "r1", "eventID": "e1", "clientName": "ven-1", "resources": [],
            "createdDateTime": "2026-03-14T02:00:00Z", "modificationDateTime": "2026-03-14T02:00:00Z"}"#;
        let err = serde_json::from_str::<Report>(without).unwrap_err();
        assert!(err.to_string().contains("clientID"), "{err}");
    }

    /// fuzz-received-bytes/SR-004: the crate ships and links nothing of the fuzz targets.
    #[test]
    fn sr_031_004_fuzzing_stays_out_of_the_crate() {
        let manifest = include_str!("../Cargo.toml");
        assert!(!manifest.contains("fuzz"));
        assert!(!include_str!("../Cargo.lock").contains("libfuzzer"));
    }

    /// openadr-1-1/SR-007: a randomized cap is held from start − r until end + r.
    #[test]
    fn sr_020_007_randomization_widens_both_ways() {
        let kw = r#"{"payloadType": "IMPORT_CAPACITY_LIMIT", "units": "KW"}"#;
        let cap = r#"{"type": "IMPORT_CAPACITY_LIMIT", "values": [5]}"#;
        let random =
            r#"{"start": "2026-03-14T16:00:00Z", "duration": "PT1H", "randomizeStart": "PT10M"}"#;
        assert_eq!(
            limits(&event(kw, cap, random), None).unwrap()[0].window(),
            Window::new(t("2026-03-14T15:50:00Z"), t("2026-03-14T17:10:00Z")).unwrap()
        );
    }
}

// --- 022 eebus-failsafe ---------------------------------------------------------------------------

#[cfg(feature = "eebus")]
mod eebus_failsafe {
    use super::*;
    use flexibility::Rounding;
    use flexibility::eebus::{self, Direction, Failsafe};
    use flexibility::jiff::{SignedDuration, Timestamp};
    use std::time::Duration;

    const TWO_HOURS: Duration = Duration::from_secs(7_200);

    fn read(direction: Direction, f: &Failsafe, since: Timestamp) -> Result<Limit, Error> {
        eebus::failsafe(direction, f, since, Rounding::Exact, dso())
    }

    fn duration_refused(e: &Error) -> bool {
        matches!(
            e,
            Error::Unrepresentable {
                protocol: "EEBUS",
                field: "failsafe duration minimum",
                ..
            }
        )
    }

    /// eebus-failsafe/SR-001: LPC reads as a consumption cap, LPP as a feed-in cap, over exactly
    /// the least duration; a duration outside 2–24 h or a negative limit is refused.
    #[test]
    fn sr_022_001_a_failsafe_reads_with_its_sign_over_its_least_duration() {
        let f = Failsafe::new(4_200, TWO_HOURS);
        let lpc = read(Direction::Consumption, &f, at(16, 0)).unwrap();
        assert_eq!(lpc.bounds().max(), Some(w(4_200)));
        assert_eq!(lpc.window(), win(16, 0, 18, 0));
        let lpp = read(Direction::Production, &f, at(16, 0)).unwrap();
        assert_eq!(lpp.bounds().min(), Some(w(-4_200)));
        assert_eq!(lpp.window(), win(16, 0, 18, 0));
        let second = Duration::from_secs(1);
        for bad in [
            Duration::from_secs(7_199),
            Duration::from_secs(86_400) + second,
        ] {
            let e = read(Direction::Consumption, &Failsafe::new(4_200, bad), at(0, 0)).unwrap_err();
            assert!(duration_refused(&e), "{e}");
        }
        assert!(
            read(
                Direction::Consumption,
                &Failsafe::new(-1, TWO_HOURS),
                at(0, 0)
            )
            .is_err()
        );
    }

    /// eebus-failsafe/SR-002: stating a failsafe refuses the bounds a write refuses and a window
    /// outside 2–24 h; neither is clamped.
    #[test]
    fn sr_022_002_a_failsafe_is_refused_never_clamped() {
        let evening = win(16, 0, 18, 0);
        let band = Limit::new(
            evening,
            flexibility::Bounds::new(Some(w(-1)), Some(w(1))).unwrap(),
            dso(),
        );
        for limit in [band, Limit::consumption_cap(evening, w(-1), dso())] {
            assert!(matches!(
                eebus::write_failsafe([&limit]),
                Err(Error::Unrepresentable { field: "limit", .. })
            ));
        }
        for window in [
            win(16, 0, 17, 0),
            Window::new(at(0, 0), at(0, 0) + SignedDuration::from_hours(25)).unwrap(),
        ] {
            let e = eebus::write_failsafe([&Limit::consumption_cap(window, w(4_200), dso())])
                .unwrap_err();
            assert!(duration_refused(&e), "{e}");
        }
        let feed_in = Limit::feed_in_cap(win(8, 0, 12, 0), w(3_000), dso()).unwrap();
        assert_eq!(
            eebus::write_failsafe([&feed_in])
                .unwrap()
                .get(Direction::Production),
            Some(Failsafe::new(3_000, 2 * TWO_HOURS))
        );
    }

    /// eebus-failsafe/SR-003: an end beyond the time range is an error, never a wrapped window.
    #[test]
    fn sr_022_003_a_failsafe_end_beyond_the_range_is_refused() {
        let late = Timestamp::MAX - SignedDuration::from_hours(1);
        let e = read(
            Direction::Consumption,
            &Failsafe::new(4_200, TWO_HOURS),
            late,
        )
        .unwrap_err();
        assert!(duration_refused(&e), "{e}");
    }

    /// eebus-failsafe/SR-004: eebus optional, without default features; one copy. The version
    /// line is pinned by `bronze_bar::sr_029_004`.
    #[test]
    fn sr_022_004_eebus_is_pinned() {
        let manifest = include_str!("../Cargo.toml");
        assert!(manifest.lines().any(|l| l.starts_with("eebus = {")
            && l.contains("default-features = false")
            && l.contains("optional = true")));
        assert_eq!(
            include_str!("../Cargo.lock")
                .matches("name = \"eebus\"")
                .count(),
            1
        );
    }
}

#[cfg(feature = "eebus")]
mod eebus_nominal_max {
    use super::*;
    use flexibility::eebus::{self, Direction, NominalMax, ScaledNumber};
    use flexibility::{Bounds, Rounding};

    /// eebus-nominal-max/SR-001: LPC reads as at most +W, LPP as at least -W, the other side
    /// open, for device and contractual maxima alike.
    #[test]
    fn sr_023_001_a_nominal_maximum_bounds_its_side_with_its_sign() {
        for max in [NominalMax::contractual(30_000), NominalMax::device(30_000)] {
            let lpc = eebus::nominal_max(Direction::Consumption, max, Rounding::Exact).unwrap();
            assert_eq!(lpc, Bounds::at_most(w(30_000)));
            let lpp = eebus::nominal_max(Direction::Production, max, Rounding::Exact).unwrap();
            assert_eq!(lpp, Bounds::at_least(w(-30_000)));
            assert!(!lpp.contains(w(-30_001)) && !lpc.contains(w(30_001)));
            assert_eq!((lpc.min(), lpp.max()), (None, None));
        }
    }

    /// eebus-nominal-max/SR-002: a negative, absent or (exactly read) fractional value is
    /// refused naming the nominal maximum; toward zero takes the whole watts below it.
    #[test]
    fn sr_023_002_a_nominal_maximum_is_never_loosened() {
        let absent = ScaledNumber {
            number: None,
            ..ScaledNumber::whole(0)
        };
        let half = ScaledNumber::new(42_005, -1);
        for (value, rounding) in [
            (ScaledNumber::whole(-1), Rounding::TowardZero),
            (absent, Rounding::TowardZero),
            (half, Rounding::Exact),
        ] {
            for direction in [Direction::Consumption, Direction::Production] {
                let e = eebus::nominal_max(direction, NominalMax::Contractual(value), rounding)
                    .unwrap_err();
                assert!(
                    matches!(
                        e,
                        Error::Unrepresentable {
                            protocol: "EEBUS",
                            field: "nominal max",
                            ..
                        }
                    ),
                    "{e}"
                );
            }
        }
        let lpc = eebus::nominal_max(
            Direction::Consumption,
            NominalMax::Contractual(half),
            Rounding::TowardZero,
        );
        assert_eq!(lpc.unwrap(), Bounds::at_most(w(4_200)));
        let lpp = eebus::nominal_max(
            Direction::Production,
            NominalMax::Contractual(half),
            Rounding::TowardZero,
        );
        assert_eq!(lpp.unwrap(), Bounds::at_least(w(-4_200)));
    }
}

// --- 029 bronze-bar ------------------------------------------------------------------------------

mod bronze_bar {
    #[cfg(any(feature = "eebus", feature = "metering"))]
    use super::*;

    /// bronze-bar/SR-001: a statement that would merge is refused naming its field, never
    /// clamped; a valid one reads back per direction as its caps.
    #[cfg(feature = "eebus")]
    #[test]
    fn sr_029_001_a_failsafe_statement_never_merges() {
        use flexibility::Rounding;
        use flexibility::eebus::{self, Direction};
        let draw = Limit::consumption_cap(win(16, 0, 18, 0), w(4_200), dso());
        let feed = Limit::feed_in_cap(win(16, 0, 18, 0), w(0), dso()).unwrap();
        let values = eebus::write_failsafe([&draw, &feed]).unwrap();
        for (direction, cap) in [
            (Direction::Consumption, &draw),
            (Direction::Production, &feed),
        ] {
            let applied = values.get(direction).unwrap();
            let back = eebus::failsafe(direction, &applied, at(16, 0), Rounding::Exact, dso());
            assert_eq!(&back.unwrap(), cap);
        }
        let longer = Limit::feed_in_cap(win(16, 0, 19, 0), w(0), dso()).unwrap();
        let twice = Limit::consumption_cap(win(16, 0, 18, 0), w(3_000), dso());
        for (caps, field) in [
            (vec![&draw, &longer], "failsafe duration minimum"),
            (vec![&draw, &twice], "failsafe"),
            (vec![], "failsafe"),
        ] {
            assert!(
                matches!(
                    eebus::write_failsafe(caps),
                    Err(Error::Unrepresentable { field: f, .. }) if f == field
                ),
                "{field}"
            );
        }
    }

    /// bronze-bar/SR-002: the reader range-checks the direction it reads, LPP included.
    #[cfg(feature = "eebus")]
    #[test]
    fn sr_029_002_an_applied_failsafe_is_range_checked_per_direction() {
        use flexibility::Rounding;
        use flexibility::eebus::{self, Direction, Failsafe};
        use std::time::Duration;
        let read = |f: Failsafe| {
            eebus::failsafe(Direction::Production, &f, at(0, 0), Rounding::Exact, dso())
        };
        assert!(matches!(
            read(Failsafe::new(4_200, Duration::from_secs(3_600))),
            Err(Error::Unrepresentable {
                field: "failsafe duration minimum",
                ..
            })
        ));
        assert!(read(Failsafe::new(-1, Duration::from_secs(7_200))).is_err());
    }

    /// bronze-bar/SR-003: the § 14a guarantee keeps its watts under the edition config.
    #[cfg(feature = "metering")]
    #[test]
    fn sr_029_003_the_14a_guarantee_keeps_its_watts() {
        use flexibility::metering::{self, wire};
        use wire::dec;
        use wire::grid::para14a::{
            Anlage, Para14aConfig, SteuVeFallgruppe, mindestleistung_direktansteuerung,
            steuerbare_verbrauchseinrichtungen,
        };
        let config = Para14aConfig::bk6_22_300();
        let g = day();
        let all = Window::new(g.start(), g.end()).unwrap();
        for (device, kw, watts) in [
            (SteuVeFallgruppe::Waermepumpe, dec!(20.001), 8_001),
            (SteuVeFallgruppe::Ladepunkt, dec!(11), 4_200),
        ] {
            let steuve = steuerbare_verbrauchseinrichtungen(&[Anlage::new(device, kw)]).unwrap();
            let minimum = mindestleistung_direktansteuerung(&steuve[0], &config).unwrap();
            assert_eq!(
                metering::guarantee(minimum, all, dso()).unwrap().power(),
                w(watts)
            );
        }
    }

    /// bronze-bar/SR-004, prove-a-limit/SR-005 and audit-and-harden/SR-007: the stack crates on their current lines, each
    /// optional without default features, one copy each in the lockfile.
    #[test]
    fn sr_029_004_stack_crates_on_current_lines() {
        let manifest = include_str!("../Cargo.toml");
        let lock = include_str!("../Cargo.lock");
        for (name, line) in [
            ("cls-eedi", "0.7"),
            ("eebus", "0.22"),
            ("metering", "0.40"),
            ("iec60870", "0.7"),
        ] {
            let entry = format!(r#"{name} = {{ version = "{line}""#);
            assert!(
                manifest.lines().any(|l| l.starts_with(&entry)
                    && l.contains("default-features = false")
                    && l.contains("optional = true")),
                "{name} {line}"
            );
            assert_eq!(
                lock.matches(&format!("name = \"{name}\"\n")).count(),
                1,
                "{name}"
            );
        }
    }
}

// --- 030 prove a limit ----------------------------------------------------------------------------

mod prove_a_limit {
    use super::*;
    use flexibility::{Grid, IspDuration, Series};

    /// prove-a-limit/SR-004: only whole ISPs are judged, the range judged is returned, and none
    /// to judge is refused.
    #[test]
    fn sr_030_004_a_partly_covered_isp_is_never_judged() {
        let hot = Series::filled(day(), w(9_000));
        let cap = Limit::consumption_cap(win(17, 5, 17, 50), w(4_200), dso());
        let adherence = cap.check(&hot).unwrap();
        assert_eq!(adherence.judged, 70..=71);
        let isps: Vec<_> = adherence.violations.iter().map(|v| v.label.isp()).collect();
        assert_eq!(isps, [70, 71]);
        // Both ends on a boundary: all judged. The limit reaching past the grid is cut to it.
        let whole = Limit::consumption_cap(win(17, 0, 18, 0), w(4_200), dso());
        assert_eq!(whole.check(&hot).unwrap().judged, 69..=72);
        let evening = hot.slice(71..=80).unwrap();
        assert_eq!(whole.check(&evening).unwrap().judged, 71..=72);
        // Inside one ISP, across one boundary, and off the grid: nothing to judge.
        for window in [win(17, 1, 17, 11), win(17, 10, 17, 20)] {
            let cap = Limit::consumption_cap(window, w(4_200), dso());
            assert!(matches!(cap.check(&hot), Err(Error::NoData { .. })));
        }
        assert!(whole.check(&hot.slice(1..=4).unwrap()).is_err());
        // Per minute, only the cut minutes are lost.
        let minutes = Grid::new(
            at(17, 0),
            IspDuration::from_minutes(1).unwrap(),
            60,
            flexibility::jiff::tz::TimeZone::UTC,
        )
        .unwrap();
        let judged = cap
            .check(&Series::filled(minutes, w(9_000)))
            .unwrap()
            .judged;
        assert_eq!(judged, 6..=50);
    }

    #[cfg(feature = "cls")]
    mod evidence {
        use super::*;
        use flexibility::cls::{
            self,
            wire::engine::{Evidence, Stamp},
        };

        const T0: i64 = 1_796_140_800;

        /// Received at second `s`, answered a second later.
        fn record(sequence: u64, s: i64, code: u64, limits: &str) -> Evidence {
            let mut record: Evidence = serde_json::from_str(&format!(
                r#"{{"path": "controlBox", "route": "pump", "sequence": {sequence}, "requestId": "r{sequence}",
                    "received": {{"at": 0, "run": 1, "tick": 0}}, "errorNumber": {code}, "limits": {limits}}}"#
            ))
            .unwrap();
            record.received = stamp(s);
            record.dispatched = Some(stamp(s));
            record.completed = Some(stamp(s + 1));
            record
        }

        /// Second `s` on both clocks of a device that has run for a thousand seconds.
        fn stamp(s: i64) -> Stamp {
            Stamp {
                at: T0 + s,
                run: 1,
                tick: u64::try_from(1_000 + s).unwrap(),
            }
        }

        const CAP: &str = r#"{"consumption": {"value": 4200, "active": true, "duration": 7200}}"#;
        const LOOSER: &str = r#"{"consumption": {"value": 8000, "active": true, "duration": 60}}"#;
        const FEED_IN: &str = r#"{"production": {"value": 3000, "active": true}}"#;

        fn read(records: &[Evidence]) -> Result<Vec<Limit>, Error> {
            cls::in_force(records, stamp(9_500), second(9_000), "dso.example")
        }

        fn second(s: i64) -> flexibility::jiff::Timestamp {
            flexibility::jiff::Timestamp::from_second(T0 + s).unwrap()
        }

        fn seconds(limit: &Limit) -> (i64, i64) {
            let w = limit.window();
            (w.from().as_second() - T0, w.until().as_second() - T0)
        }

        /// The field an unreadable set of records is refused for.
        fn refused(records: &[Evidence]) -> &'static str {
            match read(records) {
                Err(Error::Unrepresentable { field, .. }) => field,
                other => panic!("{other:?}"),
            }
        }

        /// prove-a-limit/SR-001: a later accepted control ends the earlier one of its direction
        /// only, and an expired cap brings nothing back.
        #[test]
        fn sr_030_001_a_replaced_cap_never_comes_back() {
            let caps = read(&[
                record(3, 1_800, 0, LOOSER),
                record(1, 0, 0, CAP),
                record(2, 10, 0, FEED_IN),
            ])
            .unwrap();
            let read: Vec<_> = caps.iter().map(|c| (seconds(c), c.bounds())).collect();
            assert_eq!(
                read,
                [
                    ((1, 1_801), flexibility::Bounds::at_most(w(4_200))),
                    ((11, 9_000), flexibility::Bounds::at_least(w(-3_000))),
                    ((1_801, 1_860), flexibility::Bounds::at_most(w(8_000))),
                ]
            );
            assert_eq!(caps[0].provenance().reference(), "r1");
            assert_eq!(caps[0].provenance().issued_at(), second(0));
        }

        /// prove-a-limit/SR-002: a refused control changes nothing; an unknown outcome is refused.
        #[test]
        fn sr_030_002_only_accepted_controls_count() {
            let cap = record(1, 0, 0, CAP);
            let alone = read(std::slice::from_ref(&cap)).unwrap();
            let refusal = record(2, 1_800, 3, LOOSER);
            assert_eq!(read(&[cap.clone(), refusal]).unwrap(), alone);
            let mut pending = record(2, 1_800, 0, LOOSER);
            pending.completed = None;
            assert_eq!(refused(&[cap.clone(), pending.clone()]), "completed");
            pending.error_number = None;
            assert_eq!(refused(&[cap.clone(), pending.clone()]), "errorNumber");
            // Received only after the period read: it cannot matter.
            pending.received = stamp(9_000);
            pending.dispatched = None;
            assert_eq!(read(&[cap, pending]).unwrap(), alone);
        }

        /// prove-a-limit/SR-003: contradictory or undetermined records are refused by field.
        #[test]
        fn sr_030_003_contradictory_records_are_refused() {
            let a = record(1, 0, 0, CAP);
            assert_eq!(
                read(&[a.clone(), a.clone()]).unwrap(),
                read(std::slice::from_ref(&a)).unwrap()
            );
            assert_eq!(refused(&[a.clone(), record(1, 0, 0, LOOSER)]), "sequence");
            // Answered before the control it replaced.
            let b = record(2, 9, 0, LOOSER);
            let mut slow = a.clone();
            slow.completed = Some(stamp(11));
            assert_eq!(refused(&[slow, b.clone()]), "completed");
            // Numbered against their time, by the steady clock or by the run.
            assert_eq!(refused(&[record(1, 10, 0, CAP), b.clone()]), "received");
            let mut restarted = a.clone();
            for stamp in [&mut restarted.dispatched, &mut restarted.completed] {
                stamp.as_mut().unwrap().run = 2;
            }
            assert_eq!(refused(&[restarted.clone(), b.clone()]), "exported");
            restarted.received.run = 2;
            assert_eq!(refused(&[restarted]), "exported");
            // The wall clock was set back or forward, also past the end of the period.
            for at in [T0 - 60, T0 + 60, T0 + 9_000, i64::MIN, i64::MAX] {
                let mut stepped = b.clone();
                stepped.received.at = at;
                assert_eq!(refused(&[a.clone(), stepped]), "received");
            }
            let mut other = record(2, 9, 0, LOOSER);
            other.route = "wallbox".into();
            assert_eq!(refused(&[a.clone(), other]), "route");
            let mut early = a.clone();
            early.dispatched = None;
            early.completed = Some(stamp(-1));
            assert_eq!(refused(&[early]), "completed");
            for (dispatched, field) in [(-1, "dispatched"), (2, "completed")] {
                let mut late = a.clone();
                late.dispatched = Some(stamp(dispatched));
                assert_eq!(refused(&[late]), field);
            }
            for exported in [
                Stamp {
                    tick: 0,
                    ..stamp(9_500)
                },
                Stamp {
                    run: 0,
                    ..stamp(9_500)
                },
                Stamp {
                    tick: u64::MAX,
                    ..stamp(9_500)
                },
                Stamp {
                    run: u64::MAX,
                    tick: u64::MAX,
                    at: i64::MAX,
                },
                stamp(8_999),
            ] {
                let read = cls::in_force([&a], exported, second(9_000), "dso.example");
                assert!(
                    matches!(
                        read,
                        Err(Error::Unrepresentable {
                            field: "exported",
                            ..
                        })
                    ),
                    "{read:?}"
                );
            }
            for (limits, field) in [
                (
                    r#"{"consumption": {"value": 0, "active": true}}"#,
                    "consumption limit",
                ),
                (
                    r#"{"production": {"value": -1, "active": true}}"#,
                    "production limit",
                ),
                (
                    r#"{"consumption": {"value": 1, "active": true, "duration": 0}}"#,
                    "duration",
                ),
            ] {
                assert_eq!(refused(&[record(1, 0, 0, limits)]), field);
            }
        }

        /// fuzz-received-bytes/SR-005: the device's numbers order controls of one second, and a
        /// missing number is refused, unless it can only come after the period read.
        #[test]
        fn sr_031_005_records_are_read_by_number() {
            let (cap, looser) = (record(1, 0, 0, CAP), record(2, 0, 0, LOOSER));
            let last = read(&[looser.clone(), cap.clone()]).unwrap();
            assert_eq!(last.len(), 1);
            assert_eq!(last[0].bounds().max(), Some(w(8_000)));

            let third = record(3, 1_800, 0, LOOSER);
            assert_eq!(refused(&[cap.clone(), third]), "sequence");
            // The missing one may have come before the period ended; one after it cannot matter.
            assert_eq!(
                refused(&[cap.clone(), record(3, 9_000, 0, CAP)]),
                "sequence"
            );
            let later = [record(2, 9_000, 0, CAP), record(4, 9_001, 0, CAP)];
            let alone = read(std::slice::from_ref(&cap)).unwrap();
            assert_eq!(
                read(&[std::slice::from_ref(&cap), &later[..]].concat()).unwrap(),
                alone
            );

            // A failsafe setting has a number but limits nothing, answered or not.
            let mut failsafe = looser;
            failsafe.limits = None;
            failsafe.error_number = None;
            let read = read(&[cap, failsafe, record(3, 1_800, 0, LOOSER)]).unwrap();
            assert_eq!(read.len(), 2);
        }
    }
}
