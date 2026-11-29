//! A DSO settles a UFTP FlexOrder and builds the settlement item; the aggregator checks it
//! with `uftp`'s own settlement check, recomputes it from the message alone, and catches a
//! wrong deficiency. Run with `cargo run --features uftp --example check_a_settlement`.

use flexibility::MeasurementPoint;
use flexibility::baseline;
use flexibility::uftp::{self, FlexSign, wire};
use flexibility::{Provenance, Rounding, Schedule, Series, Window, kw, settle};
use wire::rust_decimal::Decimal;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // The order: 300 kW less consumption in ISPs 69–76 (17:00–19:00), half activated.
    let now: wire::jiff::Timestamp = "2026-11-30T12:00:00Z".parse()?;
    let meta = wire::Metadata::new(
        "dso.example".parse()?,
        "agr.example".parse()?,
        now,
        wire::MessageUuid::from_bytes([5; 16]),
    );
    let mut order = wire::FlexOrder::unsolicited(
        wire::FlexHeader::new(
            meta,
            "Europe/Amsterdam".parse()?,
            "2026-12-01".parse()?,
            "ean.871685900012636543".parse()?,
        ),
        vec![wire::PowerIsp {
            span: wire::IspSpan::new(69, 8)?,
            power: -300_000,
        }],
        "95.00".parse()?,
        wire::Currency::EUR,
        "ORD-1",
    );
    order.baseline_reference = Some("mbma@1".into());
    order.activation_factor = wire::ActivationFactor::new(Decimal::new(50, 2))?;

    // The DSO's side. The ordered deviation is the ISP power × the activation factor.
    let ordered = uftp::ordered(&order, Rounding::Exact)?;
    let event = ordered.grid().clone();
    println!("ordered: {} in each of {event}", ordered.values()[0]);

    // The aggregator's D-Prognosis, 400 kW flat, is the baseline; the meter says the rest.
    let window = Window::new(event.start(), event.end())?;
    let prognosis = Provenance::new("agr.example", "d-prognosis", now);
    let base = baseline::dprognosis(
        &Schedule::new(Series::filled(event.clone(), kw!(400)), prognosis),
        window,
    )?;
    let actual = Series::new(
        event.clone(),
        vec![
            kw!(250),
            kw!(250),
            kw!(260),
            kw!(280),
            kw!(300),
            kw!(320),
            kw!(350),
            kw!(400),
        ],
    )?;
    let ours = settle(&base, &actual, &ordered, MeasurementPoint::ConnectionPoint)?;

    // The order named mbma@1: a settlement on dprognosis@1 is refused before it is sent.
    if let Err(e) = uftp::settlement(&order, &ours, FlexSign::AsOrdered) {
        println!("refused: {e}");
    }
    order.baseline_reference = None;
    let item = uftp::settlement(&order, &ours, FlexSign::AsOrdered)?;

    // The aggregator's side: uftp's own check against the order it accepted ...
    let period = order.header.period;
    let received = wire::FlexSettlement::new(
        order.header.meta.clone(),
        period,
        period,
        wire::Currency::EUR,
        vec![item.clone()],
    );
    for status in received.check_against([&order])? {
        println!("uftp: {:?}", status.disposition);
    }
    // ... and the arithmetic, recomputed from the message alone.
    assert_eq!(uftp::check(&item, FlexSign::AsOrdered)?, []);
    println!(
        "clean: {} ISPs, baseline {:?}",
        item.isps.len(),
        item.baseline_reference
    );

    // A DSO that forgot the deficiency in ISP 73:
    let mut wrong = item;
    wrong.isps[4].power_deficiency = 0;
    for d in uftp::check(&wrong, FlexSign::AsOrdered)? {
        println!("{d}");
    }
    Ok(())
}
