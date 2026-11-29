//! The `iec104` converter: active-power set points (types 48–50) to and from limits.
#![cfg(feature = "iec104")]

use flexibility::iec104::{self, Direction, Point, Scale, Setpoint, wire};
use flexibility::jiff::Timestamp;
use flexibility::{Error, Limit, Power, Provenance, Rounding, Window, kw, mw, w};
use proptest::prelude::*;
use wire::types::{Normalized, SetpointFloat, SetpointNormalized, SetpointScaled};

fn window() -> Window {
    Window::new(
        "2026-12-01T16:00:00Z".parse().unwrap(),
        "2026-12-01T18:00:00Z".parse().unwrap(),
    )
    .unwrap()
}

fn scc() -> Provenance {
    Provenance::new(
        "tso.example",
        "IOA 4711",
        "2026-12-01T16:00:00Z".parse::<Timestamp>().unwrap(),
    )
}

fn read(s: impl Into<Setpoint>, point: Point, rounding: Rounding) -> Result<Limit, Error> {
    iec104::limit(s, point, window(), rounding, scc())
}

const PARK: Point = Point {
    direction: Direction::FeedIn,
    scale: Scale::Normalized {
        full_scale: mw!(10),
    },
};
const SITE_KW: Point = Point {
    direction: Direction::Consumption,
    scale: Scale::Scaled { step: kw!(1) },
};
const SITE_FLOAT_KW: Point = Point {
    direction: Direction::Consumption,
    scale: Scale::Float { unit: kw!(1) },
};

#[test]
fn a_feed_in_cap_and_a_consumption_cap_keep_their_sign() {
    let park = read(
        SetpointNormalized::new(Normalized(16_384)),
        PARK,
        Rounding::Exact,
    )
    .unwrap();
    assert_eq!(park.bounds().min(), Some(mw!(-5)));
    assert_eq!(park.bounds().max(), None);
    let site = read(SetpointScaled::new(250), SITE_KW, Rounding::Exact).unwrap();
    assert_eq!(site.bounds().max(), Some(kw!(250)));
}

#[test]
fn a_normalized_fraction_names_its_rounding() {
    // 30 % (9830 / 32768) of 10 MW is 2 999 877.9… W.
    let thirty = SetpointNormalized::new(Normalized(9_830));
    assert!(read(thirty, PARK, Rounding::Exact).is_err());
    let strict = read(thirty, PARK, Rounding::TowardZero).unwrap();
    assert_eq!(strict.bounds().min(), Some(w!(-2_999_877)));
    let nearest = read(thirty, PARK, Rounding::HalfAwayFromZero).unwrap();
    assert_eq!(nearest.bounds().min(), Some(w!(-2_999_878)));
}

#[test]
fn a_short_float_is_read_as_the_operator_typed_it() {
    let cap = read(SetpointFloat::new(4.2), SITE_FLOAT_KW, Rounding::Exact).unwrap();
    assert_eq!(cap.bounds().max(), Some(kw!(4.2)));
    // 4.2005 kW is 4 200.5 W.
    assert!(read(SetpointFloat::new(4.200_5), SITE_FLOAT_KW, Rounding::Exact).is_err());
    assert!(read(SetpointFloat::new(f32::NAN), SITE_FLOAT_KW, Rounding::Exact).is_err());
    let mw_point = Point {
        scale: Scale::Float { unit: mw!(1) },
        ..SITE_FLOAT_KW
    };
    assert_eq!(
        read(SetpointFloat::new(2.5), mw_point, Rounding::Exact)
            .unwrap()
            .bounds()
            .max(),
        Some(mw!(2.5))
    );
}

#[test]
fn a_select_another_type_or_a_negative_value_is_refused() {
    let select = SetpointScaled::new(250).select();
    let err = read(select, SITE_KW, Rounding::Exact).unwrap_err();
    assert!(err.to_string().contains("select-before-operate"), "{err}");
    let err = read(SetpointFloat::new(250.0), SITE_KW, Rounding::Exact).unwrap_err();
    assert!(err.to_string().contains("type 49"), "{err}");
    assert!(read(SetpointScaled::new(-1), SITE_KW, Rounding::Exact).is_err());
    let zero = Point {
        scale: Scale::Scaled { step: w!(0) },
        ..SITE_KW
    };
    assert!(read(SetpointScaled::new(1), zero, Rounding::Exact).is_err());
    let odd_unit = Point {
        scale: Scale::Float { unit: w!(3) },
        ..SITE_FLOAT_KW
    };
    assert!(read(SetpointFloat::new(1.0), odd_unit, Rounding::Exact).is_err());
}

#[test]
fn a_cap_becomes_the_set_point_that_carries_it() {
    let Setpoint::Scaled(s) = iec104::setpoint(kw!(250), SITE_KW, Rounding::Exact).unwrap() else {
        panic!("scaled");
    };
    assert_eq!(s.value, 250);
    assert!(!s.qualifier.is_select());
    let Setpoint::Float(f) = iec104::setpoint(kw!(4.2), SITE_FLOAT_KW, Rounding::Exact).unwrap()
    else {
        panic!("float");
    };
    assert_eq!(f.value.to_string(), "4.2");
    // 100 % is not a normalized value; toward zero gives the largest one under it.
    let Setpoint::Normalized(n) = iec104::setpoint(mw!(10), PARK, Rounding::TowardZero).unwrap()
    else {
        panic!("normalized");
    };
    assert_eq!(n.value, Normalized::MAX);
    assert!(iec104::setpoint(mw!(10), PARK, Rounding::Exact).is_err());
    assert!(iec104::setpoint(kw!(40_000), SITE_KW, Rounding::Exact).is_err());
    assert!(iec104::setpoint(w!(-1), SITE_KW, Rounding::Exact).is_err());
    // 16 777 217 kW needs more digits than an f32 holds.
    assert!(
        iec104::setpoint(
            Power::from_watts(16_777_217_000),
            SITE_FLOAT_KW,
            Rounding::Exact
        )
        .is_err()
    );
}

proptest! {
    /// Sent toward zero and read back toward zero, a normalized cap never loosens.
    #[test]
    fn a_normalized_round_trip_never_loosens_the_cap(watts in 0i64..=10_000_000) {
        let cap = Power::from_watts(watts);
        let s = iec104::setpoint(cap, PARK, Rounding::TowardZero).unwrap();
        let back = read(s, PARK, Rounding::TowardZero).unwrap();
        let min = back.bounds().min().unwrap();
        prop_assert!(min >= cap.checked_neg().unwrap(), "{min} looser than {cap}");
        // and loses less than one step: 10 MW / 32768 ≈ 305 W
        prop_assert!(min.watts() - (-watts) <= 306);
    }

    /// Scaled and float caps round-trip exactly where they are representable.
    #[test]
    fn scaled_and_float_caps_round_trip(kw_count in 0i16..=i16::MAX, tenths in 0i64..=999_999) {
        let cap = Power::from_watts(i64::from(kw_count) * 1_000);
        let s = iec104::setpoint(cap, SITE_KW, Rounding::Exact).unwrap();
        prop_assert_eq!(read(s, SITE_KW, Rounding::Exact).unwrap().bounds().max(), Some(cap));
        let cap = Power::from_watts(tenths * 100); // 0.1 kW steps, up to 6 digits
        let s = iec104::setpoint(cap, SITE_FLOAT_KW, Rounding::Exact).unwrap();
        prop_assert_eq!(read(s, SITE_FLOAT_KW, Rounding::Exact).unwrap().bounds().max(), Some(cap));
    }
}
