//! 004: the UFTP settlement converter.
#![cfg(feature = "uftp")]

use flexibility::MeasurementPoint;
use flexibility::baseline;
use flexibility::jiff::Timestamp;
use flexibility::jiff::civil::date;
use flexibility::jiff::tz::TimeZone;
use flexibility::uftp::{self, Discrepancy, FlexSign, Kind, wire};
use flexibility::{
    Deviation, Grid, IspDuration, MethodId, Power, Provenance, Schedule, Series, Settlement,
    Window, settle,
};
use proptest::prelude::*;

fn settlement(base: i64, actual: &[i64], order: i64) -> Settlement {
    let berlin = TimeZone::get("Europe/Berlin").unwrap();
    let day = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES).unwrap();
    let n = u32::try_from(actual.len()).unwrap();
    let g = day.slice(69..=68 + n).unwrap();
    let all = Window::new(g.start(), g.end()).unwrap();
    let who = Provenance::new("agr.example", "d-prognosis", Timestamp::UNIX_EPOCH);
    let b = baseline::dprognosis(
        &Schedule::new(Series::filled(g.clone(), Power::from_watts(base)), who),
        all,
    )
    .unwrap();
    let a = Series::new(
        g.clone(),
        actual.iter().map(|&w| Power::from_watts(w)).collect(),
    )
    .unwrap();
    settle(
        &b,
        &a,
        &Series::filled(g, Deviation::from_watts(order)),
        MeasurementPoint::ConnectionPoint,
    )
    .unwrap()
}

fn message(isps: Vec<wire::SettlementIsp>) -> wire::FlexOrderSettlement {
    wire::FlexOrderSettlement {
        order_reference: None,
        period: date(2026, 12, 1),
        contract_id: None,
        d_prognosis_message_id: None,
        baseline_reference: Some("dprognosis@1".into()),
        congestion_point: "ean.871685900012345678".parse().unwrap(),
        price: wire::Amount::ZERO,
        penalty: wire::Amount::ZERO,
        net_settlement: wire::Amount::ZERO,
        isps,
    }
}

const MW: i64 = 1_000_000;

fn uftp_example() -> Settlement {
    settlement(
        10 * MW,
        &[7 * MW, 8 * MW, 9 * MW, 10 * MW, 11 * MW],
        -2 * MW,
    )
}

#[test]
fn the_uftp_example_converts_and_checks_clean() {
    let isps = uftp::isps(&uftp_example(), FlexSign::Magnitude).unwrap();
    assert_eq!(isps.len(), 5);
    assert_eq!((isps[0].span.start(), isps[0].span.duration()), (69, 1));
    let rows: Vec<_> = isps
        .iter()
        .map(|e| {
            (
                e.actual_power / MW,
                e.delivered_flex_power / MW,
                e.power_deficiency / MW,
            )
        })
        .collect();
    assert_eq!(
        rows,
        [(7, 2, 0), (8, 2, 0), (9, 1, 1), (10, 0, 2), (11, 0, 3)]
    );
    assert_eq!(isps[0].ordered_flex_power, -2 * MW);
    assert_eq!(
        uftp::check(&message(isps), FlexSign::Magnitude).unwrap(),
        []
    );
}

#[test]
fn a_wrong_deficiency_is_named() {
    let mut isps = uftp::isps(&uftp_example(), FlexSign::Magnitude).unwrap();
    isps[2].power_deficiency = 0;
    let found = uftp::check(&message(isps), FlexSign::Magnitude).unwrap();
    assert_eq!(
        found,
        [Discrepancy {
            isp: 71,
            kind: Kind::Field {
                field: "PowerDeficiency",
                sent: 0,
                expected: MW
            }
        }]
    );
    assert_eq!(
        found[0].to_string(),
        "ISP 71: PowerDeficiency sent 0 W, expected 1 MW"
    );
}

#[test]
fn a_span_is_checked_isp_by_isp() {
    let e = wire::SettlementIsp {
        span: wire::IspSpan::new(10, 3).unwrap(),
        baseline_power: 10 * MW,
        ordered_flex_power: -2 * MW,
        actual_power: 9 * MW,
        delivered_flex_power: MW,
        power_deficiency: 0,
    };
    let found = uftp::check(&message(vec![e]), FlexSign::Magnitude).unwrap();
    assert_eq!(
        found.iter().map(|d| d.isp).collect::<Vec<_>>(),
        [10, 11, 12]
    );
}

#[test]
fn the_delivered_reading_is_the_callers() {
    let isps = uftp::isps(&uftp_example(), FlexSign::Magnitude).unwrap();
    let as_ordered = uftp::check(&message(isps), FlexSign::AsOrdered).unwrap();
    let fields = |name: &str| {
        as_ordered
            .iter()
            .filter(|d| matches!(d.kind, Kind::Field { field, .. } if field == name))
            .count()
    };
    assert_eq!(
        fields("DeliveredFlexPower"),
        3,
        "the three ISPs that delivered"
    );
    assert_eq!(
        fields("PowerDeficiency"),
        3,
        "the three ISPs short of the order"
    );
    let signed = uftp::isps(&uftp_example(), FlexSign::AsOrdered).unwrap();
    assert_eq!(signed[0].delivered_flex_power, -2 * MW);
    assert_eq!(
        signed[4].power_deficiency,
        -3 * MW,
        "deficiency has the ordered sign"
    );
    assert_eq!(
        uftp::check(&message(signed), FlexSign::AsOrdered).unwrap(),
        []
    );
}

#[test]
fn baseline_references_round_trip_and_unknown_is_unknown() {
    for m in MethodId::ALL {
        assert_eq!(uftp::method_of(&uftp::baseline_reference(m)), Some(m));
    }
    assert_eq!(uftp::method_of("GOPACS-baseline-v2"), None);
}

#[test]
fn compare_names_differing_fields_and_one_sided_isps() {
    let ours = uftp_example();
    let mut isps = uftp::isps(&ours, FlexSign::Magnitude).unwrap();
    assert_eq!(
        uftp::compare(&message(isps.clone()), &ours, FlexSign::Magnitude).unwrap(),
        []
    );
    isps[2].actual_power += 1;
    let last = isps.pop().unwrap();
    let mut extra = last;
    extra.span = wire::IspSpan::single(90).unwrap();
    isps.push(extra);
    let found = uftp::compare(&message(isps), &ours, FlexSign::Magnitude).unwrap();
    assert_eq!(
        found[0],
        Discrepancy {
            isp: 71,
            kind: Kind::Field {
                field: "ActualPower",
                sent: 9 * MW + 1,
                expected: 9 * MW
            }
        }
    );
    assert!(found.contains(&Discrepancy {
        isp: 73,
        kind: Kind::MissingInMessage
    }));
    assert!(found.contains(&Discrepancy {
        isp: 90,
        kind: Kind::MissingInOurs
    }));
}

proptest! {
    // SC-002: every converted settlement checks clean, under either reading.
    #[test]
    fn every_converted_settlement_checks_clean(base in -20_000i64..20_000, actual in proptest::collection::vec(-20_000i64..20_000, 1..8), order in -10_000i64..10_000) {
        let s = settlement(base, &actual, order);
        for sign in [FlexSign::Magnitude, FlexSign::AsOrdered] {
            let m = message(uftp::isps(&s, sign).unwrap());
            prop_assert_eq!(uftp::check(&m, sign).unwrap(), vec![]);
            prop_assert_eq!(uftp::compare(&m, &s, sign).unwrap(), vec![]);
        }
    }
}

// --- 005: requests, offers, orders and the settlement item -----------------------------------

mod orders {
    use super::*;
    use flexibility::uftp::FlexSign;
    use flexibility::{Disposition, Error, MisfitKind, Rounding};
    use wire::rust_decimal::Decimal;

    const DSO: &str = "dso.example";
    const AGR: &str = "agr.example";

    fn id(n: u8) -> wire::MessageUuid {
        wire::MessageUuid::from_bytes([n; 16])
    }

    fn header(n: u8, period: &str) -> wire::FlexHeader {
        let now: Timestamp = "2026-11-30T12:00:00Z".parse().unwrap();
        let meta = wire::Metadata::new(DSO.parse().unwrap(), AGR.parse().unwrap(), now, id(n));
        wire::FlexHeader::new(
            meta,
            "Europe/Amsterdam".parse().unwrap(),
            period.parse().unwrap(),
            "ean.871685900012636543".parse().unwrap(),
        )
    }

    fn span(start: u32, duration: u32) -> wire::IspSpan {
        wire::IspSpan::new(start, duration).unwrap()
    }

    fn power(start: u32, duration: u32, power: i64) -> wire::PowerIsp {
        wire::PowerIsp {
            span: span(start, duration),
            power,
        }
    }

    fn factor(hundredths: i64) -> wire::ActivationFactor {
        wire::ActivationFactor::new(Decimal::new(hundredths, 2)).unwrap()
    }

    fn order(isps: Vec<wire::PowerIsp>, hundredths: i64) -> wire::FlexOrder {
        wire::FlexOrder {
            header: header(5, "2026-12-01"),
            isps,
            unsolicited: Some(true),
            flex_offer_message_id: None,
            service_type: None,
            contract_id: None,
            d_prognosis_message_id: None,
            baseline_reference: None,
            price: "95.00".parse().unwrap(),
            currency: wire::Currency::EUR,
            order_reference: "ORD-1".into(),
            option_reference: None,
            activation_factor: factor(hundredths),
        }
    }

    /// Our settlement of `order`: a flat D-Prognosis `base`, and `actual` per ordered ISP.
    fn settle_order(order: &wire::FlexOrder, base: i64, actual: impl Fn(u32) -> i64) -> Settlement {
        let ordered = uftp::ordered(order, Rounding::HalfAwayFromZero).unwrap();
        let g = ordered.grid().clone();
        let who = Provenance::new(AGR, "d-prognosis", Timestamp::UNIX_EPOCH);
        let b = baseline::dprognosis(
            &Schedule::new(Series::filled(g.clone(), Power::from_watts(base)), who),
            Window::new(g.start(), g.end()).unwrap(),
        )
        .unwrap();
        let a = Series::new(
            g.clone(),
            g.numbers().map(|n| Power::from_watts(actual(n))).collect(),
        )
        .unwrap();
        settle(&b, &a, &ordered, MeasurementPoint::ConnectionPoint).unwrap()
    }

    fn accepted_by_uftp(order: &wire::FlexOrder, item: wire::FlexOrderSettlement) -> bool {
        let period = order.header.period;
        let settlement = wire::FlexSettlement::new(
            order.header.meta.clone(),
            period,
            period,
            wire::Currency::EUR,
            vec![item],
        );
        let statuses = settlement.check_against([order]).unwrap();
        statuses
            .iter()
            .all(|s| s.disposition == wire::AcceptedDisputed::Accepted)
    }

    #[test]
    fn a_request_keeps_numbers_bounds_dispositions_and_provenance() {
        let request = wire::FlexRequest::new(
            header(1, "2026-12-01"),
            "2026-11-30T18:00:00Z".parse().unwrap(),
            vec![
                wire::FlexRequestIsp::requested(span(69, 8), -500_000, 0),
                wire::FlexRequestIsp::available(span(77, 1), -100_000, 100_000),
                wire::FlexRequestIsp {
                    span: span(78, 1),
                    disposition: None,
                    min_power: -1,
                    max_power: 1,
                },
            ],
        );
        let env = uftp::request(&request).unwrap();
        assert_eq!(env.grid().count(), 96);
        let b = env.band(69).unwrap();
        assert_eq!(
            (b.min.watts(), b.max.watts(), b.disposition),
            (-500_000, 0, Disposition::Requested)
        );
        assert_eq!(env.band(77).unwrap().disposition, Disposition::Available);
        assert_eq!(
            env.band(78).unwrap().disposition,
            Disposition::Unstated,
            "never guessed"
        );
        assert_eq!(env.band(1), None);
        assert_eq!(env.provenance().issuer(), DSO);
        assert_eq!(env.provenance().reference(), id(1).to_string());

        // The order for ISPs 69–76 checks against the whole-day request directly.
        let fits = uftp::profile(&request.header, &[power(69, 8, -300_000)]).unwrap();
        assert_eq!(env.check(&fits).unwrap(), []);
        let short = uftp::profile(&request.header, &[power(69, 7, -300_000)]).unwrap();
        assert_eq!(
            env.check(&short).unwrap(),
            [],
            "0 W is within -500 kW to 0 W"
        );
        let over = uftp::profile(&request.header, &[power(69, 1, -600_000)]).unwrap();
        assert_eq!(env.check(&over).unwrap().len(), 1);
    }

    #[test]
    fn a_profile_spans_first_to_last_with_nothing_in_between() {
        let p = uftp::profile(
            &header(3, "2026-12-01"),
            &[power(69, 4, -300_000), power(75, 1, -100_000)],
        )
        .unwrap();
        assert_eq!(p.grid().numbers(), 69..=75);
        let w: Vec<_> = p
            .values()
            .iter()
            .map(|d| d.map(flexibility::Deviation::watts))
            .collect();
        let named = Some(-300_000);
        assert_eq!(w, [named, named, named, named, None, None, Some(-100_000)]);
    }

    #[test]
    fn a_gap_in_an_offer_is_not_offered_and_a_gap_in_an_order_orders_nothing() {
        let request = wire::FlexRequest::new(
            header(1, "2026-12-01"),
            "2026-11-30T18:00:00Z".parse().unwrap(),
            vec![wire::FlexRequestIsp::requested(
                span(69, 4),
                -50_000,
                -10_000,
            )],
        );
        let env = uftp::request(&request).unwrap();
        let isps = [power(69, 2, -20_000), power(72, 1, -20_000)];
        let offered = uftp::profile(&request.header, &isps).unwrap();
        assert_eq!(offered.get(71), Some(&None));
        let m = env.check(&offered).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].label.isp(), 71);
        assert!(matches!(m[0].kind, MisfitKind::NotOffered { .. }));

        let o = uftp::ordered(&order(isps.to_vec(), 100), Rounding::Exact).unwrap();
        let w: Vec<_> = o.values().iter().map(|d| d.watts()).collect();
        assert_eq!(w, [-20_000, -20_000, 0, -20_000]);
    }

    #[test]
    fn an_isp_named_twice_or_outside_the_day_is_refused() {
        let h = header(3, "2026-12-01");
        assert!(matches!(
            uftp::profile(&h, &[power(69, 2, 1), power(70, 1, 1)]),
            Err(Error::Unrepresentable { field: "ISP", .. })
        ));
        assert!(matches!(
            uftp::profile(&h, &[power(96, 2, 1)]),
            Err(Error::IspRange { .. })
        ));
        assert!(matches!(uftp::profile(&h, &[]), Err(Error::NoData { .. })));
    }

    #[test]
    fn the_activation_factor_is_applied_once_with_a_named_rounding() {
        let half = order(vec![power(69, 1, -333)], 50);
        assert!(matches!(
            uftp::ordered(&half, Rounding::Exact),
            Err(Error::Inexact { .. })
        ));
        let o = uftp::ordered(&half, Rounding::HalfAwayFromZero).unwrap();
        assert_eq!(o.values()[0].watts(), -167);
        let full = order(vec![power(69, 1, -333)], 100);
        assert_eq!(
            uftp::ordered(&full, Rounding::Exact).unwrap().values()[0].watts(),
            -333
        );
    }

    #[test]
    fn the_settlement_item_is_accepted_by_uftp() {
        let o = order(vec![power(69, 8, -300_000)], 50);
        let ours = settle_order(&o, 400_000, |n| if n < 73 { 260_000 } else { 300_000 });
        let item = uftp::settlement(&o, &ours, FlexSign::AsOrdered).unwrap();
        assert_eq!(item.isps.len(), 8);
        assert_eq!(item.isps[0].ordered_flex_power, -150_000);
        assert_eq!(item.baseline_reference.as_deref(), Some("dprognosis@1"));
        assert_eq!(item.order_reference.as_deref(), Some("ORD-1"));
        assert_eq!(uftp::check(&item, FlexSign::AsOrdered).unwrap(), []);
        assert!(accepted_by_uftp(&o, item));
    }

    #[test]
    fn a_gap_in_the_order_is_not_settled() {
        let o = order(vec![power(69, 2, -300_000), power(73, 1, -300_000)], 100);
        let ours = settle_order(&o, 400_000, |_| 100_000);
        assert_eq!(ours.lines().len(), 5);
        let item = uftp::settlement(&o, &ours, FlexSign::Magnitude).unwrap();
        let isps: Vec<_> = item.isps.iter().map(|e| e.span.start()).collect();
        assert_eq!(isps, [69, 70, 73]);
        assert!(accepted_by_uftp(&o, item));
    }

    /// audit-and-harden/SR-001: the item is of the whole order and its powers, or refused.
    #[test]
    fn sr_032_001_a_settlement_of_another_order_or_of_part_of_it_is_refused() {
        let whole = order(vec![power(69, 8, -300_000)], 100);
        let refused = |settled: &wire::FlexOrder| {
            let ours = settle_order(settled, 400_000, |_| 100_000);
            uftp::settlement(&whole, &ours, FlexSign::AsOrdered)
                .unwrap_err()
                .to_string()
        };
        // Two of the eight ISPs, the first or the last.
        for part in [power(69, 2, -300_000), power(75, 2, -300_000)] {
            let text = refused(&order(vec![part], 100));
            assert!(text.starts_with("ISP differs"), "{text}");
        }
        // Another power, sign, activation factor, or an ISP more.
        for (other, ours) in [
            (
                order(vec![power(69, 8, -200_000)], 100),
                "-200000 W in ISP 69",
            ),
            (
                order(vec![power(69, 8, 300_000)], 100),
                "300000 W in ISP 69",
            ),
            (
                order(vec![power(69, 8, -300_000)], 50),
                "-150000 W in ISP 69",
            ),
            (
                order(vec![power(69, 9, -300_000)], 100),
                "-300000 W in ISP 77",
            ),
            (
                order(vec![power(69, 7, -300_000), power(76, 1, 0)], 100),
                "0 W in ISP 76",
            ),
        ] {
            let text = refused(&other);
            assert!(
                text.starts_with(&format!("OrderedFlexPower differs: ours {ours},")),
                "{text}"
            );
        }
    }

    #[test]
    fn any_rounding_of_the_orders_power_is_the_orders() {
        // 333 W × 0.5 = 166.5 W.
        let o = order(vec![power(69, 2, -333)], 50);
        for (watts, fits) in [(-165, false), (-166, true), (-167, true), (-168, false)] {
            let g = uftp::ordered(&o, Rounding::TowardZero)
                .unwrap()
                .grid()
                .clone();
            let who = Provenance::new(AGR, "d-prognosis", Timestamp::UNIX_EPOCH);
            let b = baseline::dprognosis(
                &Schedule::new(Series::filled(g.clone(), Power::from_watts(1_000)), who),
                Window::new(g.start(), g.end()).unwrap(),
            )
            .unwrap();
            let ours = settle(
                &b,
                &Series::filled(g.clone(), Power::from_watts(800)),
                &Series::filled(g, Deviation::from_watts(watts)),
                MeasurementPoint::ConnectionPoint,
            )
            .unwrap();
            let item = uftp::settlement(&o, &ours, FlexSign::AsOrdered);
            assert_eq!(item.is_ok(), fits, "{watts} W");
        }
    }

    #[test]
    fn a_settlement_on_another_method_or_day_is_refused() {
        let mut o = order(vec![power(69, 4, -300_000)], 100);
        let ours = settle_order(&o, 400_000, |_| 100_000);
        o.baseline_reference = Some("mbma@1".into());
        let err = uftp::settlement(&o, &ours, FlexSign::AsOrdered).unwrap_err();
        assert!(matches!(
            err,
            Error::Mismatch {
                field: "BaselineReference",
                ..
            }
        ));
        assert_eq!(
            err.to_string(),
            "BaselineReference differs: ours dprognosis@1, theirs mbma@1"
        );
        // A suffix is not a method id: no one defined what it would mean.
        o.baseline_reference = Some("dprognosis@1(as sent)".into());
        assert!(uftp::settlement(&o, &ours, FlexSign::AsOrdered).is_err());
        o.baseline_reference = Some("dprognosis@1".into());
        assert!(uftp::settlement(&o, &ours, FlexSign::AsOrdered).is_ok());

        o.baseline_reference = None;
        o.d_prognosis_message_id = Some(id(2));
        let item = uftp::settlement(&o, &ours, FlexSign::AsOrdered).unwrap();
        assert_eq!(item.baseline_reference, None, "the D-Prognosis names it");

        o.header.period = date(2026, 12, 2);
        assert!(matches!(
            uftp::settlement(&o, &ours, FlexSign::AsOrdered),
            Err(Error::Mismatch {
                field: "Period",
                ..
            })
        ));
    }

    #[test]
    fn the_two_readings_write_the_documented_values() {
        // uftp's SettlementIsp docs: -300 kW ordered, -280 kW delivered.
        let o = order(vec![power(69, 1, -300_000)], 100);
        let ours = settle_order(&o, 400_000, |_| 120_000);
        let signed = uftp::isps(&ours, FlexSign::AsOrdered).unwrap();
        assert_eq!(
            (signed[0].delivered_flex_power, signed[0].power_deficiency),
            (-280_000, -20_000)
        );
        let magnitude = uftp::isps(&ours, FlexSign::Magnitude).unwrap();
        assert_eq!(
            (
                magnitude[0].delivered_flex_power,
                magnitude[0].power_deficiency
            ),
            (280_000, 20_000)
        );
        let up = order(vec![power(69, 1, 2_000_000)], 100);
        let ours = settle_order(&up, 0, |_| 2_000_000);
        for sign in [FlexSign::AsOrdered, FlexSign::Magnitude] {
            let e = uftp::isps(&ours, sign).unwrap()[0];
            assert_eq!((e.delivered_flex_power, e.power_deficiency), (2_000_000, 0));
        }
    }

    proptest! {
        // SC-002: every item this crate builds is accepted by uftp's own settlement check and
        // checks clean here, under either reading.
        #[test]
        fn every_item_is_accepted_by_uftp(
            powers in proptest::collection::vec(-500_000i64..500_000, 1..6),
            hundredths in 1i64..=100,
            base in -200_000i64..200_000,
            actual in -500_000i64..500_000,
        ) {
            let isps = powers
                .iter()
                .zip(40u32..)
                .map(|(&p, n)| power(n, 1, p))
                .collect();
            let o = order(isps, hundredths);
            let ours = settle_order(&o, base, |n| actual + i64::from(n));
            for sign in [FlexSign::AsOrdered, FlexSign::Magnitude] {
                let item = uftp::settlement(&o, &ours, sign).unwrap();
                prop_assert_eq!(uftp::check(&item, sign).unwrap(), vec![]);
                prop_assert!(accepted_by_uftp(&o, item));
            }
        }
    }
}
