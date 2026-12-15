//! Recompute the published synthetic examples using the Rust API directly.
//! This fixture adapter is only for the fixed, approved quarter-hour corpus.
use flexibility::baseline::{self, Adjustment, Mbma, XofY};
use flexibility::jiff::tz::TimeZone;
use flexibility::*;
use serde_json::Value;

fn number(v: &Value) -> u32 {
    u32::try_from(v.as_u64().unwrap()).unwrap()
}

fn adjustment(a: &Value) -> Adjustment {
    if a == "none" {
        Adjustment::None
    } else {
        let window = number(&a["window"]);
        let gap = number(&a["gap"]);
        match a["kind"].as_str().unwrap() {
            "additive" => Adjustment::Additive {
                window,
                gap,
                cap: a["cap"].as_i64().map(Power::from_watts),
            },
            "ratio" => Adjustment::Ratio {
                window,
                gap,
                cap_percent: number(&a["cap_percent"]),
            },
            other => panic!("unknown adjustment {other}"),
        }
    }
}

fn run(c: &Value) -> Result<(Baseline, Settlement), Error> {
    let g = &c["grid"];
    assert_eq!(g["isp"], "PT15M");
    assert_eq!(g["first"], 1);
    let zone = TimeZone::get(c["zone"].as_str().unwrap()).unwrap();
    let make_grid = |start: &Value| {
        Grid::new(
            start.as_str().unwrap().parse().unwrap(),
            IspDuration::FIFTEEN_MINUTES,
            number(&g["count"]),
            zone.clone(),
        )
    };
    let grid = make_grid(&g["start"])?;
    let powers = |grid: Grid, watts: &Value| {
        Series::new(
            grid,
            watts
                .as_array()
                .unwrap()
                .iter()
                .map(|w| Power::from_watts(w.as_i64().unwrap()))
                .collect(),
        )
    };
    let measured = powers(grid.clone(), &c["measured"])?;
    let orders = c["ordered"].as_array().unwrap();
    let first = number(&c["first"]);
    let actual = measured.slice(first..=first + u32::try_from(orders.len()).unwrap() - 1)?;
    let ordered = Series::new(
        actual.grid().clone(),
        orders
            .iter()
            .map(|o| Deviation::from_watts(o.as_i64().unwrap()))
            .collect(),
    )?;
    let event = Window::new(actual.grid().start(), actual.grid().end())?;
    let base = match c["method"].as_str().unwrap() {
        "mbma@1" => baseline::mbma(
            &measured,
            event,
            Mbma {
                n: number(&c["n"]),
                gap: number(&c["gap"]),
            },
        )?,
        "schedule@1" | "dprognosis@1" => {
            let p = &c["provenance"];
            let who = Provenance::new(
                p["issuer"].as_str().unwrap(),
                p["reference"].as_str().unwrap(),
                p["issued_at"].as_str().unwrap().parse().unwrap(),
            );
            let plan = Schedule::new(powers(grid, &c["schedule"])?, who);
            if c["method"] == "schedule@1" {
                baseline::schedule(&plan, event)?
            } else {
                baseline::dprognosis(&plan, event)?
            }
        }
        "xofy@1" => {
            let days = c["history"]
                .as_array()
                .unwrap()
                .iter()
                .map(|h| powers(make_grid(&h["start"])?, &h["watts"]))
                .collect::<Result<Vec<_>, Error>>()?;
            baseline::xofy(
                &grid,
                event,
                &days,
                Some(&measured),
                XofY {
                    x: number(&c["x"]),
                    y: number(&c["y"]),
                    adjustment: adjustment(&c["adjustment"]),
                },
            )?
        }
        other => panic!("unknown method {other}"),
    };
    let point = if c["point"] == "connection-point" {
        MeasurementPoint::ConnectionPoint
    } else {
        MeasurementPoint::device(c["point"]["device"].as_str().unwrap())?
    };
    let result = settle(&base, &actual, &ordered, point)?;
    Ok((base, result))
}

#[test]
fn every_vector_matches() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("vectors");
    let raw = include_bytes!("../vectors/manifest.json");
    assert_eq!(
        Digest::of(raw).to_string(),
        include_str!("../tools/vectors.sha256").trim()
    );
    let manifest: Value = serde_json::from_slice(raw).unwrap();
    for (name, entry) in manifest.as_object().unwrap() {
        let input = std::fs::read(root.join(format!("{name}.json"))).unwrap();
        assert_eq!(entry["input"], Digest::of(&input).to_string());
        let answer = run(&serde_json::from_slice(&input).unwrap());
        if let Some(rule) = entry["refusal"]["rule"].as_str() {
            assert!(
                matches!(
                    (rule, answer),
                    ("method", Err(Error::Method { .. }))
                        | ("integer-range", Err(Error::Unrepresentable { .. }))
                ),
                "{name}"
            );
            continue;
        }
        let (base, receipt) = answer.unwrap();
        for (field, actual) in [
            ("baseline", base.canonical()),
            ("receipt", receipt.canonical()),
        ] {
            let expected = std::fs::read(root.join(format!("{name}.{field}.json"))).unwrap();
            assert_eq!(actual.as_bytes(), expected, "{name} {field}");
            assert_eq!(entry[field], Digest::of(&expected).to_string());
        }
        let checks = receipt
            .check_inputs(Some(&base), Some(receipt.digest()))
            .unwrap();
        assert!(
            checks.actual
                && checks.ordered
                && checks.baseline == Some(true)
                && checks.receipt == Some(true)
        );
    }
}
