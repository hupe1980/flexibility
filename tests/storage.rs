//! 007: storage — limits on the level a plan reaches.

mod common;

use common::{at, berlin, day, day_of};
use flexibility::jiff::civil::{date, time};
use flexibility::{
    Bounds, EnergyEnvelope, Envelope, Error, Grid, Level, LevelBroken, Limit, Power, Provenance,
    Schedule, Series, Window, kw, kwh,
};

fn who(reference: &str) -> Provenance {
    Provenance::new("emob.example", reference, at(0, 0))
}

fn power(grid: &Grid, min: Power, max: Power) -> Envelope {
    let all = Window::new(grid.start(), grid.end()).unwrap();
    Envelope::unbounded(grid.clone())
        .apply(&Limit::new(
            all,
            Bounds::new(Some(min), Some(max)).unwrap(),
            who("charger"),
        ))
        .unwrap()
}

fn plan(grid: &Grid, p: Power) -> Schedule {
    Schedule::new(Series::filled(grid.clone(), p), who("plan"))
}

/// 00:00–07:00, an 11 kW charger, an empty car that needs 30 kWh by 07:00.
fn ev() -> EnergyEnvelope {
    let night = day().slice(1..=28).unwrap();
    EnergyEnvelope::new(power(&night, kw!(0), kw!(11)), kwh!(0))
        .level_at(
            night.local(time(7, 0, 0, 0)).unwrap(),
            Level::at_least(kwh!(30)),
            who("departure"),
        )
        .unwrap()
}

#[test]
fn a_plan_the_box_accepts_misses_the_departure_energy() {
    let night = ev().grid().clone();
    let report = ev().check(&plan(&night, kw!(4))).unwrap();
    assert_eq!(report.power, []);
    assert_eq!(report.level.len(), 1);
    let v = &report.level[0];
    assert_eq!(
        (v.after.isp(), v.level, v.broken),
        (28, kwh!(28), LevelBroken::Below(kwh!(30)))
    );
    assert!(!report.fits());
    assert!(ev().check(&plan(&night, kw!(5))).unwrap().fits(), "35 kWh");
}

#[test]
fn a_level_bound_must_sit_on_a_boundary() {
    let night = ev().grid().clone();
    let err = ev()
        .level_at(
            night.local(time(6, 50, 0, 0)).unwrap(),
            Level::at_least(kwh!(1)),
            who("x"),
        )
        .unwrap_err();
    assert!(matches!(err, Error::NotABoundary { .. }), "{err}");
    assert!(err.hint().is_some());
    assert!(matches!(
        Level::between(kwh!(2), kwh!(1)),
        Err(Error::InvertedLevel { .. })
    ));
}

#[test]
fn a_battery_stays_in_its_state_of_charge_window() {
    let g = day().slice(69..=76).unwrap();
    let battery = EnergyEnvelope::new(power(&g, kw!(-5), kw!(5)), kwh!(5))
        .level_always(Level::between(kwh!(1), kwh!(9)).unwrap(), who("capacity"))
        .unwrap();
    // −4 kW for two hours: 1 kWh per ISP, so the level is 4, 3, 2, 1, 0, … after ISPs 69, 70, …
    let report = battery.check(&plan(&g, kw!(-4))).unwrap();
    let after: Vec<_> = report.level.iter().map(|v| v.after.isp()).collect();
    assert_eq!(after, [73, 74, 75, 76]);
    assert_eq!(report.level[0].level, kwh!(0));
    assert_eq!(
        report.level[0].to_string(),
        "after ISP 73 (18:00–18:15 +01:00): level 0 Wh below min 1 kWh set by emob.example capacity"
    );
    let wave = Series::new(
        g.clone(),
        vec![
            kw!(4),
            kw!(4),
            kw!(-4),
            kw!(-4),
            kw!(4),
            kw!(-4),
            kw!(0),
            kw!(0),
        ],
    )
    .unwrap();
    assert!(
        battery
            .check(&Schedule::new(wave, who("plan")))
            .unwrap()
            .fits()
    );
}

#[test]
fn the_stricter_level_wins_and_names_its_source() {
    let g = day().slice(69..=70).unwrap();
    let b = EnergyEnvelope::new(power(&g, kw!(-5), kw!(5)), kwh!(5))
        .level_always(Level::between(kwh!(1), kwh!(9)).unwrap(), who("capacity"))
        .unwrap()
        .level_at(g.end(), Level::at_least(kwh!(4)), who("reserve"))
        .unwrap();
    assert_eq!(
        b.level_after(70),
        Some(Level::between(kwh!(4), kwh!(9)).unwrap())
    );
    let (min, max) = b.level_sources(70).unwrap();
    assert_eq!((min, max), (Some(&who("reserve")), Some(&who("capacity"))));
    assert_eq!(
        b.level_after(69),
        Some(Level::between(kwh!(1), kwh!(9)).unwrap())
    );
}

#[test]
fn a_dst_day_finds_seven_oclock() {
    let short = day_of(date(2026, 3, 29));
    let seven = short.local(time(7, 0, 0, 0)).unwrap();
    let car = EnergyEnvelope::new(power(&short, kw!(0), kw!(11)), kwh!(0))
        .level_at(seven, Level::at_least(kwh!(30)), who("departure"))
        .unwrap();
    // 02:00–03:00 does not exist on this day: 07:00 ends ISP 24, not 28.
    assert_eq!(car.level_after(24), Some(Level::at_least(kwh!(30))));
    assert_eq!(car.level_after(28), Some(Level::default()));
    let _ = berlin();
}

#[test]
fn a_level_past_the_energy_range_is_refused() {
    let g = day().slice(69..=69).unwrap();
    let full = EnergyEnvelope::new(
        Envelope::unbounded(g.clone()),
        flexibility::Energy::from_watt_seconds(i64::MAX),
    );
    assert!(matches!(
        full.check(&plan(&g, kw!(1))),
        Err(Error::Overflow { .. })
    ));
}
