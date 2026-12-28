+++
title = "Python"
description = "pip install flexibility: exact limits, baselines and settlements in Python, with pandas and Polars frames out and OpenADR 3, S2 and UFTP messages in."
weight = 15

[extra]
seo_title = "Demand response baselines and settlement in Python"
group = "Start"
+++

The Python package `flexibility` is the crate behind a typed Python module: the same whole
watts, the same messages, the same canonical text and the same digests. It is for analysts and
regulators in notebooks, and for aggregators and grid operators whose tooling is Python.

```sh
pip install flexibility            # no dependencies
pip install "flexibility[pandas]"  # or [polars], [numpy]: frames out
```

Wheels cover Linux (glibc and musl), macOS and Windows on x86-64 and ARM, every CPython from
3.11 through the stable ABI, plus free-threaded 3.14t and 3.15t on selected platforms.

## Values

`Power`, `Deviation` and `Energy` hold whole watts and watt-seconds, with
[one sign](@/docs/units-and-sign.md): consumption positive, feed-in negative. Build them from
unit text, from whole watts, or with `w`, `kw`, `mw`, `wh`, `kwh`, `mwh`.

```python
import flexibility as fx
from decimal import Decimal

assert fx.kw(4.2) == fx.Power("4.2 kW") == fx.Power(4200) == fx.kw(Decimal("4.2"))
assert fx.kw(4.2).watts == 4200
assert fx.kwh(30).watt_seconds == 108_000_000
assert fx.Power.feed_in("3 kW") == fx.kw(-3)
assert f"{fx.kw(4.2):#}" == "4200 W"
assert fx.kw(4.2).energy(isp_minutes=15) == fx.kwh(1.05)
```

A float is read through the text Python prints for it, so `kw(4.2)` is 4200 W as written. What
is not a whole watt is refused, never rounded: `kw(4.0001)` and `Power.average` with
`rounding="exact"` and a remainder raise `flexibility.Error`. A bare float is a `TypeError`, as
are `True` and a `Decimal` given as watts.

```python
try:
    fx.kw(4.0001)
except fx.Error as refused:
    assert refused.kind == "parse_power"
    assert str(refused) == "power `4.0001 kW`: not a whole number of watts"
```

## Grids and time

A [grid](@/docs/time-and-isps.md) is a run of ISPs in a time zone. Instants are aware
`datetime`s or ISO text with an offset; local clock times and dates are `time`/`date` or ISO
text. Zones are IANA names, `ZoneInfo` or a fixed `timezone`. Nothing has a default: the ISP
length and the zone are named.

```python
day = fx.Grid.day("2026-12-01", "Europe/Berlin", isp_minutes=15)
assert len(day) == 96
assert len(fx.Grid.day("2026-03-29", "Europe/Berlin", isp_minutes=15)) == 92  # spring forward

evening = day.window("17:00", "19:00")
assert day.isps(evening) == range(69, 77)
assert str(day.label(69)) == "ISP 69 (17:00–17:15 +01:00)"
assert day.local("17:00").isoformat() == "2026-12-01T17:00:00+01:00"
```

A `PowerSeries` or `DeviationSeries` is one value per ISP. It takes a list of values, unit text
or whole watts, a numpy `int64` array, or a pandas or Polars series; `get(isp)` reads by ISP
number, `[i]` by position.

```python
measured = fx.PowerSeries(
    day, ["4.5 kW" if isp in range(69, 77) else "7 kW" for isp in day.numbers]
)
assert measured.get(69) == fx.kw(4.5)
assert measured.over(evening).grid.first == 69
assert measured.energy() == fx.kwh(163)
```

## Limits and envelopes

[Limits](@/docs/limits-and-envelopes.md) combine strictly into an envelope; every bound names
who set it, and a guarantee refuses any cap below it.

```python
noon = day.local("12:00")
dso = fx.Provenance("dso.example", "order-42", noon)
rule = fx.Provenance("bnetza", "§ 14a minimum", day.start)

envelope = (
    fx.Envelope.unbounded(day)
    .guarantee(fx.Guarantee.consumption(day.span, fx.kw(4.2), rule))
    .apply(fx.Limit.consumption_cap(evening, fx.kw(4.2), dso))
)
plan = fx.Schedule(
    fx.PowerSeries.filled(day, "7.4 kW"), fx.Provenance("agr.example", "plan-7", noon)
)

violations = plan.check(envelope)
assert [v.isp for v in violations] == list(range(69, 77))
assert violations[0].source == dso
assert str(envelope.headroom(plan)[69].up) == "-3.2 kW"

try:
    envelope.apply(fx.Limit.consumption_cap(evening, fx.kw(3), dso))
except fx.Error as refused:
    assert refused.kind == "guarantee_breached"
```

`envelope.explain(isp)` says why an ISP allows what it allows; `records()`, `to_pandas()` and
`to_polars()` give one row per ISP with `min_w`, `max_w` and who set each.

`Limit.check` tells whether measured power kept a limit, judged on the ISPs
[wholly inside its window](@/docs/limits-and-envelopes.md#was-the-limit-kept):

```python
cap = fx.Limit.consumption_cap(evening, fx.kw(4.2), dso)
adherence = cap.check(measured)
assert adherence.judged == range(69, 77)
assert not adherence.kept  # 4.5 kW in each
```

## Storage and pools

An `EnergyEnvelope` puts [storage](@/docs/storage-and-pools.md) behind a power envelope. A
car that must hold 30 kWh by 07:00 on an 11 kW charger:

```python
from flexibility import pool

night = day.slice(1, 28)
charger = fx.Envelope.unbounded(night).apply(
    fx.Limit.band(
        night.span, fx.kw(0), fx.kw(11), fx.Provenance("emob.example", "charger", night.start)
    )
)
car = fx.EnergyEnvelope(charger, fx.kwh(0)).level_at(
    night.local("07:00"),
    fx.Level.at_least(fx.kwh(30)),
    fx.Provenance("emob.example", "anna", night.start),
)
report = car.check(fx.Schedule(fx.PowerSeries.filled(night, "4 kW"), dso))
assert not report.fits
assert str(report.level[0].level) == "28 kWh"
```

`pool.aggregate` sums devices into one envelope and says whether it is exact.
`pool.find_split` returns one plan per device if they can follow a pool plan together, else the
`Obstacle` that rules it out; `pool.check_split` checks a split of your own.

```python
from flexibility import pool

two_cars = [car, car]
flat = fx.Schedule(fx.PowerSeries.filled(night, "9 kW"), dso)
assert len(pool.find_split(flat, two_cars)) == 2
flat = fx.Schedule(fx.PowerSeries.filled(night, "8 kW"), dso)
why = pool.find_split(flat, two_cars)
assert str(why) == "ISPs 1–28: the plan takes 56 kWh, the devices at least 60 kWh"
```

## Baselines

Every [method](@/docs/baselines.md) is named with its version and takes every parameter by
keyword; none has a default. Each has a card.

```python
from flexibility import baseline

base = baseline.mbma(measured, evening, n=4, gap=1)
assert base.method == "mbma@1"
assert base.derivation.isps == range(64, 68)
assert set(baseline.METHODS) == {"dprognosis@1", "schedule@1", "mbma@1", "xofy@1"}
assert "adjustment" in baseline.card("xofy@1").parameters
```

`xofy` takes the comparable days and an explicit adjustment: `Adjustment.none()`,
`Adjustment.additive(window=, gap=, cap=)` or `Adjustment.ratio(window=, gap=, cap_percent=)`.

## Settlement and receipts

[Settle](@/docs/settlement.md) an order, send the canonical text, and let the other party
[verify it](@/docs/verifying-a-settlement.md).

```python
import hashlib

actual = measured.over(evening)
ordered = fx.DeviationSeries.filled(actual.grid, "-3 kW")
settlement = fx.settle(base, actual, ordered, measured_at=fx.MeasurementPoint.CONNECTION_POINT)
assert str(settlement.lines[0].deficiency) == "500 W"

receipt = settlement.canonical()
theirs = fx.Settlement.from_canonical(
    receipt.encode(), "Europe/Berlin"
)  # str or bytes, as received
assert str(theirs.digest()) == "sha256:" + hashlib.sha256(receipt.encode()).hexdigest()
assert settlement.diff(theirs) is None
checks = theirs.check_inputs(baseline=base, expected=settlement.digest())
assert all(checks.values())
```

The text is read exactly as received: bytes that are not UTF-8, a byte-order mark, added
whitespace outside strings or inconsistent arithmetic are refused with `kind == "receipt"` and the
`path` of the first field that breaks the rule. `diff` names the first ISP and field two settlements disagree on.

Without a local baseline or an expected digest, those entries are `None`.
The actual and ordered checks rebuild the series from the receipt rows.
For full replay, compute the baseline, readings and order from independent local data.
The [offline CLI](@/docs/audit.md) does this from a case file.

`settlement.rebound(baseline, actual, measured_at=…)` measures what came back after the order;
`accuracy.score` scores a method on non-event days (bias, RMSE, RRMSE).

## Frames

`to_numpy()`, `to_pandas()` and `to_polars()` give whole watts as `int64`, indexed or keyed by
each ISP's start in the grid's zone. pandas, Polars and numpy are imported when you ask for a
frame, never before.

```python
frame = settlement.to_pandas()
assert list(frame.columns) == [
    "isp",
    "baseline_w",
    "actual_w",
    "ordered_w",
    "deviation_w",
    "delivered_w",
    "deficiency_w",
]
assert str(frame.index.tz) == "Europe/Berlin"
```

## Protocols

[OpenADR 3 and S2](@/docs/s2-and-openadr.md) documents go in as JSON text, bytes or a mapping
and come out as JSON text, through the protocol crates' own types.

```python
from flexibility import openadr, s2

vtn = fx.Provenance("vtn.example", "noon-cap", day.start)
caps = openadr.limits(
    {
        "id": "noon-cap",
        "programID": "solar-peak",
        "createdDateTime": "2026-12-01T06:00:00Z",
        "modificationDateTime": "2026-12-01T06:00:00Z",
        "payloadDescriptors": [{"payloadType": "EXPORT_CAPACITY_LIMIT", "units": "KW"}],
        "intervalPeriod": {"start": "2026-12-01T10:30:00Z", "duration": "PT1H"},
        "intervals": [{"id": 0, "payloads": [{"type": "EXPORT_CAPACITY_LIMIT", "values": [4]}]}],
    },
    window=day.span,
    received=day.start,
    provenance=vtn,
)
# The array: 0 to 10 kW of feed-in. S2 bounds both sides, so the range comes first.
array = fx.Limit.band(
    day.span, fx.kw(-10), fx.w(0), fx.Provenance("site.example", "pv-10kWp", day.start)
)
pv = fx.Envelope.unbounded(day).apply_all([array, *caps])
assert str(pv.bounds(48)) == "-4 kW to 0 W"
to_inverter = s2.power_envelope(pv, id="pe-noon", quantity="ELECTRIC.POWER.3_PHASE_SYMMETRIC")
```

`openadr.event` writes limits as an event, `openadr.usage` reads a usage report as power per
ISP, `s2.limits` reads a PEBC instruction and `s2.schedule` a PPBC power sequence. EEBUS,
CSIP-AUS, IEC 104 and CLS.EEDI are in the Rust crate.

[UFTP 3.1](@/docs/uftp.md) messages go in as their XML, `str` or `bytes`, read by the `uftp`
crate's own decoder with its size, depth and schema checks. No signature is checked: pass a
message you took from a verified envelope or your own archive. A DSO settles the order it sent:

```python
from flexibility import uftp

order = """<?xml version="1.0" encoding="UTF-8"?>
<FlexOrder Version="3.1.0" SenderDomain="dso.example" RecipientDomain="agr.example"
  TimeStamp="2026-11-30T12:00:00Z" MessageID="05050505-0505-0505-0505-050505050505"
  ConversationID="05050505-0505-0505-0505-050505050505" ISP-Duration="PT15M"
  TimeZone="Europe/Amsterdam" Period="2026-12-01" CongestionPoint="ean.871685900012636543"
  Unsolicited="true" Price="95.00" Currency="EUR" OrderReference="ORD-1" ActivationFactor="0.50">
  <ISP Power="-300000" Start="69" Duration="8"/>
</FlexOrder>"""
ordered = uftp.ordered(order, rounding="exact")  # Power × ActivationFactor
assert ordered.watts == [-150_000] * 8
event = ordered.grid  # ISPs 69–76 of 2026-12-01 in Amsterdam

prognosis = fx.Schedule(
    fx.PowerSeries.filled(event, "400 kW"),
    fx.Provenance("agr.example", "d-prognosis", "2026-11-30T12:00:00Z"),
)
metered = fx.PowerSeries(event, [f"{k} kW" for k in (250, 250, 260, 280, 300, 320, 350, 400)])
ours = fx.settle(
    baseline.dprognosis(prognosis, event.span),
    metered,
    ordered,
    measured_at=fx.MeasurementPoint.CONNECTION_POINT,
)
assert str(ours.lines[4].deficiency) == "50 kW"
```

`uftp.compare(received, ours, order="ORD-1", sign="as_ordered")` then lists every field of the
aggregator's FlexSettlement that differs from `ours`, and `uftp.check(received, sign=…)` checks
each item against its own numbers, without a settlement of yours. `uftp.request` reads a
FlexRequest as a `DeviationEnvelope`, and `uftp.offer(message, option="A")` an offer option as
`(grid, deviations)`, which `request.check` takes as it is. The sign is named: `magnitude` or
`as_ordered`, as the contract says.

## Errors

Every refusal is `flexibility.Error`, a `ValueError`, with the crate's message and:

| Attribute | Holds |
|---|---|
| `kind` | the rule, such as `inexact`, `series_length`, `guarantee_breached`, `receipt` |
| `hint` | the remedy, where the crate knows one; else `None` |
| `path` | for a receipt, where in the text, such as `lines[0].deficiency` |

A value of the wrong type is a `TypeError`. Text the caller or a counterparty sent is quoted
with control characters escaped.

## Threads, pickling, typing

Every object is immutable. Values, grids, windows, limits, series and settlements are hashable
where they are values, compare by value and pickle; a settlement pickles as its canonical text.
The module runs without the GIL on free-threaded Python, and baselines, settlements, pools and
receipt checks release it on the standard build. The package ships type stubs checked against
the module; `mypy --strict` sees every signature.
