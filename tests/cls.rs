//! The `cls` converter: CLS.EEDI control-box limits and failsafes to and from limits.
#![cfg(feature = "cls")]

mod common;

use common::{at, day, dso};
use flexibility::cls::{self, wire};
use flexibility::jiff::Timestamp;
use flexibility::{Envelope, Error, Guarantee, Limit, Provenance, Window, kw, w};
use proptest::prelude::*;
use wire::engine::{Clock, ControlPath, DeviceEvent, Evidence, LocalDevice, Outcome};
use wire::wire::{Control, Limit as WireLimit, Message, Power as Directions};

fn control(json: &str) -> Control {
    serde_json::from_str(json).unwrap()
}

fn horizon() -> Timestamp {
    at(23, 0)
}

fn limits(c: &Control) -> Result<Vec<Limit>, Error> {
    cls::limits(c, at(17, 0), horizon(), &dso())
}

#[test]
fn consumption_and_production_limits_keep_their_sign() {
    let c = control(
        r#"{"limits": {"power": {"active": {"consumption": {"value": 4200, "active": true, "duration": 3600}}}}}"#,
    );
    let caps = limits(&c).unwrap();
    assert_eq!(caps[0].bounds().max(), Some(kw!(4.2)));
    assert_eq!(caps[0].window(), Window::new(at(17, 0), at(18, 0)).unwrap());
    let p = control(
        r#"{"limits": {"power": {"active": {"production": {"value": 3000, "active": true}}}}}"#,
    );
    let caps = limits(&p).unwrap();
    assert_eq!(caps[0].bounds().min(), Some(kw!(-3)));
    assert_eq!(caps[0].window().until(), horizon());
}

#[test]
fn inactive_limits_set_nothing_and_invalid_ones_are_refused() {
    let off = control(
        r#"{"limits": {"power": {"active": {"consumption": {"value": 0, "active": false}}}}}"#,
    );
    assert_eq!(limits(&off).unwrap(), []);
    for bad in [
        r#"{"limits": {"power": {"active": {"consumption": {"value": 0, "active": true}}}}}"#,
        r#"{"limits": {"power": {"active": {"consumption": {"value": -1, "active": true}}}}}"#,
        r#"{"limits": {"power": {"active": {"consumption": {"value": 4200, "active": true, "duration": 0}}}}}"#,
    ] {
        assert!(
            matches!(
                limits(&control(bad)),
                Err(Error::Unrepresentable {
                    protocol: "CLS.EEDI",
                    ..
                })
            ),
            "{bad}"
        );
    }
    assert_eq!(limits(&control("{}")).unwrap(), []);
}

#[test]
fn failsafes_hold_over_the_callers_window() {
    let c = control(r#"{"failsafes": {"power": {"active": {"consumption": 4200}}}}"#);
    let window = Window::new(at(17, 0), at(19, 0)).unwrap();
    let caps = cls::failsafe(&c, window, &dso()).unwrap();
    assert_eq!(caps[0].bounds().max(), Some(kw!(4.2)));
    assert_eq!(caps[0].window(), window);
}

#[test]
fn a_cap_below_the_14a_minimum_is_refused_by_the_envelope() {
    let c = control(
        r#"{"limits": {"power": {"active": {"consumption": {"value": 3000, "active": true, "duration": 3600}}}}}"#,
    );
    let all = Window::new(day().start(), day().end()).unwrap();
    let bnetza = Provenance::new("bnetza.de", "BK6-22-300 Anlage 1 Ziff. 4.5", at(0, 0));
    let guarded = Envelope::unbounded(day())
        .guarantee(&Guarantee::consumption(all, w!(4200), bnetza).unwrap())
        .unwrap();
    let err = guarded.apply(&limits(&c).unwrap()[0]).unwrap_err();
    assert!(matches!(err, Error::GuaranteeBreached(_)), "{err}");
}

#[test]
fn what_cls_cannot_carry_is_refused() {
    let both = flexibility::Limit::band(
        Window::new(at(17, 0), at(18, 0)).unwrap(),
        kw!(-1),
        kw!(5),
        dso(),
    )
    .unwrap();
    assert!(cls::control(&both, at(17, 0)).is_err());
    let later = Limit::consumption_cap(Window::new(at(18, 0), at(19, 0)).unwrap(), kw!(5), dso());
    assert!(cls::control(&later, at(17, 0)).is_err());
    let zero = Limit::consumption_cap(Window::new(at(17, 0), at(18, 0)).unwrap(), w!(0), dso());
    assert!(cls::control(&zero, at(17, 0)).is_err());
}

/// One control of a random sequence: seconds since the last answer (none: the same second), seconds to its own answer,
/// direction, watts, active, duration, accepted.
type Step = (u8, u8, bool, u16, bool, Option<u16>, bool);

/// Drives the controls through cls-eedi's own device; returns its evidence and, for every
/// second, the active limits it reports.
fn drive(steps: &[Step]) -> (Vec<Evidence>, Vec<[Option<i64>; 2]>) {
    let mut now = 0;
    let clock = |s: u64| Clock::new(1_796_140_800 + i64::try_from(s).unwrap(), s);
    let mut device = LocalDevice::new(ControlPath::Gateway, "pump", "edge", false, 64);
    device
        .capabilities("caps", vec!["lpc".into(), "lpp".into()], clock(0))
        .unwrap();
    let mut held = Vec::new();
    let mut advance = |device: &mut LocalDevice, now: &mut u64, by: u8| {
        for _ in 0..by {
            let limits = device.snapshot(clock(*now)).unwrap().limits;
            let watts = |l: Option<WireLimit>| l.filter(|l| l.active).map(|l| l.value);
            held.push(limits.map_or([None, None], |l| {
                [watts(l.consumption), watts(l.production)]
            }));
            *now += 1;
        }
    };
    for (i, &(gap, answer, consumption, watts, active, duration, accepted)) in
        steps.iter().enumerate()
    {
        advance(&mut device, &mut now, gap);
        let mut limit = if active {
            WireLimit::active(i64::from(watts))
        } else {
            WireLimit::inactive(0)
        };
        limit.duration = duration.map(u32::from);
        let limits = if consumption {
            Directions::consumption(limit)
        } else {
            Directions::production(limit)
        };
        // Ids that sort against time.
        let id = format!("r{:02}", 99 - i);
        let message = Message::new(&id, "operator", Control::limits(limits));
        let event = device
            .receive("pump", &message, "reply", clock(now))
            .unwrap();
        assert!(matches!(event, DeviceEvent::Apply { .. }));
        advance(&mut device, &mut now, answer);
        let outcome = if accepted {
            Outcome::Accepted
        } else {
            Outcome::Rejected
        };
        device.complete(&id, outcome, clock(now)).unwrap();
    }
    advance(&mut device, &mut now, 60);
    (device.evidence().collect(), held)
}

proptest! {
    /// The caps read from evidence are, at every second, the limits the device itself holds.
    #[test]
    fn caps_in_force_are_what_the_device_held(
        steps in prop::collection::vec(
            (0u8..40, 0u8..5, any::<bool>(), 1u16.., any::<bool>(),
             prop::option::of(1u16..60), prop::bool::weighted(0.8)),
            0..20,
        )
    ) {
        let (evidence, held) = drive(&steps);
        let second = |s: usize| {
            Timestamp::from_second(1_796_140_800 + i64::try_from(s).unwrap()).unwrap()
        };
        let caps = cls::in_force(&evidence, second(held.len()), "dso.example").unwrap();
        for (s, expected) in held.iter().enumerate() {
            let t = second(s);
            let now: Vec<_> = caps
                .iter()
                .filter(|c| c.window().from() <= t && t < c.window().until())
                .collect();
            let max: Vec<_> = now.iter().filter_map(|c| c.bounds().max()).collect();
            let min: Vec<_> = now.iter().filter_map(|c| c.bounds().min()).collect();
            let watts = |w: Option<i64>, sign: i64| {
                w.map(|w| flexibility::Power::from_watts(sign * w)).into_iter().collect::<Vec<_>>()
            };
            prop_assert_eq!(max, watts(expected[0], 1), "consumption at {}", s);
            prop_assert_eq!(min, watts(expected[1], -1), "production at {}", s);
        }
    }

    /// A cap written at `at` and read back at `at` is the same cap from `at` on.
    #[test]
    fn a_cap_round_trips(watts in 1i64..=1_000_000, feed_in in any::<bool>(), minutes in 1i64..=600) {
        let from = at(17, 0);
        let until = from.checked_add(flexibility::jiff::SignedDuration::from_mins(minutes)).unwrap();
        let window = Window::new(from, until).unwrap();
        let p = flexibility::Power::from_watts(watts);
        let ours = if feed_in {
            Limit::feed_in_cap(window, p, dso()).unwrap()
        } else {
            Limit::consumption_cap(window, p, dso())
        };
        let c = cls::control(&ours, from).unwrap();
        let back = cls::limits(&c, from, horizon(), &dso()).unwrap();
        prop_assert_eq!(back, vec![ours]);
    }
}
