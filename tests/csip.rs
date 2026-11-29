//! The `csip` converter: CSIP-AUS import and export limits as an envelope.
#![cfg(feature = "csip")]

use flexibility::csip::{self, wire};
use flexibility::jiff::Timestamp;
use flexibility::jiff::tz::TimeZone;
use flexibility::{Envelope, Error, Grid, IspDuration, Provenance, kw, w};
use wire::csip_aus::{ActivePower, Mode, SiteMode};
use wire::schedule::{Event, Offset, Termination, Window};

const NMI: &str = "NMI-4001";

fn noon() -> i64 {
    "2026-12-01T02:00:00Z"
        .parse::<Timestamp>()
        .unwrap()
        .as_second()
}

/// Four quarter hours from noon in Sydney (02:00 UTC).
fn grid() -> Grid {
    Grid::new(
        Timestamp::from_second(noon()).unwrap(),
        IspDuration::FIFTEEN_MINUTES,
        4,
        TimeZone::get("Australia/Sydney").unwrap(),
    )
    .unwrap()
}

fn kw_power(kw: i16) -> ActivePower {
    ActivePower {
        value: kw,
        multiplier: 3,
    }
}

struct Control {
    id: u128,
    mode: Mode,
    kw: i16,
    primacy: u8,
    created: i64,
    start: i64,
    seconds: u32,
}

fn event(c: &Control) -> Event<SiteMode<'static>, ActivePower> {
    Event {
        id: c.id,
        mode: SiteMode {
            connection_point: NMI,
            mode: c.mode,
        },
        value: kw_power(c.kw),
        primacy: c.primacy,
        created: c.created,
        received: c.created,
        window: Window::new(c.start, c.seconds, Offset::default(), Offset::default()).unwrap(),
        termination: None,
    }
}

fn control(id: u128, mode: Mode, kw: i16) -> Control {
    Control {
        id,
        mode,
        kw,
        primacy: 1,
        created: noon() - 3_600,
        start: noon(),
        seconds: 3_600,
    }
}

fn server() -> Provenance {
    Provenance::new(
        "utility.example",
        "csip",
        Timestamp::from_second(noon()).unwrap(),
    )
}

fn envelope(
    events: &[Event<SiteMode<'_>, ActivePower>],
    defaults: &[(Mode, ActivePower)],
) -> Result<Envelope, Error> {
    csip::envelope(events, NMI, defaults, &grid(), &server())
}

#[test]
fn import_is_a_consumption_cap_and_export_a_feed_in_cap() {
    let e = envelope(
        &[
            event(&control(1, Mode::Import, 7)),
            event(&control(2, Mode::Export, 3)),
        ],
        &[],
    )
    .unwrap();
    for isp in 1..=4 {
        assert_eq!(e.bounds(isp).unwrap().max(), Some(kw!(7)));
        assert_eq!(e.bounds(isp).unwrap().min(), Some(kw!(-3)));
    }
    assert!(
        e.max_source(1)
            .unwrap()
            .reference()
            .ends_with("opModImpLimW")
    );
}

#[test]
fn a_negative_export_limit_demands_import() {
    let e = envelope(&[event(&control(1, Mode::Export, -2))], &[]).unwrap();
    assert_eq!(e.bounds(1).unwrap().min(), Some(kw!(2)));
}

#[test]
fn a_newer_control_replaces_an_older_one_even_when_looser() {
    let older = control(1, Mode::Export, 1);
    let newer = Control {
        created: noon() - 1_800,
        ..control(2, Mode::Export, 3)
    };
    let e = envelope(&[event(&older), event(&newer)], &[]).unwrap();
    // Not the tightest: CSIP's newest control of equal primacy is the one in force.
    assert_eq!(e.bounds(1).unwrap().min(), Some(kw!(-3)));
    assert_eq!(
        e.min_source(1).unwrap().reference(),
        "DERControl 00000000000000000000000000000002 opModExpLimW"
    );
}

#[test]
fn a_higher_primacy_program_wins_over_a_newer_control() {
    let urgent = Control {
        primacy: 0,
        ..control(1, Mode::Export, 5)
    };
    let newer = Control {
        created: noon() - 1_800,
        ..control(2, Mode::Export, 1)
    };
    let e = envelope(&[event(&urgent), event(&newer)], &[]).unwrap();
    assert_eq!(e.bounds(1).unwrap().min(), Some(kw!(-5)));
}

#[test]
fn a_change_inside_an_isp_constrains_the_whole_isp() {
    // From 12:05 for 20 minutes: ISPs 1 (12:00–12:15) and 2 (12:15–12:30) both see it.
    let late = Control {
        start: noon() + 300,
        seconds: 1_200,
        ..control(1, Mode::Export, 1)
    };
    let e = envelope(&[event(&late)], &[(Mode::Export, kw_power(5))]).unwrap();
    assert_eq!(e.bounds(1).unwrap().min(), Some(kw!(-1)));
    assert_eq!(e.bounds(2).unwrap().min(), Some(kw!(-1)));
    assert_eq!(e.bounds(3).unwrap().min(), Some(kw!(-5)));
    assert_eq!(
        e.min_source(3).unwrap().reference(),
        "DefaultDERControl opModExpLimW"
    );
}

#[test]
fn a_cancelled_control_gives_way_to_the_default() {
    let mut cancelled = event(&control(1, Mode::Import, 2));
    cancelled.termination = Some(Termination::Cancelled(noon() + 1_800));
    let e = envelope(&[cancelled], &[(Mode::Import, kw_power(10))]).unwrap();
    assert_eq!(e.bounds(2).unwrap().max(), Some(kw!(2)));
    assert_eq!(e.bounds(3).unwrap().max(), Some(kw!(10)));
}

#[test]
fn other_sites_and_gross_limits_are_not_the_connection_point() {
    let mut elsewhere = event(&control(1, Mode::Import, 1));
    elsewhere.mode.connection_point = "NMI-9999";
    let generation = event(&control(2, Mode::Generation, 1));
    let e = envelope(&[elsewhere, generation], &[]).unwrap();
    assert_eq!(e.bounds(1).unwrap().max(), None);
    assert_eq!(e.bounds(1).unwrap().min(), None);
}

#[test]
fn a_fraction_of_a_watt_or_an_unordered_pair_is_refused() {
    let mut half = event(&control(1, Mode::Import, 1));
    half.value = ActivePower {
        value: 15,
        multiplier: -1,
    };
    let err = envelope(&[half], &[]).unwrap_err();
    assert!(err.to_string().contains("15 × 10^-1 W"), "{err}");
    // Two controls of equal primacy and creation time cannot be ordered.
    let a = event(&control(1, Mode::Import, 1));
    let b = event(&control(2, Mode::Import, 2));
    assert!(matches!(
        envelope(&[a, b], &[]),
        Err(Error::Unrepresentable {
            protocol: "CSIP-AUS",
            ..
        })
    ));
}

#[test]
fn whole_watts_in_any_multiplier() {
    let mut e = event(&control(1, Mode::Import, 1));
    e.value = ActivePower {
        value: 42_00,
        multiplier: -2,
    };
    assert_eq!(
        envelope(&[e], &[]).unwrap().bounds(1).unwrap().max(),
        Some(w!(42))
    );
}
