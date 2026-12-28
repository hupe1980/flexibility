//! 003 user stories 1 and 3: settle an order the way UFTP does, and compare one hash.

mod common;

use common::{agr, day, win};
use flexibility::MeasurementPoint;
use flexibility::baseline::{self, Mbma};
use flexibility::jiff::Timestamp;
use flexibility::jiff::tz::TimeZone;
use flexibility::{
    Deviation, Difference, Error, Grid, IspDuration, Power, Provenance, Schedule, Series, Window,
    kw, kwh, mw, settle,
};

fn grid(n: u32) -> Grid {
    Grid::new(
        Timestamp::UNIX_EPOCH,
        IspDuration::FIFTEEN_MINUTES,
        n,
        TimeZone::UTC,
    )
    .unwrap()
}

fn declared(g: &Grid, level: Power) -> flexibility::Baseline {
    let who = Provenance::new("agr.example", "d-prognosis", Timestamp::UNIX_EPOCH);
    let all = Window::new(g.start(), g.end()).unwrap();
    baseline::dprognosis(&Schedule::new(Series::filled(g.clone(), level), who), all).unwrap()
}

fn mw_of(p: Power) -> i64 {
    p.watts() / 1_000_000
}

/// UFTP 3.1 § 2.6, "Settlement example": baseline 10 MW, 2 MW ordered down.
#[test]
fn the_uftp_settlement_example_row_for_row() {
    let g = grid(5);
    let actual = Series::new(g.clone(), vec![mw!(7), mw!(8), mw!(9), mw!(10), mw!(11)]).unwrap();
    let ordered = Series::filled(g.clone(), Deviation::from_watts(-2_000_000));
    let s = settle(
        &declared(&g, mw!(10)),
        &actual,
        &ordered,
        MeasurementPoint::ConnectionPoint,
    )
    .unwrap();
    let rows: Vec<(i64, i64, i64)> = s
        .lines()
        .iter()
        .map(|l| {
            (
                mw_of(l.actual),
                l.delivered.watts() / 1_000_000,
                mw_of(l.deficiency),
            )
        })
        .collect();
    // allocation, delivered (signed, consumption positive), power deficiency
    assert_eq!(
        rows,
        [(7, -2, 0), (8, -2, 0), (9, -1, 1), (10, 0, 2), (11, 0, 3)]
    );
}

#[test]
fn upward_orders_mirror_the_rule() {
    let g = grid(3);
    let actual = Series::new(g.clone(), vec![mw!(11), mw!(13), mw!(9)]).unwrap();
    let ordered = Series::filled(g.clone(), Deviation::from_watts(2_000_000));
    let s = settle(
        &declared(&g, mw!(10)),
        &actual,
        &ordered,
        MeasurementPoint::ConnectionPoint,
    )
    .unwrap();
    let rows: Vec<(i64, i64)> = s
        .lines()
        .iter()
        .map(|l| (l.delivered.watts() / 1_000_000, mw_of(l.deficiency)))
        .collect();
    assert_eq!(rows, [(1, 1), (2, 0), (0, 3)]);
}

#[test]
fn no_order_settles_nothing_and_totals_are_energy() {
    let g = grid(2);
    let actual = Series::new(g.clone(), vec![kw!(3), kw!(9)]).unwrap();
    let ordered = Series::new(
        g.clone(),
        vec![Deviation::ZERO, Deviation::from_watts(-4_000)],
    )
    .unwrap();
    let s = settle(
        &declared(&g, kw!(10)),
        &actual,
        &ordered,
        MeasurementPoint::ConnectionPoint,
    )
    .unwrap();
    assert_eq!(
        (s.lines()[0].delivered, s.lines()[0].deficiency),
        (Deviation::ZERO, Power::ZERO)
    );
    // ISP 2: 1 kW delivered of 4 kW ordered, for a quarter hour.
    assert_eq!(s.delivered().to_string(), "-250 Wh");
    assert_eq!(s.deficiency().to_string(), "750 Wh");
}

#[test]
fn inputs_on_different_grids_are_refused() {
    let base = declared(&grid(3), kw!(1));
    let other = Series::filled(grid(4), kw!(1));
    let ordered = Series::filled(grid(3), Deviation::ZERO);
    assert!(matches!(
        settle(&base, &other, &ordered, MeasurementPoint::ConnectionPoint),
        Err(Error::GridMismatch { .. })
    ));
}

fn evening_settlement(measured: &Series<Power>) -> flexibility::Settlement {
    let evening = win(17, 0, 19, 0);
    let base = baseline::mbma(measured, evening, Mbma { n: 4, gap: 1 }).unwrap();
    let actual = measured.over(evening).unwrap();
    let ordered = Series::filled(actual.grid().clone(), Deviation::from_watts(-3_000));
    settle(&base, &actual, &ordered, MeasurementPoint::ConnectionPoint).unwrap()
}

fn site() -> Vec<Power> {
    (1..=96)
        .map(|isp| {
            if (69..=76).contains(&isp) {
                kw!(4)
            } else {
                kw!(7)
            }
        })
        .collect()
}

#[test]
fn both_sides_get_the_same_digest() {
    let ours = Series::new(day(), site()).unwrap();
    let theirs = Series::new(
        common::day_of(flexibility::jiff::civil::date(2026, 12, 1)),
        site().into_iter().collect(),
    )
    .unwrap();
    let (a, b) = (evening_settlement(&ours), evening_settlement(&theirs));
    assert_eq!(a.digest(), b.digest());
    assert_eq!(a.diff(&b), None);
    assert_eq!(a.lines()[0].delivered, Deviation::from_watts(-3_000));
}

#[test]
fn a_changed_meter_value_is_named() {
    let ours = Series::new(day(), site()).unwrap();
    let mut changed = site();
    changed[70] = Power::from_watts(4_001); // ISP 71
    let theirs = Series::new(day(), changed).unwrap();
    let (a, b) = (evening_settlement(&ours), evening_settlement(&theirs));
    assert_ne!(a.digest(), b.digest());
    let Some(Difference::Line {
        isp,
        field,
        ours,
        theirs,
    }) = a.diff(&b)
    else {
        panic!("{:?}", a.diff(&b))
    };
    assert_eq!(
        (isp.isp(), field, ours, theirs),
        (71, "actual", 4_000, 4_001)
    );
    assert_eq!(isp.to_string(), "ISP 71 (17:30–17:45 +01:00)");
    // A change outside the event changes only the MBMA input: the baseline digest is named.
    let mut morning = site();
    morning[10] = Power::from_watts(7_001);
    let c = evening_settlement(&Series::new(day(), morning).unwrap());
    assert!(
        matches!(
            a.diff(&c),
            Some(Difference::Input {
                name: "baseline",
                ..
            })
        ),
        "{:?}",
        a.diff(&c)
    );
}

#[test]
fn a_settlement_reads_as_lines_and_a_digest() {
    let s = evening_settlement(&Series::new(day(), site()).unwrap());
    let text = s.to_string();
    assert!(text.starts_with("ISP 69 (17:00–17:15 +01:00): baseline 7 kW, actual 4 kW, ordered -3 kW, delivered -3 kW, deficiency 0 W"), "{text}");
    assert!(text.contains(&s.digest().to_string()));
    assert!(
        s.canonical().starts_with(r#"{"grid":"#)
            && s.canonical()
                .contains(r#""profile":"flexibility.settlement@1""#),
        "{}",
        s.canonical()
    );
    let _ = agr();
}

/// audit-and-harden/SR-004: an order in both directions shows both, and the receipt is the one
/// earlier versions wrote.
#[test]
fn sr_032_004_delivery_in_both_directions_does_not_read_as_none() {
    let g = grid(2);
    let settled = |actual: [Power; 2], ordered: [i64; 2]| {
        settle(
            &declared(&g, kw!(5)),
            &Series::new(g.clone(), actual.to_vec()).unwrap(),
            &Series::new(g.clone(), ordered.map(Deviation::from_watts).to_vec()).unwrap(),
            MeasurementPoint::ConnectionPoint,
        )
        .unwrap()
    };
    let both = settled([kw!(2), kw!(8)], [-3_000, 3_000]);
    assert_eq!(both.delivered(), kwh!(0));
    assert_eq!(both.delivered_up(), kwh!(0.75));
    assert_eq!(both.delivered_down(), kwh!(-0.75));
    let text = both.to_string();
    assert!(
        text.contains(": delivered 750 Wh and -750 Wh, deficiency 0 Wh"),
        "{text}"
    );
    let canonical = both.canonical();
    assert!(
        canonical.contains(r#""totals":{"deficiency_ws":0,"delivered_ws":0}"#),
        "{canonical}"
    );
    let read = flexibility::Settlement::from_canonical(&canonical, TimeZone::UTC).unwrap();
    assert_eq!(read, both);

    let down = settled([kw!(2), kw!(5)], [-3_000, -3_000]);
    assert_eq!(down.delivered_up(), kwh!(0));
    assert_eq!(down.delivered(), down.delivered_down());
    assert!(
        down.to_string()
            .contains(": delivered -750 Wh, deficiency 750 Wh")
    );
}
