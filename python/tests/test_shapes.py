"""User story 1: check a plan against a cap. The crate's `evening_cap` example, ported."""

from __future__ import annotations

import datetime as dt
import pickle
from zoneinfo import ZoneInfo

import pytest

import flexibility as fx


def test_readme_cap(day: fx.Grid, evening: fx.Window, dso: fx.Provenance) -> None:
    envelope = fx.Envelope.unbounded(day).apply(fx.Limit.consumption_cap(evening, fx.kw(4.2), dso))
    plan = fx.Schedule(
        fx.PowerSeries.filled(day, "7.4 kW"),
        fx.Provenance("agr.example", "plan-7", day.local("12:00")),
    )
    violations = plan.check(envelope)
    assert len(violations) == 8
    assert [v.isp for v in violations] == list(range(69, 77))
    assert str(violations[0]) == (
        "ISP 69 (17:00–17:15 +01:00): 7.4 kW above max 4.2 kW set by dso.example order-42"
    )
    first = violations[0]
    assert first.broken == "above_max"
    assert first.bound == fx.kw(4.2)
    assert first.power == fx.kw(7.4)
    assert first.source == dso


def test_evening_cap(day: fx.Grid, evening: fx.Window, dso: fx.Provenance) -> None:
    whole = fx.Window(day.start, day.end)
    rule = fx.Provenance("bnetza", "§ 14a minimum", day.start)
    connection = fx.Provenance("site.example", "connection-11kW", day.start)
    envelope = (
        fx.Envelope.unbounded(day)
        .guarantee(fx.Guarantee.consumption(whole, fx.kw(4.2), rule))
        .apply(fx.Limit.consumption_cap(whole, fx.kw(11), connection))
        .apply(fx.Limit.consumption_cap(evening, fx.kw(4.2), dso))
    )

    with pytest.raises(fx.Error) as refused:
        envelope.apply(fx.Limit.consumption_cap(evening, fx.kw(3), dso))
    assert refused.value.kind == "guarantee_breached"
    assert "bnetza" in str(refused.value) and "dso.example" in str(refused.value)

    why = envelope.explain(69)
    assert why is not None
    assert why.max_source == dso
    assert len(why.shadowed) == 1
    assert envelope.explain(97) is None

    charging = day.window("16:00", "20:00")
    hours = day.isps(charging)
    assert hours == range(65, 81)
    plan = fx.PowerSeries(day, [fx.kw(7.4) if isp in hours else fx.kw(0) for isp in day.numbers])
    schedule = fx.Schedule(
        plan, fx.Provenance("agr.example", "charging-plan-7", day.local("12:00"))
    )
    violations = schedule.check(envelope)
    assert len(violations) == 8
    assert all(v.source == dso and v.bound == fx.kw(4.2) for v in violations)

    room = envelope.headroom(schedule)
    assert str(room[69].up) == "-3.2 kW"
    assert str(room[65].up) == "+3.6 kW"
    assert str(schedule.series.energy()) == "29.6 kWh"


def test_bounds_and_records(day: fx.Grid, evening: fx.Window, dso: fx.Provenance) -> None:
    envelope = fx.Envelope.unbounded(day).apply(fx.Limit.consumption_cap(evening, fx.kw(4.2), dso))
    assert envelope.bounds(69) == fx.Bounds.at_most(fx.kw(4.2))
    assert envelope.bounds(1) == fx.Bounds.UNBOUNDED
    assert envelope.max_source(69) == dso
    assert envelope.min_source(69) is None
    records = envelope.records()
    assert len(records) == 96
    assert records[68]["isp"] == 69


@pytest.mark.parametrize(
    ("date", "count"), [("2026-03-29", 92), ("2026-10-25", 100), ("2026-12-01", 96)]
)
def test_dst_days(date: str, count: int) -> None:
    grid = fx.Grid.day(date, "Europe/Berlin", isp_minutes=15)
    assert grid.count == len(grid) == count
    assert grid.span.end - grid.span.start == dt.timedelta(minutes=15 * count)
    labels = grid.labels()
    assert labels[-1].end == grid.end
    assert grid.end.utcoffset() == grid.start.utcoffset() or count != 96


def test_zone_forms_agree() -> None:
    by_name = fx.Grid.day("2026-12-01", "Europe/Berlin", isp_minutes=15)
    by_info = fx.Grid.day(dt.date(2026, 12, 1), ZoneInfo("Europe/Berlin"), isp_minutes=15)
    assert by_name == by_info
    start = dt.datetime(2026, 12, 1, 0, 0, tzinfo=ZoneInfo("Europe/Berlin"))
    assert fx.Grid(start, 96, isp_minutes=15, zone="Europe/Berlin") == by_name
    assert fx.Grid("2026-11-30T23:00:00Z", 96, isp_minutes=15, zone="Europe/Berlin") == by_name


def test_naive_instant_refused() -> None:
    with pytest.raises(TypeError):
        fx.Grid(dt.datetime(2026, 12, 1), 96, isp_minutes=15, zone="UTC")


def test_isp_minutes_required() -> None:
    with pytest.raises(TypeError):
        fx.Grid.day("2026-12-01", "Europe/Berlin")  # type: ignore[call-arg]


def test_series_inputs_agree(day: fx.Grid) -> None:
    np = pytest.importorskip("numpy")
    pd = pytest.importorskip("pandas")
    pl = pytest.importorskip("polars")
    watts = [1000 * (i % 7) - 3000 for i in range(96)]
    reference = fx.PowerSeries(day, [fx.w(x) for x in watts])
    assert fx.PowerSeries(day, watts) == reference
    assert fx.PowerSeries(day, [f"{x} W" for x in watts]) == reference
    assert fx.PowerSeries(day, np.array(watts, dtype=np.int64)) == reference
    assert fx.PowerSeries(day, pd.Series(watts)) == reference
    assert fx.PowerSeries(day, pl.Series(watts)) == reference
    assert list(reference.to_numpy()) == watts
    frame = reference.to_pandas()
    assert list(frame) == watts
    assert str(frame.index[0].tz) == "Europe/Berlin"
    assert reference.to_polars()["watts"].to_list() == watts


def test_series_length_refused(day: fx.Grid) -> None:
    with pytest.raises(fx.Error) as refused:
        fx.PowerSeries(day, [0] * 95)
    assert refused.value.kind == "series_length"


def test_series_access(day: fx.Grid, evening: fx.Window) -> None:
    series = fx.PowerSeries(day, list(range(96)))
    assert series.get(69) == fx.w(68)
    assert series[0] == fx.w(0)
    assert series[-1] == fx.w(95)
    assert len(series.over(evening)) == 8
    assert series.slice(69, 76) == series.over(evening)
    assert series.over(evening).grid.first == 69
    assert next(iter(series.items())) == (1, fx.w(0))


def test_value_types_pickle(day: fx.Grid, evening: fx.Window, dso: fx.Provenance) -> None:
    values: list[object] = [
        fx.kw(4.2),
        fx.Deviation("-3 kW"),
        fx.kwh(30),
        day,
        day.slice(69, 76),
        evening,
        dso,
        fx.Bounds.at_most(fx.kw(4.2)),
        fx.Limit.consumption_cap(evening, fx.kw(4.2), dso),
        fx.PowerSeries.filled(day, "1 kW"),
        fx.DeviationSeries.filled(day, "-1 kW"),
        fx.Level.at_least(fx.kwh(30)),
        fx.Band(fx.Deviation("-30 kW"), fx.Deviation("-10 kW"), disposition="requested"),
        fx.MeasurementPoint.CONNECTION_POINT,
        fx.MeasurementPoint.device("meter-7"),
        fx.Digest.of(b"x"),
        day.label(69),
    ]
    for value in values:
        assert pickle.loads(pickle.dumps(value)) == value, repr(value)


def test_a_measured_limit_is_judged_on_whole_isps(day: fx.Grid, dso: fx.Provenance) -> None:
    window = day.window("17:05", "17:50")
    assert day.isps(window) == range(69, 73)
    assert day.isps_within(window) == range(70, 72)
    cap = fx.Limit.consumption_cap(window, fx.kw(4.2), dso)
    adherence = cap.check(fx.PowerSeries.filled(day, "9 kW"))
    assert adherence.judged == range(70, 72)
    assert not adherence.kept
    assert [v.isp for v in adherence.violations] == [70, 71]
    assert adherence.violations[0].power == fx.kw(9)
    assert cap.check(fx.PowerSeries.filled(day, "4.2 kW")).kept
    with pytest.raises(fx.Error):
        fx.Limit.consumption_cap(day.window("17:01", "17:11"), fx.kw(4.2), dso).check(
            fx.PowerSeries.filled(day, "9 kW")
        )
