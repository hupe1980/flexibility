# flexibility

[![CI](https://github.com/hupe1980/flexibility/actions/workflows/ci.yml/badge.svg)](https://github.com/hupe1980/flexibility/actions/workflows/ci.yml)
[![Documentation](https://img.shields.io/badge/docs-hupe1980.github.io%2Fflexibility-0f6f5c)](https://hupe1980.github.io/flexibility/)
[![PyPI](https://img.shields.io/pypi/v/flexibility)](https://pypi.org/project/flexibility/)
[![MSRV 1.88](https://img.shields.io/badge/MSRV-1.88-informational)](https://github.com/hupe1980/flexibility/blob/main/Cargo.toml)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](#licence)

**flexibility** checks grid limits, calculates demand response baselines and
settles delivered flexibility in whole watts and watt-seconds. Rust and Python
produce identical JSON receipts. Compare two receipts to find the first difference,
or replay a settlement offline with your own inputs.

[Getting started](https://hupe1980.github.io/flexibility/docs/getting-started/) ·
[Python guide](https://hupe1980.github.io/flexibility/docs/python/) ·
[Rust API](https://docs.rs/flexibility) · [Changelog](https://github.com/hupe1980/flexibility/blob/main/CHANGELOG.md)

## Install

```sh
cargo add flexibility
# with converters, for example:
cargo add flexibility --features uftp,eebus,s2,openadr,csip,iec104,cls,metering
```

Rust 1.88 or later, for every feature. The default build depends on [`jiff`](https://docs.rs/jiff)
(time, with the zone database bundled) and `sha2`.

### Python

```sh
pip install flexibility            # wheels for Linux, macOS, Windows; CPython 3.11+
pip install "flexibility[pandas]"  # or [polars], [numpy]
```

Python supports UFTP XML and OpenADR 3 and S2 JSON. The remaining converters
are available in Rust.

```python
import flexibility as fx
from flexibility import baseline

day = fx.Grid.day("2026-12-01", "Europe/Berlin", isp_minutes=15)
evening = day.window("17:00", "19:00")
measured = fx.PowerSeries(
    day, ["4.5 kW" if isp in range(69, 77) else "7 kW" for isp in day.numbers]
)
actual = measured.over(evening)
settlement = fx.settle(
    baseline.mbma(measured, evening, n=4, gap=1),
    actual,
    fx.DeviationSeries.filled(actual.grid, "-3 kW"),
    measured_at=fx.MeasurementPoint.CONNECTION_POINT,
)
assert str(settlement.digest()) == (
    "sha256:e8e9e0a9f0809e6998ea12a4ef314d8761c1e85478a958f1c51ef7cab1320574"
)
```

## Audit a receipt offline

Use the CLI included in the Python package. Run these examples from a [repository checkout](https://github.com/hupe1980/flexibility/tree/v0.11.0).

```sh
flexibility inspect vectors/evening.receipt.json
flexibility replay vectors/evening.receipt.json --case vectors/evening.json --json
flexibility compare vectors/ours.receipt.json vectors/theirs.receipt.json --zone Europe/Berlin
```

The final command deliberately exits with 1, identifying 4500 W versus 4400 W at ISP 71.
Inspection checks the arithmetic and the actual and ordered series digests.
Replay recalculates the baseline and settlement from local evidence.
See the [audit guide](https://hupe1980.github.io/flexibility/docs/audit/) and
[replay cases](https://github.com/hupe1980/flexibility/tree/main/vectors).

From a checkout, run `python3 tools/check_vectors.py --reference-only` to
reproduce all ten positive cases across four methods without installing flexibility.
Use Python 3.11+ with IANA time zone data. Run `just vectors` after `just python`
to check the engine and both refusal cases too.

## A cap, a plan, and who set the limit

```rust
use flexibility::jiff::{civil::{date, time}, tz::TimeZone};
use flexibility::*;

let berlin = TimeZone::get("Europe/Berlin")?;
let grid = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?;
let noon = grid.local(time(12, 0, 0, 0))?;

// The grid operator caps consumption at 4.2 kW from 17:00 to 19:00, local time.
let evening = grid.window(time(17, 0, 0, 0), time(19, 0, 0, 0))?;
let dso = Provenance::new("dso.example", "order-42", noon);
let envelope = Envelope::unbounded(grid.clone()).apply(&Limit::consumption_cap(evening, kw!(4.2), dso))?;

// A car planned at 7.4 kW all evening breaks it in ISPs 69 to 76, and says who set the cap.
let plan = Schedule::new(Series::filled(grid, kw!(7.4)), Provenance::new("agr.example", "plan-7", noon));
let violations = plan.check(&envelope)?;
assert_eq!(violations.len(), 8);
assert_eq!(
    violations[0].to_string(),
    "ISP 69 (17:00–17:15 +01:00): 7.4 kW above max 4.2 kW set by dso.example order-42"
);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Settle an order

```rust
use flexibility::baseline::{self, Mbma};
use flexibility::jiff::{civil::{date, time}, tz::TimeZone};
use flexibility::*;

let berlin = TimeZone::get("Europe/Berlin")?;
let grid = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?;
let evening = grid.window(time(17, 0, 0, 0), time(19, 0, 0, 0))?;
let measured = Series::new(grid.clone(), (1..=96).map(|isp| if (69..=76).contains(&isp) { kw!(4.5) } else { kw!(7) }).collect())?;

// The DSO ordered 3 kW less; the contract names mbma@1 with n = 4, gap = 1. No defaults.
let base = baseline::mbma(&measured, evening, Mbma { n: 4, gap: 1 })?;
let actual = measured.over(evening)?;
let ordered = Series::filled(actual.grid().clone(), Deviation::from_watts(-3_000));
let settlement = settle(&base, &actual, &ordered, MeasurementPoint::ConnectionPoint)?;

assert_eq!(
    settlement.lines()[0].to_string(),
    "ISP 69 (17:00–17:15 +01:00): baseline 7 kW, actual 4.5 kW, ordered -3 kW, delivered -2.5 kW, deficiency 500 W"
);
// One hash the aggregator compares; `scripts/digest.sh` reproduces it from the canonical text.
println!("{}", settlement.digest());
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Compare two receipts

```rust
# use flexibility::baseline::{self, Mbma};
# use flexibility::jiff::{civil::{date, time}, tz::TimeZone};
# use flexibility::*;
# let berlin = TimeZone::get("Europe/Berlin")?;
# let grid = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?;
# let evening = grid.window(time(17, 0, 0, 0), time(19, 0, 0, 0))?;
# let settle_with = |isp71| -> Result<Settlement, Error> {
#     let m = Series::new(grid.clone(), grid.numbers().map(|i| match i { 71 => isp71, 69..=76 => kw!(4.5), _ => kw!(7) }).collect())?;
#     let actual = m.over(evening)?;
#     let ordered = Series::filled(actual.grid().clone(), Deviation::from_watts(-3_000));
#     settle(&baseline::mbma(&m, evening, Mbma { n: 4, gap: 1 })?, &actual, &ordered, MeasurementPoint::ConnectionPoint)
# };
# let text = settle_with(kw!(4.4))?.canonical();
# let ours = settle_with(kw!(4.5))?;
// The DSO sent `text`, its settlement's canonical JSON. Edited or re-encoded bytes are refused.
let theirs = Settlement::from_canonical(&text, berlin)?;
assert_eq!(theirs.digest(), Digest::of(text.as_bytes()));
assert_eq!(
    ours.diff(&theirs).map(|d| d.to_string()).as_deref(),
    Some("ISP 71 (17:30–17:45 +01:00): actual ours 4.5 kW, theirs 4.4 kW")
);
# Ok::<(), Box<dyn std::error::Error>>(())
```

## Protocols

| Feature | Protocol | What it maps |
|---|---|---|
| `uftp` | UFTP 3.1 (Shapeshifter) | FlexRequest → deviation envelope; offers and orders; the `FlexOrderSettlement` item; checking a received settlement |
| `eebus` | EEBUS LPC, LPP | active power limits both ways; both failsafes as one statement; nominal maximum as connection bounds |
| `s2` | S2 (EN 50491-12-2) | PEBC power envelopes both ways; PPBC power sequences as schedules |
| `openadr` | OpenADR 3 (1.1.0) | import and export capacity limits, both ways; usage reports as power |
| `csip` | CSIP-AUS (IEEE 2030.5) | dynamic operating envelopes at the connection point |
| `iec104` | IEC 60870-5-104 | active-power set points (types 48–50), both ways |
| `cls` | CLS.EEDI | control-box limits and failsafes, both ways; delivery evidence as the caps in force |
| `metering` | German metering rules | the § 14a minimum as a guarantee; Lastgang energy as power |

## Calculation rules

Consumption is positive and feed-in is negative. The Rust core uses integer units
and explicit rounding. It reads no clock, files or network. A versioned method ID
fixes the calculation.

## Examples

Each asserts its own results.

| Command | Shows |
|---|---|
| `cargo run --example evening_cap` | a DSO cap, a connection limit and a § 14a guarantee; `explain` and `headroom` |
| `cargo run --example settle_an_order` | an `mbma@1` baseline, a settlement, one digest, the rebound |
| `cargo run --example verify_a_receipt` | read the other side's settlement and diff it |
| `cargo run --example charge_by_seven` | an EV's departure energy, a pool and a split |
| `cargo run --example offer_from_a_pool` | three batteries: steady headroom, a split that holds, an offer that leaves an ISP out |
| `cargo run --features uftp --example check_a_settlement` | a FlexOrder to a settlement item `uftp` accepts |
| `cargo run --features eebus,metering --example control_box` | a § 14a control box: connection, minimum, LPC limit, both failsafes, Lastgang |
| `cargo run --features cls --example prove_a_limit` | did a heat pump keep its § 14a limits: delivery evidence against one-minute power |
| `cargo run --features openadr,s2 --example curtail_pv` | a VTN's export cap sent to a PV inverter over S2 |

## Status

Pre-1.0: a minor release may break the API; a method id and a canonical receipt never change
meaning. Proven by tests and CI: UFTP 3.1 § 2.6 to the watt, one snapshot per method id,
ten replay cases recomputed by an independent implementation, Rust and Python writing the same
bytes, fuzzed readers, and a threat model per feature. Not proven: certification, field use, and interop with
devices or implementations outside this stack. Evidence for each claim:
[Status](https://hupe1980.github.io/flexibility/docs/status/). Report vulnerabilities privately:
[security policy](SECURITY.md).

## Citation

For research, cite [flexibility](https://github.com/hupe1980/flexibility/blob/main/CITATION.cff)
and record the exact version or commit, baseline method ID and parameters used.

## Licence

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or
[MIT licence](LICENSE-MIT) at your option. Unless you explicitly state otherwise, any
contribution intentionally submitted for inclusion in this work, as defined in the Apache-2.0
licence, shall be dual licensed as above, without any additional terms or conditions.
