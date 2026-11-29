//! 002 user story 2: exact, readable units.

use flexibility::{Deviation, Direction, Energy, Error, IspDuration, Power, Rounding, kw, mw, w};

const QH: IspDuration = IspDuration::FIFTEEN_MINUTES;

#[test]
fn literals_are_exact() {
    assert_eq!(kw!(4.2), Power::from_watts(4_200));
    assert_eq!(kw!(0.001), Power::from_watts(1));
    assert_eq!(kw!(-3), Power::from_watts(-3_000));
    assert_eq!(kw!(1_000), Power::from_watts(1_000_000));
    assert_eq!(mw!(1.5), Power::from_watts(1_500_000));
    assert_eq!(w!(7), Power::from_watts(7));
}

#[test]
fn text_parses_exactly() {
    for (text, watts) in [
        ("4.2 kW", 4_200),
        ("4.2kW", 4_200),
        ("-3 kW", -3_000),
        ("500 W", 500),
        ("1.5 MW", 1_500_000),
        ("0 W", 0),
    ] {
        assert_eq!(
            text.parse::<Power>().unwrap(),
            Power::from_watts(watts),
            "{text}"
        );
    }
}

#[test]
fn text_that_is_not_an_exact_power_is_refused() {
    for (text, reason) in [
        ("4.0001 kW", "not a whole number of watts"),
        ("0.5 W", "not a whole number of watts"),
        ("4 kWh", "the unit is not W, kW or MW"),
        ("4,2 kW", "not a number with a unit, such as 4.2 kW"),
        ("abc", "the unit is not W, kW or MW"),
        ("kW", "not a number with a unit, such as 4.2 kW"),
        ("4. kW", "not a number with a unit, such as 4.2 kW"),
        ("+4 kW", "not a number with a unit, such as 4.2 kW"),
        ("99999999999999999999 W", "outside the representable range"),
    ] {
        let err = text.parse::<Power>().unwrap_err();
        assert_eq!(
            err,
            Error::ParsePower {
                text: text.into(),
                reason
            },
            "{text}"
        );
        assert!(err.hint().is_some(), "{text}");
    }
}

#[test]
fn display_reads_like_a_person_writes() {
    assert_eq!(kw!(4.2).to_string(), "4.2 kW");
    assert_eq!(w!(500).to_string(), "500 W");
    assert_eq!(kw!(-3).to_string(), "-3 kW");
    assert_eq!(mw!(1.5).to_string(), "1.5 MW");
    assert_eq!(Power::from_watts(1_001).to_string(), "1.001 kW");
    assert_eq!(format!("{:#}", kw!(4.2)), "4200 W");
    let min = Power::from_watts(i64::MIN);
    assert_eq!(min.to_string().parse::<Power>().unwrap(), min);
}

#[test]
fn energy_over_an_isp_is_exact() {
    let e = w!(1).energy(QH).unwrap();
    assert_eq!(e, Energy::from_watt_seconds(900));
    assert_eq!(e.to_string(), "0.25 Wh");
    assert_eq!(kw!(4).energy(QH).unwrap().to_string(), "1 kWh");
    assert_eq!(Energy::from_watt_seconds(7).to_string(), "7 Ws");
    assert_eq!(Energy::from_wh(-1_500).unwrap().to_string(), "-1.5 kWh");
    assert!(Power::from_watts(i64::MAX).energy(QH).is_err());
}

#[test]
fn average_power_names_its_rounding() {
    let watt_hour = Energy::from_wh(1).unwrap();
    assert_eq!(
        Power::average(watt_hour, QH, Rounding::Exact).unwrap(),
        w!(4)
    );
    let watt_second = Energy::from_watt_seconds(1);
    assert!(matches!(
        Power::average(watt_second, QH, Rounding::Exact),
        Err(Error::Inexact { .. })
    ));
    assert_eq!(
        Power::average(watt_second, QH, Rounding::HalfAwayFromZero).unwrap(),
        w!(0)
    );
    let half = Energy::from_watt_seconds(450);
    assert_eq!(
        Power::average(half, QH, Rounding::HalfAwayFromZero).unwrap(),
        w!(1)
    );
    let minus_half = Energy::from_watt_seconds(-450);
    assert_eq!(
        Power::average(minus_half, QH, Rounding::HalfAwayFromZero).unwrap(),
        w!(-1)
    );
}

#[test]
fn deviation_is_relative_to_a_baseline() {
    let measured = kw!(4.1);
    let baseline = kw!(7.4);
    let d = measured.deviation_from(baseline).unwrap();
    assert_eq!(d, Deviation::from_watts(-3_300));
    assert_eq!(d.to_string(), "-3.3 kW");
    assert_eq!(d.direction(), Direction::FeedIn);
    assert_eq!(baseline.checked_add_deviation(d).unwrap(), measured);
    assert_eq!(
        "+2.2 kW".parse::<Deviation>().unwrap(),
        Deviation::from_watts(2_200)
    );
    assert_eq!(Deviation::ZERO.to_string(), "0 W");
    assert_eq!(Deviation::ZERO.direction(), Direction::Zero);
}
