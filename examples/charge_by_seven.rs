//! An EV must have 30 kWh by 07:00 on an 11 kW charger: a plan the charger's box accepts is
//! refused for the departure energy; two cars pooled give an outer aggregate, and a split of a
//! pool plan is found and checked. Run with `cargo run --example charge_by_seven`.

use flexibility::jiff::civil::{date, time};
use flexibility::jiff::tz::TimeZone;
use flexibility::pool::{self, Aggregate, Split};
use flexibility::{
    EnergyEnvelope, Envelope, Grid, IspDuration, Level, Limit, Provenance, Schedule, Series,
    Window, kw, kwh,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let berlin = TimeZone::get("Europe/Berlin")?;
    let night =
        Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?.slice(1..=28)?;
    let all = Window::new(night.start(), night.end())?;
    let seven = night.local(time(7, 0, 0, 0))?;
    let cpo = Provenance::new("emob.example", "charger-11kW", night.start());
    let charger =
        Envelope::unbounded(night.clone()).apply(&Limit::band(all, kw!(0), kw!(11), cpo)?)?;

    let car = |reference: &str, need| {
        EnergyEnvelope::new(charger.clone(), kwh!(0)).level_at(
            seven,
            Level::at_least(need),
            Provenance::new("emob.example", reference, night.start()),
        )
    };
    let anna = car("departure-anna", kwh!(30))?;
    let ben = car("departure-ben", kwh!(20))?;

    let flat = |p| {
        Schedule::new(
            Series::filled(night.clone(), p),
            Provenance::new("cpo.example", "plan", night.start()),
        )
    };
    let report = anna.check(&flat(kw!(4)))?;
    println!("power violations: {}", report.power.len());
    for v in &report.level {
        println!("{v}");
    }
    assert!(anna.check(&flat(kw!(5)))?.fits());

    // The depot's pool: 0–22 kW, and at least 50 kWh by 07:00 — an outer approximation.
    match pool::aggregate(
        &[anna.clone(), ben.clone()],
        Provenance::new("cpo.example", "depot", night.start()),
    )? {
        Aggregate::Outer(env) => println!(
            "pool: {} per ISP, {} after ISP 28 (outer: decide a plan before offering it)",
            env.power().bounds(1).ok_or("no ISP")?,
            env.level_after(28).ok_or("no ISP")?
        ),
        Aggregate::Exact(_) => unreachable!("the cars have departure energies"),
    }

    // Can the two follow a flat plan? 8 kW, yes; 7 kW leaves the pool short.
    let Split::Found(plans) = pool::find_split(&flat(kw!(8)), &[&anna, &ben])? else {
        return Err("8 kW is enough for both".into());
    };
    let found: Vec<_> = [&anna, &ben].into_iter().zip(&plans).collect();
    assert!(pool::check_split(&flat(kw!(8)), &found)?.fits());
    if let Split::Impossible(why) = pool::find_split(&flat(kw!(7)), &[&anna, &ben])? {
        println!("7 kW: {why}");
    }

    // Your own split is checked the same way: 6 kW and 2 kW leaves Ben short, 5 kW and 3 kW
    // works.
    let split = pool::check_split(
        &flat(kw!(8)),
        &[(&anna, &flat(kw!(6))), (&ben, &flat(kw!(2)))],
    )?;
    for (device, r) in &split.devices {
        for v in &r.level {
            println!("device {device}: {v}");
        }
    }
    assert!(!split.fits());
    assert!(
        pool::check_split(
            &flat(kw!(8)),
            &[(&anna, &flat(kw!(5))), (&ben, &flat(kw!(3)))]
        )?
        .fits()
    );
    println!("5 kW + 3 kW: fits");
    Ok(())
}
