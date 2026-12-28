//! The `csip` converter: CSIP-AUS import and export limits as an envelope.
#![cfg(feature = "csip")]

use flexibility::csip::{self, wire};
use flexibility::jiff::Timestamp;
use flexibility::jiff::tz::TimeZone;
use flexibility::{Envelope, Error, Grid, IspDuration, Power, Provenance, kw, w};
use proptest::prelude::*;
use wire::csip_aus::{ActivePower, Mode};
use wire::schedule::{Event, Offset, Overlap, Timeline, Window};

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

fn event(c: &Control) -> Event<Mode, ActivePower> {
    Event {
        id: c.id,
        mode: c.mode,
        value: kw_power(c.kw),
        primacy: c.primacy,
        created: c.created,
        received: c.created,
        window: Window::new(c.start, c.seconds, Offset::default(), Offset::default()).unwrap(),
        terminated: None,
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
    events: &[Event<Mode, ActivePower>],
    defaults: &[(Mode, ActivePower)],
) -> Result<Envelope, Error> {
    csip::envelope(events, Overlap::Displace, defaults, &grid(), &server())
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
    cancelled.terminated = Some(noon() + 1_800);
    let e = envelope(&[cancelled], &[(Mode::Import, kw_power(10))]).unwrap();
    assert_eq!(e.bounds(2).unwrap().max(), Some(kw!(2)));
    assert_eq!(e.bounds(3).unwrap().max(), Some(kw!(10)));
}

#[test]
fn gross_limits_and_storage_targets_are_not_the_connection_point() {
    let others =
        [Mode::Generation, Mode::Load, Mode::StorageTarget].map(|m| event(&control(1, m, 1)));
    let e = envelope(&others, &[]).unwrap();
    assert_eq!(e.bounds(1).unwrap().max(), None);
    assert_eq!(e.bounds(1).unwrap().min(), None);
}

#[test]
fn a_fraction_of_a_watt_or_a_repeated_mrid_is_refused() {
    let mut half = event(&control(1, Mode::Import, 1));
    half.value = ActivePower {
        value: 15,
        multiplier: -1,
    };
    let err = envelope(&[half], &[]).unwrap_err();
    assert!(err.to_string().contains("15 × 10^-1 W"), "{err}");
    let twice = [
        event(&control(1, Mode::Import, 1)),
        event(&control(1, Mode::Import, 2)),
    ];
    let err = envelope(&twice, &[]).unwrap_err().to_string();
    assert!(err.contains("mRID"), "{err}");
}

/// Equal primacy and creation time: the greater mRID, whichever comes first in the list.
#[test]
fn the_greater_mrid_breaks_a_tie() {
    let a = event(&control(1, Mode::Import, 1));
    let b = event(&control(2, Mode::Import, 2));
    for pair in [[a.clone(), b.clone()], [b, a]] {
        let e = envelope(&pair, &[]).unwrap();
        assert_eq!(e.bounds(1).unwrap().max(), Some(kw!(2)));
    }
}

/// The two editions of IEEE 2030.5 differ once the control on top has ended.
#[test]
fn the_overlap_rule_says_whether_a_displaced_control_resumes() {
    let long = control(1, Mode::Export, 1);
    let short = Control {
        primacy: 0,
        start: noon() + 900,
        seconds: 900,
        ..control(2, Mode::Export, 3)
    };
    let events = [event(&long), event(&short)];
    let defaults = [(Mode::Export, kw_power(5))];
    let mins = |overlap| {
        let e = csip::envelope(&events, overlap, &defaults, &grid(), &server()).unwrap();
        [1, 2, 3, 4].map(|isp| e.bounds(isp).unwrap().min().unwrap())
    };
    assert_eq!(mins(Overlap::Resume), [kw!(-1), kw!(-3), kw!(-1), kw!(-1)]);
    // Known before it starts, so the displaced control never runs at all.
    assert_eq!(
        mins(Overlap::Displace),
        [kw!(-5), kw!(-3), kw!(-5), kw!(-5)]
    );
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

/// audit-and-harden/SR-005: as many controls as are read cost little time, however they overlap.
#[test]
fn sr_032_005_many_controls_are_read_quickly_or_refused() {
    let day = Grid::new(
        Timestamp::from_second(noon()).unwrap(),
        IspDuration::FIFTEEN_MINUTES,
        96,
        TimeZone::get("Australia/Sydney").unwrap(),
    )
    .unwrap();
    let make =
        |f: &dyn Fn(i64) -> Control| -> Vec<_> { (0..10_000).map(|k| event(&f(k))).collect() };
    let id = |k: i64| u128::try_from(k).unwrap();
    let mut back_to_back = make(&|k| Control {
        start: noon() + 8 * k,
        seconds: 8,
        ..control(id(k), Mode::Import, 1 + i16::try_from(k % 30).unwrap())
    });
    let nested = make(&|k| Control {
        start: noon() - 60 + k,
        seconds: 80_000,
        created: noon() + k,
        ..control(id(k), Mode::Import, 5)
    });
    // Many short ones, one urgent one after them, and long ones that meet it last.
    let blocked = make(&|k| Control {
        primacy: u8::from(k != 5_000),
        created: noon() - 20_000 + k,
        start: if k <= 5_000 { noon() + k } else { noon() },
        seconds: if k <= 5_000 { 1 } else { 6_000 },
        ..control(id(k), Mode::Import, 5)
    });
    for overlap in [Overlap::Displace, Overlap::Resume] {
        for (name, events) in [
            ("back to back", &back_to_back),
            ("nested", &nested),
            ("blocked", &blocked),
        ] {
            let begun = std::time::Instant::now();
            let e = csip::envelope(events, overlap, &[], &day, &server()).unwrap();
            let took = begun.elapsed();
            println!("{overlap:?}, {name}: {took:?}");
            assert!(e.bounds(1).unwrap().max().is_some());
            // Under a second in release; a debug build on a busy machine gets more.
            assert!(took.as_secs() < 10, "{overlap:?}, {name}: {took:?}");
        }
    }
    // The first mRID again, far away in time.
    back_to_back[9_999].id = 0;
    let err = csip::envelope(&back_to_back, Overlap::Resume, &[], &day, &server()).unwrap_err();
    assert!(err.to_string().contains("mRID"), "{err}");
}

proptest! {
    /// Each ISP takes the strictest instant of the timeline; and where controls resume, the
    /// control in force is the first by primacy, creation and mRID of those running.
    #[test]
    fn an_isp_takes_the_strictest_control_in_force(
        controls in proptest::collection::vec(
            (0u8..2, 0i64..3, 0i64..14, 1u32..8, -4i64..12, 0i16..6, proptest::option::of(0i64..14)),
            0..12,
        ),
    ) {
        let step = 300;
        let events: Vec<_> = controls
            .iter()
            .enumerate()
            .map(|(k, &(primacy, created, start, length, received, kw, end))| {
                let mut e = event(&Control {
                    primacy,
                    created: noon() - 10_000 + created,
                    start: noon() + start * step,
                    seconds: length * 300,
                    ..control(u128::try_from(k).unwrap(), Mode::Import, kw)
                });
                e.received = noon() + received * step;
                e.terminated = end.map(|t| noon() + t * step);
                e
            })
            .collect();
        for overlap in [Overlap::Displace, Overlap::Resume] {
            let e = csip::envelope(&events, overlap, &[], &grid(), &server()).unwrap();
            let timeline = Timeline::new(&events, &Mode::Import, overlap).unwrap();
            for isp in 1..=4u32 {
                let instants = (0..3).map(|k| noon() + (i64::from(isp - 1) * 3 + k) * step);
                let mut strictest = None;
                for now in instants {
                    let watts = timeline.at(now).map(|c| c.value.whole_watts().unwrap());
                    if overlap == Overlap::Resume {
                        let first = events
                            .iter()
                            .filter(|e| e.start() <= now && now < e.end())
                            .min_by_key(|e| (e.primacy, -e.created, std::cmp::Reverse(e.id)));
                        prop_assert_eq!(watts, first.map(|e| e.value.whole_watts().unwrap()));
                    }
                    strictest = strictest.into_iter().chain(watts).min();
                }
                prop_assert_eq!(e.bounds(isp).unwrap().max().map(Power::watts), strictest);
            }
        }
    }
}
