//! 006: EEBUS LPC and LPP limits.
#![cfg(feature = "eebus")]

mod common;

use std::time::Duration;

use common::{at, day, dso};
use flexibility::eebus::ScaledNumber;
use flexibility::eebus::{self, Direction, Failsafe, FailsafeValues, LimitWrite};
use flexibility::jiff::Timestamp;
use flexibility::{Envelope, Error, Guarantee, Limit, Power, Rounding, Window, kw, w};
use proptest::prelude::*;

const TWO_HOURS: Duration = Duration::from_secs(7_200);

fn horizon() -> Timestamp {
    day().end()
}

#[test]
fn an_lpc_limit_is_a_consumption_cap_for_its_duration() {
    let write = LimitWrite::active_for(4_200, TWO_HOURS);
    let cap = eebus::limit(
        Direction::Consumption,
        &write,
        at(17, 0),
        horizon(),
        Rounding::Exact,
        dso(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(cap.bounds().max(), Some(kw!(4.2)));
    assert_eq!(cap.bounds().min(), None);
    assert_eq!(cap.window(), Window::new(at(17, 0), at(19, 0)).unwrap());
    assert_eq!(cap.provenance(), &dso());
}

#[test]
fn an_lpp_limit_is_a_feed_in_cap() {
    // The EEBUS sign table: LPP takes a magnitude; the wire limit is ≤ 0 [LPP-001].
    let write = LimitWrite::active(3_000);
    let cap = eebus::limit(
        Direction::Production,
        &write,
        at(12, 0),
        horizon(),
        Rounding::Exact,
        dso(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(cap.bounds().min(), Some(kw!(-3)));
    assert_eq!(cap.bounds().max(), None);
    assert_eq!(
        cap.window().until(),
        horizon(),
        "no duration: the caller's horizon"
    );
}

#[test]
fn a_deactivated_write_sets_no_limit() {
    assert_eq!(
        eebus::limit(
            Direction::Consumption,
            &LimitWrite::deactivated(),
            at(17, 0),
            horizon(),
            Rounding::Exact,
            dso()
        )
        .unwrap(),
        None
    );
}

#[test]
fn fractions_and_negative_values_are_refused() {
    for value in [ScaledNumber::new(42_005, -1), ScaledNumber::whole(-1)] {
        let write = LimitWrite::active(value);
        let err = eebus::limit(
            Direction::Consumption,
            &write,
            at(17, 0),
            horizon(),
            Rounding::Exact,
            dso(),
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                Error::Unrepresentable {
                    protocol: "EEBUS",
                    field: "limit",
                    ..
                }
            ),
            "{err}"
        );
    }
    assert!(err_text(ScaledNumber::new(42_005, -1)).contains("4200.5"));
    // A whole watt written in milliwatts is a whole watt.
    let milli = LimitWrite::active(ScaledNumber::new(4_200_000, -3));
    let cap = eebus::limit(
        Direction::Consumption,
        &milli,
        at(17, 0),
        horizon(),
        Rounding::Exact,
        dso(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(cap.bounds().max(), Some(w!(4200)));
}

fn err_text(value: ScaledNumber) -> String {
    eebus::limit(
        Direction::Consumption,
        &LimitWrite::active(value),
        at(17, 0),
        horizon(),
        Rounding::Exact,
        dso(),
    )
    .unwrap_err()
    .to_string()
}

#[test]
fn a_duration_past_the_time_range_is_refused() {
    let write = LimitWrite::active_for(1, Duration::MAX);
    assert!(matches!(
        eebus::limit(
            Direction::Consumption,
            &write,
            at(17, 0),
            horizon(),
            Rounding::Exact,
            dso()
        ),
        Err(Error::Unrepresentable {
            field: "duration",
            ..
        })
    ));
}

#[test]
fn a_failsafe_below_the_guarantee_is_refused() {
    let g = day();
    let all = Window::new(g.start(), g.end()).unwrap();
    let rule = flexibility::Provenance::new("bnetza.de", "§ 14a minimum", Timestamp::UNIX_EPOCH);
    let site = Envelope::unbounded(g)
        .guarantee(&Guarantee::consumption(all, kw!(4.2), rule).unwrap())
        .unwrap();
    let read = |watts| {
        let f = Failsafe::new(watts, TWO_HOURS);
        eebus::failsafe(
            Direction::Consumption,
            &f,
            at(17, 0),
            Rounding::Exact,
            dso(),
        )
        .unwrap()
    };
    assert!(site.apply(&read(4_200)).is_ok());
    let low = read(3_000);
    assert!(matches!(site.apply(&low), Err(Error::GuaranteeBreached(_))));
}

#[test]
fn a_limit_is_written_with_the_duration_left() {
    let cap = Limit::consumption_cap(Window::new(at(17, 0), at(19, 0)).unwrap(), kw!(4.2), dso());
    let (direction, write) = eebus::write(&cap, at(17, 30)).unwrap();
    assert_eq!(direction, Direction::Consumption);
    assert!(write.is_active);
    assert_eq!(write.value.to_i64(), Some(4_200));
    assert_eq!(write.duration, Some(Duration::from_secs(90 * 60)));

    let feed_in =
        Limit::feed_in_cap(Window::new(at(12, 0), at(13, 0)).unwrap(), kw!(3), dso()).unwrap();
    let (direction, write) = eebus::write(&feed_in, at(12, 0)).unwrap();
    assert_eq!(
        (direction, write.value.to_i64()),
        (Direction::Production, Some(3_000))
    );
}

#[test]
fn what_eebus_cannot_carry_is_refused() {
    let evening = Window::new(at(17, 0), at(19, 0)).unwrap();
    let band = Limit::new(
        evening,
        flexibility::Bounds::new(Some(kw!(-1)), Some(kw!(1))).unwrap(),
        dso(),
    );
    let below_zero = Limit::consumption_cap(evening, kw!(-1), dso());
    let cap = Limit::consumption_cap(evening, kw!(4.2), dso());
    for (limit, when) in [
        (&band, at(17, 0)),
        (&below_zero, at(17, 0)),
        (&cap, at(19, 0)),
        (&cap, at(16, 0)),
    ] {
        assert!(
            matches!(
                eebus::write(limit, when),
                Err(Error::Unrepresentable {
                    protocol: "EEBUS",
                    ..
                })
            ),
            "{:?} at {when}",
            limit.bounds()
        );
    }
}

// --- 019: open-ended writes and rounding -----------------------------------------------------

#[test]
fn a_limit_written_open_ended_has_no_duration_and_reads_back_to_the_horizon() {
    let cap = Limit::consumption_cap(Window::new(at(16, 0), at(19, 0)).unwrap(), kw!(4.2), dso());
    let (direction, write) = eebus::write_open(&cap, at(16, 0)).unwrap();
    assert_eq!(direction, Direction::Consumption);
    assert_eq!(write, LimitWrite::active(4_200));
    assert_eq!(write.duration, None);
    let back = eebus::limit(
        direction,
        &write,
        at(16, 0),
        horizon(),
        Rounding::Exact,
        dso(),
    )
    .unwrap()
    .unwrap();
    assert_eq!(back.bounds(), cap.bounds());
    assert_eq!(back.window(), Window::new(at(16, 0), horizon()).unwrap());

    let feed_in =
        Limit::feed_in_cap(Window::new(at(12, 0), at(13, 0)).unwrap(), kw!(3), dso()).unwrap();
    assert_eq!(
        eebus::write_open(&feed_in, at(12, 30)).unwrap(),
        (Direction::Production, LimitWrite::active(3_000))
    );
}

#[test]
fn an_open_ended_write_refuses_what_a_timed_write_refuses() {
    let evening = Window::new(at(17, 0), at(19, 0)).unwrap();
    let band = Limit::new(
        evening,
        flexibility::Bounds::new(Some(kw!(-1)), Some(kw!(1))).unwrap(),
        dso(),
    );
    let below_zero = Limit::consumption_cap(evening, kw!(-1), dso());
    let cap = Limit::consumption_cap(evening, kw!(4.2), dso());
    for (limit, when) in [
        (&band, at(17, 0)),
        (&below_zero, at(17, 0)),
        (&cap, at(19, 0)),
        (&cap, at(16, 0)),
    ] {
        assert_eq!(
            eebus::write_open(limit, when).unwrap_err(),
            eebus::write(limit, when).unwrap_err()
        );
    }
}

fn read(direction: Direction, value: ScaledNumber, rounding: Rounding) -> Result<Limit, Error> {
    eebus::limit(
        direction,
        &LimitWrite::active(value),
        at(17, 0),
        horizon(),
        rounding,
        dso(),
    )
    .map(Option::unwrap)
}

#[test]
fn an_acknowledged_fraction_reads_as_the_rounding_names() {
    let ack = ScaledNumber::new(42_005, -1);
    let lpc = |r| read(Direction::Consumption, ack, r).map(|l| l.bounds().max());
    assert_eq!(lpc(Rounding::TowardZero).unwrap(), Some(w!(4200)));
    assert_eq!(lpc(Rounding::HalfAwayFromZero).unwrap(), Some(w!(4201)));
    assert!(
        lpc(Rounding::Exact)
            .unwrap_err()
            .to_string()
            .contains("4200.5")
    );
    // LPP: toward zero is the shallower feed-in, the stricter cap.
    let lpp = read(Direction::Production, ack, Rounding::TowardZero).unwrap();
    assert_eq!(lpp.bounds().min(), Some(w!(-4200)));
    // A failsafe follows the same rules.
    let fallback = Failsafe::new(ack, TWO_HOURS);
    let failsafe = |r| eebus::failsafe(Direction::Consumption, &fallback, at(17, 0), r, dso());
    assert_eq!(
        failsafe(Rounding::TowardZero).unwrap().bounds().max(),
        Some(w!(4200))
    );
    assert!(failsafe(Rounding::Exact).is_err());
}

#[test]
fn a_whole_value_reads_the_same_under_every_rounding() {
    for rounding in [
        Rounding::Exact,
        Rounding::TowardZero,
        Rounding::HalfAwayFromZero,
    ] {
        let cap = read(Direction::Consumption, ScaledNumber::new(42, 2), rounding).unwrap();
        assert_eq!(cap.bounds().max(), Some(w!(4200)));
    }
}

#[test]
fn extreme_scales_round_to_zero_or_are_refused() {
    let tiny = ScaledNumber::new(5, i16::MIN);
    assert_eq!(
        read(Direction::Consumption, tiny, Rounding::TowardZero)
            .unwrap()
            .bounds()
            .max(),
        Some(Power::ZERO)
    );
    assert!(read(Direction::Consumption, tiny, Rounding::Exact).is_err());
    for huge in [
        ScaledNumber::new(1, 19),
        ScaledNumber::new(i64::MAX, i16::MAX),
    ] {
        for rounding in [
            Rounding::Exact,
            Rounding::TowardZero,
            Rounding::HalfAwayFromZero,
        ] {
            let err = read(Direction::Consumption, huge, rounding).unwrap_err();
            assert!(err.to_string().contains("range"), "{err}");
        }
    }
    for rounding in [Rounding::TowardZero, Rounding::HalfAwayFromZero] {
        assert!(read(Direction::Consumption, ScaledNumber::new(-1, -1), rounding).is_err());
        assert_eq!(
            eebus::limit(
                Direction::Consumption,
                &LimitWrite::deactivated(),
                at(17, 0),
                horizon(),
                rounding,
                dso()
            )
            .unwrap(),
            None
        );
    }
}

proptest! {
    // SC-002: a limit EEBUS can carry, written at its start and read back, is the same limit.
    #[test]
    fn every_representable_limit_round_trips(watts in 0i64..=10_000_000, minutes in 1i64..=1_440, lpp: bool) {
        let from = at(0, 0);
        let window = Window::new(from, from + flexibility::jiff::SignedDuration::from_mins(minutes)).unwrap();
        let p = Power::from_watts(watts);
        let limit = if lpp {
            Limit::feed_in_cap(window, p, dso()).unwrap()
        } else {
            Limit::consumption_cap(window, p, dso())
        };
        let (direction, write) = eebus::write(&limit, from).unwrap();
        let back = eebus::limit(direction, &write, from, horizon(), Rounding::Exact, dso()).unwrap().unwrap();
        prop_assert_eq!(back, limit);
    }

    // SC-002: toward zero never loosens an acknowledged value and is less than a watt stricter;
    // exact reads it iff it is whole.
    #[test]
    fn toward_zero_never_loosens(number in 0i64..=i64::MAX / 1_000, scale in -6i16..=2, lpp: bool) {
        let direction = if lpp { Direction::Production } else { Direction::Consumption };
        let value = ScaledNumber::new(number, scale);
        let cap = read(direction, value, Rounding::TowardZero).unwrap();
        let bound = if lpp { cap.bounds().min() } else { cap.bounds().max() };
        let magnitude = i128::from(bound.unwrap().watts().abs());
        // In microwatts: magnitude ≤ value < magnitude + 1 W.
        let value_uw = i128::from(number) * 10_i128.pow(u32::try_from(6 + scale).unwrap());
        prop_assert!(magnitude * 1_000_000 <= value_uw && value_uw < (magnitude + 1) * 1_000_000);
        prop_assert_eq!(
            read(direction, value, Rounding::Exact).is_ok(),
            magnitude * 1_000_000 == value_uw
        );
    }
}

// 022: the failsafe as one value.

fn cap_over(direction: Direction, magnitude: i64, from: Timestamp, until: Timestamp) -> Limit {
    let window = Window::new(from, until).unwrap();
    match direction {
        Direction::Consumption => {
            Limit::consumption_cap(window, Power::from_watts(magnitude), dso())
        }
        Direction::Production => {
            Limit::feed_in_cap(window, Power::from_watts(magnitude), dso()).unwrap()
        }
    }
}

#[test]
fn a_failsafe_is_the_cap_for_its_least_duration() {
    let f = Failsafe::new(4_200, TWO_HOURS);
    let lpc = eebus::failsafe(
        Direction::Consumption,
        &f,
        at(16, 0),
        Rounding::Exact,
        dso(),
    )
    .unwrap();
    assert_eq!(lpc.bounds().max(), Some(kw!(4.2)));
    assert_eq!(lpc.window(), Window::new(at(16, 0), at(18, 0)).unwrap());
    let lpp =
        eebus::failsafe(Direction::Production, &f, at(16, 0), Rounding::Exact, dso()).unwrap();
    assert_eq!(lpp.bounds().min(), Some(kw!(-4.2)));
    assert_eq!(lpp.bounds().max(), None);
}

#[test]
fn a_planned_cap_states_its_failsafe() {
    let lpc = cap_over(Direction::Consumption, 4_200, at(16, 0), at(18, 0));
    let v = eebus::write_failsafe([&lpc]).unwrap();
    assert_eq!(
        v.get(Direction::Consumption),
        Some(Failsafe::new(4_200, TWO_HOURS))
    );
    assert_eq!(v.get(Direction::Production), None);
    assert_eq!(v.to_string(), "consumption 4200 W, for at least 7200 s");

    let lpp = cap_over(Direction::Production, 3_000, at(8, 0), at(12, 0));
    let v = eebus::write_failsafe([&lpp]).unwrap();
    assert_eq!(
        v.get(Direction::Production),
        Some(Failsafe::new(3_000, 2 * TWO_HOURS))
    );
}

#[test]
fn a_control_box_states_both_failsafes_at_once() {
    let draw = cap_over(Direction::Consumption, 4_200, at(16, 0), at(18, 0));
    let feed = cap_over(Direction::Production, 0, at(16, 0), at(18, 0));
    let v = eebus::write_failsafe([&draw, &feed]).unwrap();
    assert_eq!(
        v,
        FailsafeValues::new(TWO_HOURS)
            .consumption(4_200)
            .production(0)
    );
    // Order does not matter; a Vec of limits works as well as an array of references.
    assert_eq!(eebus::write_failsafe(&vec![feed, draw]).unwrap(), v);
}

#[test]
fn a_statement_that_would_merge_is_refused() {
    let draw = cap_over(Direction::Consumption, 4_200, at(16, 0), at(18, 0));
    let field = |caps: &[&Limit]| match eebus::write_failsafe(caps.iter().copied()) {
        Err(Error::Unrepresentable { field, .. }) => field,
        other => panic!("{other:?}"),
    };
    // Two lengths cannot share LPC and LPP's one duration: refused, not trimmed.
    let longer = cap_over(Direction::Production, 0, at(16, 0), at(19, 0));
    assert_eq!(field(&[&draw, &longer]), "failsafe duration minimum");
    // A direction stated twice, or none.
    let again = cap_over(Direction::Consumption, 3_000, at(16, 0), at(18, 0));
    assert_eq!(field(&[&draw, &again]), "failsafe");
    assert_eq!(field(&[]), "failsafe");
}

#[test]
fn a_failsafe_outside_two_to_24_hours_is_refused() {
    let second = Duration::from_secs(1);
    let day_long = Duration::from_secs(86_400);
    for ok in [TWO_HOURS, day_long] {
        let f = Failsafe::new(4_200, ok);
        assert!(
            eebus::failsafe(Direction::Consumption, &f, at(0, 0), Rounding::Exact, dso()).is_ok()
        );
    }
    for bad in [Duration::from_secs(7_199), day_long + second] {
        let f = Failsafe::new(4_200, bad);
        let err = eebus::failsafe(Direction::Consumption, &f, at(0, 0), Rounding::Exact, dso())
            .unwrap_err();
        assert!(
            err.to_string().contains("failsafe duration minimum"),
            "{err}"
        );
    }
    // Stating one: never clamped.
    let short = cap_over(Direction::Consumption, 4_200, at(16, 0), at(17, 0));
    let err = eebus::write_failsafe([&short]).unwrap_err();
    assert!(err.to_string().contains("2 to 24 hours"), "{err}");
    let long = cap_over(
        Direction::Consumption,
        4_200,
        at(0, 0),
        at(0, 0) + flexibility::jiff::SignedDuration::from_hours(25),
    );
    assert!(eebus::write_failsafe([&long]).is_err());
}

#[test]
fn a_failsafe_refuses_what_a_limit_write_refuses() {
    let w = Window::new(at(16, 0), at(18, 0)).unwrap();
    let two_sided = Limit::new(
        w,
        flexibility::Bounds::new(Some(kw!(-1)), Some(kw!(4))).unwrap(),
        dso(),
    );
    let below_zero = Limit::consumption_cap(w, kw!(-1), dso());
    for limit in [two_sided, below_zero] {
        assert_eq!(
            eebus::write_failsafe([&limit]).unwrap_err().to_string(),
            eebus::write(&limit, at(16, 0)).unwrap_err().to_string()
        );
    }
    // A full stop is a failsafe, in both directions.
    for direction in [Direction::Consumption, Direction::Production] {
        let stop = cap_over(direction, 0, at(16, 0), at(18, 0));
        assert_eq!(
            eebus::write_failsafe([&stop]).unwrap().get(direction),
            Some(Failsafe::new(0, TWO_HOURS))
        );
    }
    // A negative or absent limit read from a device is refused.
    let negative = Failsafe::new(-1, TWO_HOURS);
    assert!(
        eebus::failsafe(
            Direction::Consumption,
            &negative,
            at(0, 0),
            Rounding::Exact,
            dso()
        )
        .is_err()
    );
    let absent = Failsafe {
        limit: ScaledNumber::default(),
        duration_minimum: TWO_HOURS,
    };
    assert!(
        eebus::failsafe(
            Direction::Consumption,
            &absent,
            at(0, 0),
            Rounding::Exact,
            dso()
        )
        .is_err()
    );
}

proptest! {
    #[test]
    fn a_stated_failsafe_reads_back_as_its_caps(
        draw in proptest::option::of(0_i64..10_000_000),
        feed in proptest::option::of(0_i64..10_000_000),
        start in 0_i64..86_400,
        seconds in 7_200_i64..=86_400,
    ) {
        let from = at(0, 0) + flexibility::jiff::SignedDuration::from_secs(start);
        let until = from + flexibility::jiff::SignedDuration::from_secs(seconds);
        let caps: Vec<Limit> = [(Direction::Consumption, draw), (Direction::Production, feed)]
            .into_iter()
            .filter_map(|(d, w)| w.map(|w| cap_over(d, w, from, until)))
            .collect();
        prop_assume!(!caps.is_empty());
        let values = eebus::write_failsafe(&caps).unwrap();
        for cap in &caps {
            let d = if cap.bounds().max().is_some() { Direction::Consumption } else { Direction::Production };
            let applied = values.get(d).unwrap();
            let back = eebus::failsafe(d, &applied, from, Rounding::Exact, dso()).unwrap();
            prop_assert_eq!(&back, cap);
        }
    }
}

// 023: the connection's nominal maximum.

use flexibility::Bounds;
use flexibility::eebus::NominalMax;

fn nominal(direction: Direction, max: NominalMax, rounding: Rounding) -> Result<Bounds, Error> {
    eebus::nominal_max(direction, max, rounding)
}

#[test]
fn a_contractual_maximum_bounds_the_connection_in_one_sign() {
    let lpc = nominal(
        Direction::Consumption,
        NominalMax::contractual(30_000),
        Rounding::Exact,
    )
    .unwrap();
    assert_eq!(lpc, Bounds::at_most(kw!(30)));
    let lpp = nominal(
        Direction::Production,
        NominalMax::contractual(10_000),
        Rounding::Exact,
    )
    .unwrap();
    assert_eq!(lpp, Bounds::at_least(kw!(-10)));
    // Both directions of one site make its two-sided bounds.
    let site = Bounds::new(lpp.min(), lpc.max()).unwrap();
    assert!(site.contains(kw!(-10)) && site.contains(kw!(30)));
    assert!(!site.contains(w!(-10_001)) && !site.contains(w!(30_001)));
}

#[test]
fn a_device_maximum_reads_as_a_contractual_one() {
    for direction in [Direction::Consumption, Direction::Production] {
        assert_eq!(
            nominal(direction, NominalMax::device(11_000), Rounding::Exact).unwrap(),
            nominal(direction, NominalMax::contractual(11_000), Rounding::Exact).unwrap(),
        );
    }
}

#[test]
fn a_zero_maximum_closes_its_side() {
    let none_drawn = nominal(
        Direction::Consumption,
        NominalMax::device(0),
        Rounding::Exact,
    );
    assert_eq!(none_drawn.unwrap(), Bounds::at_most(Power::ZERO));
    let none_fed = nominal(
        Direction::Production,
        NominalMax::device(0),
        Rounding::Exact,
    );
    assert_eq!(none_fed.unwrap(), Bounds::at_least(Power::ZERO));
}

#[test]
fn a_fractional_maximum_reads_as_the_rounding_names() {
    let half = NominalMax::Contractual(ScaledNumber::new(42_005, -1));
    for direction in [Direction::Consumption, Direction::Production] {
        let err = nominal(direction, half, Rounding::Exact).unwrap_err();
        assert!(err.to_string().contains("4200.5"), "{err}");
    }
    let lpc = nominal(Direction::Consumption, half, Rounding::TowardZero).unwrap();
    assert_eq!(lpc, Bounds::at_most(w!(4200)));
    let lpp = nominal(Direction::Production, half, Rounding::TowardZero).unwrap();
    assert_eq!(lpp, Bounds::at_least(w!(-4200)));
}

#[test]
fn a_negative_or_absent_maximum_is_refused() {
    let absent = ScaledNumber {
        number: None,
        ..ScaledNumber::whole(0)
    };
    for value in [ScaledNumber::whole(-1), absent] {
        let err = nominal(
            Direction::Consumption,
            NominalMax::Contractual(value),
            Rounding::TowardZero,
        )
        .unwrap_err();
        assert!(
            matches!(
                err,
                Error::Unrepresentable {
                    protocol: "EEBUS",
                    field: "nominal max",
                    ..
                }
            ),
            "{err}"
        );
    }
}

#[test]
fn a_maximum_beyond_the_range_of_watts_is_refused() {
    let huge = NominalMax::Contractual(ScaledNumber::new(i64::MAX, 10));
    for direction in [Direction::Consumption, Direction::Production] {
        let err = nominal(direction, huge, Rounding::TowardZero).unwrap_err();
        assert!(
            matches!(
                err,
                Error::Unrepresentable {
                    field: "nominal max",
                    ..
                }
            ),
            "{err}"
        );
    }
}

proptest! {
    // SC-002: the bounds hold the signed magnitude, nothing beyond it, and leave the other side open.
    #[test]
    fn a_nominal_maximum_bounds_one_side(watts in 0i64..=10_000_000_000, lpp: bool) {
        let direction = if lpp { Direction::Production } else { Direction::Consumption };
        let bounds = nominal(direction, NominalMax::contractual(watts), Rounding::Exact).unwrap();
        let edge = Power::from_watts(if lpp { -watts } else { watts });
        let beyond = Power::from_watts(if lpp { -watts - 1 } else { watts + 1 });
        prop_assert!(bounds.contains(edge));
        prop_assert!(!bounds.contains(beyond));
        prop_assert_eq!(if lpp { bounds.max() } else { bounds.min() }, None);
    }
}
