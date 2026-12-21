//! A site energy manager behind a § 14a control box: the connection's contractual maximum over
//! EEBUS, the heat pump's minimum from `metering`, the grid operator's LPC limit, failsafes
//! that keep the minimum and stop feed-in, and the evening's Lastgang as actual power. Run with
//! `cargo run --features eebus,metering --example control_box`.

use std::time::Duration;

use flexibility::eebus::{self, Direction, LimitWrite, NominalMax};
use flexibility::jiff::civil::{date, time};
use flexibility::jiff::tz::TimeZone;
use flexibility::metering::{self, wire};
use flexibility::{
    Bounds, Envelope, Grid, IspDuration, Limit, Provenance, Rounding, Schedule, Series, kw,
};
use wire::grid::para14a::{
    Anlage, Para14aConfig, SteuVeFallgruppe, mindestleistung_direktansteuerung,
    steuerbare_verbrauchseinrichtungen,
};
use wire::{DayBoundary, MeterInterval, ObisCode, QualityFlag, Resolution, dec};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let berlin = TimeZone::get("Europe/Berlin")?;
    let day = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?;
    let whole_day = day.window(time(0, 0, 0, 0), time(0, 0, 0, 0))?;
    let received = day.local(time(17, 0, 0, 0))?;

    // The § 14a minimum of a 20.001 kW heat pump: 0,4 × 20,001 kW, kept to the watt above.
    let pump = steuerbare_verbrauchseinrichtungen(&[Anlage::new(
        SteuVeFallgruppe::Waermepumpe,
        dec!(20.001),
    )])
    .ok_or("no controllable device")?;
    let minimum = mindestleistung_direktansteuerung(&pump[0], &Para14aConfig::bk6_22_300())
        .ok_or("minimum out of range")?;
    let rule = Provenance::new("bnetza.de", "BK6-22-300 Anlage 1 Ziff. 4.5", received);
    let guarantee = metering::guarantee(minimum, whole_day, rule)?;
    println!("guarantee: {} ({minimum})", guarantee.power());

    // The control box writes LPC: 8.5 kW for two hours.
    let dso = Provenance::new("dso.example", "lpc-2026-12-01-17", received);
    let write = LimitWrite::active_for(8_500, Duration::from_secs(7_200));
    let cap = eebus::limit(
        Direction::Consumption,
        &write,
        received,
        day.end(),
        Rounding::Exact,
        dso,
    )?
    .ok_or("deactivated")?;
    // The connection: 30 kW drawn and 10 kW fed in, as the contract allows [LPC/LPP-042].
    let drawn = eebus::nominal_max(
        Direction::Consumption,
        NominalMax::contractual(30_000),
        Rounding::Exact,
    )?;
    let fed = eebus::nominal_max(
        Direction::Production,
        NominalMax::contractual(10_000),
        Rounding::Exact,
    )?;
    let connection = Bounds::new(fed.min(), drawn.max())?;
    assert_eq!(connection, Bounds::new(Some(kw!(-10)), Some(kw!(30)))?);
    println!("connection: {connection}");
    let contract = Provenance::new("ems.local", "contractual-nominal-max", received);
    let site = Envelope::unbounded(day.clone())
        .apply(&Limit::new(whole_day, connection, contract))?
        .guarantee(&guarantee)?
        .apply(&cap)?;

    // The plan: the heat pump at 11 kW all evening. Where does it break the cap, and why?
    let plan = Schedule::new(
        Series::filled(day.clone(), kw!(11)),
        Provenance::new("ems.local", "plan-1", received),
    );
    let violations = plan.check(&site)?;
    println!(
        "{} ISPs over the cap, first: {}",
        violations.len(),
        violations[0]
    );
    println!(
        "{}",
        site.explain(violations[0].label.isp()).ok_or("no ISP")?
    );

    // The failsafes: planned as caps, checked against the minimum, then stated as the
    // `FailsafeValues` the Energy Guard is built from. 4.2 kW would break the § 14a minimum;
    // the PV inverter feeds in nothing while the box is lost.
    let fallback = day.window(time(17, 0, 0, 0), time(19, 0, 0, 0))?;
    let ems = Provenance::new("ems.local", "failsafe-1", received);
    let too_low = Limit::consumption_cap(fallback, kw!(4.2), ems.clone());
    assert!(site.apply(&too_low).is_err());
    let planned = Limit::consumption_cap(fallback, guarantee.power(), ems.clone());
    site.apply(&planned)?;
    let no_feed_in = Limit::feed_in_cap(fallback, kw!(0), ems.clone())?;
    let failsafe = eebus::write_failsafe([&planned, &no_feed_in])?;
    println!("failsafe: {failsafe}");

    // The heat pump loses its guard at 17:00: it is held to that cap for at least two hours.
    let applied = failsafe
        .get(Direction::Consumption)
        .ok_or("no LPC failsafe")?;
    let held = eebus::failsafe(
        Direction::Consumption,
        &applied,
        received,
        Rounding::Exact,
        ems,
    )?;
    assert_eq!(held, planned);

    // After the event: the Lastgang of 17:00–18:00 as average power, for settlement.
    let hour = day.slice(69..=72)?;
    let intervals = hour
        .numbers()
        .map(|isp| {
            let iv = hour.interval(isp).ok_or("no ISP")?;
            Ok(
                MeterInterval::new(iv.from(), iv.until(), dec!(2.125), QualityFlag::Measured)?
                    .with_obis(ObisCode::STROM_BEZUG_LASTGANG),
            )
        })
        .collect::<Result<Vec<_>, Box<dyn std::error::Error>>>()?;
    let lastgang = wire::Series::new(Resolution::QUARTER_HOUR, DayBoundary::Strom, intervals)?;
    let actual = metering::power(&[&lastgang], &hour, Rounding::Exact)?;
    println!("actual: {} per ISP of {hour}", actual.values()[0]);
    Ok(())
}
