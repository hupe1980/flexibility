//! 003 user stories 2 and 5: baselines by a named method, and their cards.

mod common;

use common::{agr, at, day, day_of, win};
use flexibility::baseline::{self, Adjustment, Applied, Derivation, Mbma, MethodId, XofY};
use flexibility::jiff::civil::date;
use flexibility::{Error, Power, Schedule, Series, kw, w};

/// A day with `level` everywhere and `event` in ISPs 69..=76.
fn flat(d: flexibility::jiff::civil::Date, level: Power) -> Series<Power> {
    Series::filled(day_of(d), level)
}

fn evening() -> flexibility::Window {
    win(17, 0, 19, 0)
}

#[test]
fn declared_baselines_are_the_declared_series() {
    let plan = Schedule::new(Series::filled(day(), kw!(6)), agr());
    for b in [
        baseline::dprognosis(&plan, evening()).unwrap(),
        baseline::schedule(&plan, evening()).unwrap(),
    ] {
        assert_eq!(b.series().values(), &[kw!(6); 8]);
        assert_eq!(b.series().grid().start(), at(17, 0));
        assert_eq!(b.derivation(), &Derivation::Declared { provenance: agr() });
    }
}

#[test]
fn mbma_averages_the_isps_before_the_gap() {
    let mut values = vec![kw!(1); 96];
    for (i, p) in [kw!(4), kw!(4), kw!(6), kw!(6)].into_iter().enumerate() {
        values[63 + i] = p; // ISPs 64..=67
    }
    values[67] = kw!(50); // ISP 68: inside the gap, ignored
    let measured = Series::new(day(), values).unwrap();
    let b = baseline::mbma(&measured, evening(), Mbma { n: 4, gap: 1 }).unwrap();
    assert_eq!(b.series().values(), &[kw!(5); 8]);
    assert_eq!(b.derivation(), &Derivation::Mbma { isps: 64..=67 });
    assert_eq!(b.method(), MethodId::Mbma1);
}

fn ten_days() -> Vec<Series<Power>> {
    // Nov 21..=30: level = day of month in kW, so the highest five are Nov 26..=30.
    (21..=30)
        .map(|d| flat(date(2026, 11, d), Power::from_watts(1_000 * i64::from(d))))
        .collect()
}

#[test]
fn xofy_takes_the_highest_days_and_names_them() {
    let history = ten_days();
    let b = baseline::xofy(
        &day(),
        evening(),
        &history,
        None,
        XofY {
            x: 5,
            y: 10,
            adjustment: Adjustment::None,
        },
    )
    .unwrap();
    // mean of 26..=30 kW = 28 kW
    assert_eq!(b.series().values(), &[kw!(28); 8]);
    let Derivation::XofY { days, adjustment } = b.derivation() else {
        panic!()
    };
    assert_eq!(
        days,
        &(26..=30)
            .rev()
            .map(|d| date(2026, 11, d))
            .collect::<Vec<_>>()
    );
    assert_eq!(adjustment, &None);
}

#[test]
fn xofy_ties_prefer_the_later_day_and_order_does_not_matter() {
    let mut history: Vec<_> = (21..=30).map(|d| flat(date(2026, 11, d), kw!(5))).collect();
    let forward = baseline::xofy(
        &day(),
        evening(),
        &history,
        None,
        XofY {
            x: 1,
            y: 10,
            adjustment: Adjustment::None,
        },
    )
    .unwrap();
    history.reverse();
    let backward = baseline::xofy(
        &day(),
        evening(),
        &history,
        None,
        XofY {
            x: 1,
            y: 10,
            adjustment: Adjustment::None,
        },
    )
    .unwrap();
    assert_eq!(forward, backward);
    assert_eq!(forward.digest(), backward.digest());
    let Derivation::XofY { days, .. } = forward.derivation() else {
        panic!()
    };
    assert_eq!(days, &[date(2026, 11, 30)]);
}

#[test]
fn additive_adjustment_shifts_and_respects_its_cap() {
    let history: Vec<_> = (21..=30).map(|d| flat(date(2026, 11, d), kw!(5))).collect();
    let today = flat(date(2026, 12, 1), kw!(6)); // 1 kW above the 5 kW baseline
    let run = |cap| {
        baseline::xofy(
            &day(),
            evening(),
            &history,
            Some(&today),
            XofY {
                x: 5,
                y: 10,
                adjustment: Adjustment::Additive {
                    window: 2,
                    gap: 1,
                    cap,
                },
            },
        )
        .unwrap()
    };
    let uncapped = run(None);
    assert_eq!(uncapped.series().values(), &[kw!(6); 8]);
    let capped = run(Some(w!(500)));
    assert_eq!(capped.series().values(), &[kw!(5.5); 8]);
    let Derivation::XofY { adjustment, .. } = capped.derivation() else {
        panic!()
    };
    assert_eq!(
        adjustment,
        &Some(Applied::Additive(flexibility::Deviation::from_watts(500)))
    );
}

#[test]
fn ratio_adjustment_scales_within_its_cap() {
    let history: Vec<_> = (21..=30).map(|d| flat(date(2026, 11, d), kw!(4))).collect();
    let today = flat(date(2026, 12, 1), kw!(6)); // 50 % above
    let b = baseline::xofy(
        &day(),
        evening(),
        &history,
        Some(&today),
        XofY {
            x: 5,
            y: 10,
            adjustment: Adjustment::Ratio {
                window: 4,
                gap: 1,
                cap_percent: 20,
            },
        },
    )
    .unwrap();
    assert_eq!(b.series().values(), &[kw!(4.8); 8]);
}

#[test]
fn methods_refuse_instead_of_inventing() {
    let history = ten_days();
    let p = |x, y| XofY {
        x,
        y,
        adjustment: Adjustment::None,
    };
    let refuse = |r: Result<_, Error>| match r {
        Err(Error::Method { reason, .. }) => reason,
        other => panic!("expected a refusal, got {other:?}"),
    };
    assert!(
        refuse(baseline::xofy(
            &day(),
            evening(),
            &history[1..],
            None,
            p(5, 10)
        ))
        .contains("got 9")
    );
    assert!(
        refuse(baseline::xofy(&day(), evening(), &history, None, p(11, 10))).contains("x = 11")
    );
    assert!(refuse(baseline::xofy(&day(), evening(), &history, None, p(0, 10))).contains("x = 0"));
    let mut twice = history.clone();
    twice[0] = flat(date(2026, 11, 30), kw!(1));
    assert!(
        refuse(baseline::xofy(&day(), evening(), &twice, None, p(5, 10))).contains("given twice")
    );
    let mut late = history.clone();
    late[0] = flat(date(2026, 12, 2), kw!(1));
    assert!(
        refuse(baseline::xofy(&day(), evening(), &late, None, p(5, 10))).contains("not before")
    );
    let mut short = history.clone();
    short[0] = flat(date(2026, 3, 29), kw!(1));
    assert!(refuse(baseline::xofy(&day(), evening(), &short, None, p(5, 10))).contains("92 ISPs"));
    let adj = XofY {
        x: 5,
        y: 10,
        adjustment: Adjustment::Additive {
            window: 2,
            gap: 1,
            cap: None,
        },
    };
    assert!(refuse(baseline::xofy(&day(), evening(), &history, None, adj)).contains("same_day"));
    let negative = XofY {
        x: 5,
        y: 10,
        adjustment: Adjustment::Additive {
            window: 2,
            gap: 1,
            cap: Some(w!(-1)),
        },
    };
    let today = Series::filled(day(), kw!(1));
    assert!(
        refuse(baseline::xofy(
            &day(),
            evening(),
            &history,
            Some(&today),
            negative
        ))
        .contains("must not be negative")
    );
    let measured = Series::filled(day(), kw!(1));
    let early = win(0, 30, 1, 0);
    assert!(
        refuse(baseline::mbma(&measured, early, Mbma { n: 4, gap: 1 })).contains("starts too late")
    );
    assert!(
        refuse(baseline::mbma(&measured, evening(), Mbma { n: 0, gap: 1 }))
            .contains("at least one")
    );
}

#[test]
fn an_adjusted_xofy_rounds_as_its_card_says() {
    // The mean of 1 W and 2 W is 2 W; times 3/2 it is 3 W. Rounding only at the end would give
    // 2.25 W, so 2 W.
    let history = [(29, w!(1)), (30, w!(2))].map(|(d, p)| flat(date(2026, 11, d), p));
    let mut watts = vec![w!(2); 96];
    watts[67] = w!(3);
    let b = baseline::xofy(
        &day(),
        evening(),
        &history,
        Some(&Series::new(day(), watts).unwrap()),
        XofY {
            x: 2,
            y: 2,
            adjustment: Adjustment::Ratio {
                window: 1,
                gap: 0,
                cap_percent: 100,
            },
        },
    )
    .unwrap();
    assert_eq!(b.series().values(), [w!(3); 8]);
    assert!(MethodId::XofY1.card().rounding.contains("twice"));
}

#[test]
fn every_card_is_complete_and_ids_round_trip() {
    for card in baseline::cards() {
        assert!(!card.summary.is_empty() && !card.formula.is_empty() && !card.fits.is_empty());
        assert!(
            !card.parameters.is_empty() && !card.gaming.is_empty() && !card.rounding.is_empty()
        );
        assert_eq!(card.id.card(), card);
        assert_eq!(card.id.to_string().parse::<MethodId>().unwrap(), card.id);
    }
    assert_eq!(baseline::cards().len(), MethodId::ALL.len());
    assert_eq!("xofy@1".parse::<MethodId>().unwrap(), MethodId::XofY1);
    assert!(matches!(
        "xofy@9".parse::<MethodId>(),
        Err(Error::ParseMethod { .. })
    ));
}
