"""mypy --strict on the public API as a user writes it, with negative controls: each
`type: ignore` must stay needed (strict fails on an unused one), so a signature that
degenerates to Any is caught."""

from __future__ import annotations

import datetime as dt

import flexibility as fx
from flexibility import accuracy, baseline, openadr, pool, s2, uftp


def evening_check(day: fx.Grid, plan_watts: list[int]) -> list[fx.Violation]:
    evening: fx.Window = day.window("17:00", "19:00")
    dso = fx.Provenance("dso.example", "order-42", day.local("12:00"))
    envelope: fx.Envelope = fx.Envelope.unbounded(day).apply(
        fx.Limit.consumption_cap(evening, fx.kw(4.2), dso)
    )
    plan = fx.Schedule(fx.PowerSeries(day, plan_watts), dso)
    room: dict[int, fx.Headroom] = envelope.headroom(plan)
    up: fx.Deviation | None = room[69].up
    why: fx.Explanation | None = envelope.explain(69)
    _ = (up, why)

    fx.Grid.day("2026-12-01", "Europe/Berlin")  # type: ignore[call-arg]
    fx.Power(4.2)  # type: ignore[arg-type]
    fx.Band(fx.Deviation(-1), fx.Deviation(1))  # type: ignore[call-arg]
    fx.Band(fx.Deviation(-1), fx.Deviation(1), disposition="asked")  # type: ignore[arg-type]
    fx.kw(1) + 1  # type: ignore[operator]
    return plan.check(envelope)


def settle(measured: fx.PowerSeries, event: fx.Window) -> tuple[fx.Digest, fx.Energy]:
    base: baseline.Baseline = baseline.mbma(measured, event, n=4, gap=1)
    actual = measured.over(event)
    ordered = fx.DeviationSeries.filled(actual.grid, "-3 kW")
    s = fx.settle(base, actual, ordered, measured_at=fx.MeasurementPoint.CONNECTION_POINT)
    back: fx.Settlement = fx.Settlement.from_canonical(s.canonical().encode(), "Europe/Berlin")
    difference: fx.Difference | None = s.diff(back)
    score: fx.accuracy.Accuracy = accuracy.score([(base.series, actual)])
    days: list[dt.date] = base.derivation.days
    _ = (difference, score, days)

    baseline.mbma(measured, event, n=4)  # type: ignore[call-arg]
    fx.settle(base, actual, ordered)  # type: ignore[call-arg]
    fx.Power.average(fx.kwh(1), isp_minutes=15, rounding="nearest")  # type: ignore[arg-type]
    return s.digest(), s.deficiency


def documents(envelope: fx.Envelope, grid: fx.Grid) -> str:
    cem = fx.Provenance("ems.example", "x", grid.start)
    limits: list[fx.Limit] = s2.limits("{}", quantity="ELECTRIC.POWER.L1", provenance=cem)
    caps = openadr.limits({}, window=grid.span, received=grid.start, provenance=cem)
    split: pool.SplitReport = pool.check_split(fx.Schedule(fx.PowerSeries.filled(grid, 0), cem), [])
    _ = (limits, caps, split)
    s2.limits(42, quantity="ELECTRIC.POWER.L1", provenance=cem)  # type: ignore[arg-type]
    return s2.power_envelope(envelope, id="pe-1", quantity="ELECTRIC.POWER.L1")


def protocol_uftp(received: bytes, ours: fx.Settlement) -> list[uftp.Discrepancy]:
    request: fx.DeviationEnvelope = uftp.request(received)
    misfits: list[fx.Misfit] = request.check(uftp.offer(received, option="A"))
    ordered: fx.DeviationSeries = uftp.ordered(received, rounding="exact")
    by_order: dict[str | None, list[uftp.Discrepancy]] = uftp.check(received, sign="magnitude")
    _ = (misfits, ordered, by_order)
    uftp.check(received, sign="abs")  # type: ignore[arg-type]
    uftp.request(42)  # type: ignore[arg-type]
    uftp.ordered(received)  # type: ignore[call-arg]
    return uftp.compare(received, ours, order="ORD-1", sign="as_ordered")
