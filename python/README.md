# flexibility

[![PyPI](https://img.shields.io/pypi/v/flexibility)](https://pypi.org/project/flexibility/)
[![Python 3.11+](https://img.shields.io/pypi/pyversions/flexibility)](https://pypi.org/project/flexibility/)
[![Documentation](https://img.shields.io/badge/docs-hupe1980.github.io%2Fflexibility-0f6f5c)](https://hupe1980.github.io/flexibility/docs/python/)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](https://github.com/hupe1980/flexibility#licence)

**flexibility** checks grid limits, calculates demand response baselines and
settles delivered flexibility in whole watts and watt-seconds. Rust and Python
produce identical JSON receipts. Compare two receipts to find the first difference,
or replay a settlement offline with your own inputs.

```sh
pip install flexibility            # no dependencies
pip install "flexibility[pandas]"  # or [polars], [numpy]: frames out
```

Wheels for Linux (glibc and musl), macOS and Windows, x86-64 and ARM, every CPython from 3.11,
and free-threaded 3.14t and 3.15t on selected platforms.

## Audit a receipt offline

Use the CLI included in the Python package. Run these examples from a [repository checkout](https://github.com/hupe1980/flexibility/tree/v0.12.0).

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

A grid operator caps a site's consumption at 4.2 kW from 17:00 to 19:00. An aggregator plans
7.4 kW all day. Every refusal names who set the bound.

```python
import flexibility as fx

day = fx.Grid.day("2026-12-01", "Europe/Berlin", isp_minutes=15)  # 96 quarter hours
evening = day.window("17:00", "19:00")
dso = fx.Provenance("dso.example", "order-42", day.local("12:00"))

envelope = fx.Envelope.unbounded(day).apply(fx.Limit.consumption_cap(evening, fx.kw(4.2), dso))
agr = fx.Provenance("agr.example", "plan-7", day.local("12:00"))
plan = fx.Schedule(fx.PowerSeries.filled(day, "7.4 kW"), agr)

violations = plan.check(envelope)
assert len(violations) == 8
assert str(violations[0]) == (
    "ISP 69 (17:00–17:15 +01:00): 7.4 kW above max 4.2 kW set by dso.example order-42"
)
assert envelope.explain(69).max_source == dso
```

## Settle an order

The DSO ordered 3 kW less. The site normally draws 7 kW and drew 4.5 kW during the order. The
baseline method is named, with every parameter: there are no defaults.

```python
from flexibility import baseline

measured = fx.PowerSeries(day, ["4.5 kW" if 69 <= isp <= 76 else "7 kW" for isp in day.numbers])
actual = measured.over(evening)
settlement = fx.settle(
    baseline.mbma(measured, evening, n=4, gap=1),
    actual,
    fx.DeviationSeries.filled(actual.grid, "-3 kW"),
    measured_at=fx.MeasurementPoint.CONNECTION_POINT,
)
assert str(settlement.lines[0]) == (
    "ISP 69 (17:00–17:15 +01:00): baseline 7 kW, actual 4.5 kW, ordered -3 kW, "
    "delivered -2.5 kW, deficiency 500 W"
)
assert (str(settlement.delivered), str(settlement.deficiency)) == ("-5 kWh", "1 kWh")

receipt = settlement.canonical()  # what the other party receives
digest = settlement.digest()  # sha256: of exactly those bytes
```

## Read what the other side sent, and find where you disagree

The receipt reads back byte for byte; an edited one is refused, naming where.

```python
import hashlib

theirs = fx.Settlement.from_canonical(receipt, "Europe/Berlin")
assert str(theirs.digest()) == "sha256:" + hashlib.sha256(receipt.encode()).hexdigest()
assert settlement.diff(theirs) is None

try:
    edited = receipt.replace('"deficiency":500', '"deficiency":0', 1)
    fx.Settlement.from_canonical(edited, "Europe/Berlin")
except fx.Error as refused:
    assert refused.kind == "receipt"
    assert refused.path == "lines[0].deficiency"
```

## Frames out

`to_pandas()`, `to_polars()` and `to_numpy()` give whole watts, indexed by each ISP's start in
the grid's zone. Series come in from lists, unit text, numpy arrays, pandas or Polars series.

```python
frame = settlement.to_pandas()  # isp, baseline_w, actual_w, ordered_w, delivered_w, …
assert list(frame["deficiency_w"]) == [500] * 8
```

## The rules

- **Exact.** `Power`, `Deviation` and `Energy` are whole watts and watt-seconds. `kw(4.2)` is
  4200 W, read from the float's text as written; `kw(4.0001)` is refused, not rounded.
  `Power(4.2)` is a `TypeError`: a bare number is whole watts.
- **One sign.** Consumption is positive, feed-in negative, everywhere.
- **No defaults.** `isp_minutes`, the zone, a method's parameters, `measured_at` and every
  rounding are named at the call.
- **Aware time.** Instants are aware `datetime`s or ISO text with an offset; a naive one is a
  `TypeError`. Zones are IANA names, `ZoneInfo` or a fixed `timezone`; DST days have 92 or 100
  quarter hours.
- **Refusals explain themselves.** `flexibility.Error` is a `ValueError` with `kind` (the
  rule), `hint` (the remedy) and, for a receipt, `path`.
- **Immutable and shareable.** Every object is frozen, hashable where it is a value, picklable,
  and safe to share between threads; long computations release the GIL.

## What is where

| Module | Holds |
|---|---|
| `flexibility` | values (`Power`, `Deviation`, `Energy`, `kw`, `kwh`, …), `Grid`, `Window`, series, `Limit`, `Envelope`, `Guarantee`, `Schedule`, `EnergyEnvelope`, `Level`, `Band`, `DeviationEnvelope`, `settle`, `Settlement`, `Digest`, `MeasurementPoint`, `Error` |
| `flexibility.baseline` | `dprognosis`, `schedule`, `mbma`, `xofy`, `Adjustment`, `cards()`, `card(id)` |
| `flexibility.pool` | `aggregate`, `find_split`, `check_split` |
| `flexibility.accuracy` | `score`: bias, RMSE, RRMSE of a method on non-event days |
| `flexibility.openadr` | OpenADR 3 events to limits and back, usage reports to power |
| `flexibility.s2` | S2 PEBC instructions to limits, envelopes to S2, PPBC sequences to schedules |
| `flexibility.uftp` | UFTP 3.1 XML: a FlexRequest as an envelope, offer options, the ordered deviation, and a FlexSettlement checked or compared with yours |

OpenADR and S2 documents go in as JSON text, bytes or a mapping and come out as JSON text; UFTP
messages go in as XML, decoded by the `uftp` crate without a signature check. EEBUS, CSIP-AUS,
IEC 104 and CLS.EEDI are in the Rust crate.

**[Python guide](https://hupe1980.github.io/flexibility/docs/python/)** ·
[Documentation](https://hupe1980.github.io/flexibility/) ·
[Changelog](https://github.com/hupe1980/flexibility/blob/main/CHANGELOG.md)

## Citation

For research, cite [flexibility](https://github.com/hupe1980/flexibility/blob/main/CITATION.cff)
and record the exact version or commit, baseline method ID and parameters used.

## Licence

MIT or Apache-2.0, at your option.
