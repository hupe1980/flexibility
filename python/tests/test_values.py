"""Values, arithmetic, threads, speed and the optional frame libraries."""

from __future__ import annotations

import subprocess
import sys
import textwrap
import time
from concurrent.futures import ThreadPoolExecutor
from decimal import Decimal

import pytest

import flexibility as fx
from flexibility import baseline


def test_units_read_as_written() -> None:
    assert fx.kw(4.2).watts == 4200
    assert fx.mw(1.5) == fx.kw(1500)
    assert fx.w(500) == fx.Power("500 W") == fx.Power(500)
    assert fx.kwh(30).watt_seconds == 108_000_000
    assert fx.wh(500) == fx.Energy("0.5 kWh")
    assert fx.mwh(1) == fx.kwh(1000)
    assert fx.Energy(3600) == fx.wh(1)


def test_text_and_repr() -> None:
    p = fx.kw(4.2)
    assert repr(p) == "Power('4.2 kW')"
    assert str(p) == "4.2 kW"
    assert f"{p:#}" == "4200 W"
    assert repr(fx.Deviation("-3 kW")) == "Deviation('-3 kW')"
    assert repr(fx.kwh(30)) == "Energy('30 kWh')"
    assert eval(repr(p), {"Power": fx.Power}) == p


def test_signs_and_arithmetic() -> None:
    p = fx.kw(4.2)
    assert p.direction == "consumption"
    assert fx.kw(-1).direction == "feed_in"
    assert p.magnitude == 4200
    assert int(p) == 4200
    assert not fx.Power.ZERO and p
    assert p + fx.Deviation(-200) == fx.kw(4)
    assert p - fx.kw(1) == fx.kw(3.2)
    assert p - fx.Deviation(1000) == fx.kw(3.2)
    assert p.deviation_from(fx.kw(5)) == fx.Deviation(-800)
    assert -p == fx.kw(-4.2)
    assert abs(fx.kw(-4.2)) == p
    assert abs(fx.Deviation(-3)) == fx.Deviation(3)
    assert fx.Power.consumption("1 kW") == fx.kw(1)
    assert fx.Power.feed_in(500) == fx.w(-500)
    assert sorted([fx.kw(3), fx.w(-1), fx.kw(1)]) == [fx.w(-1), fx.kw(1), fx.kw(3)]
    assert hash(fx.kw(1)) == hash(fx.w(1000))
    assert fx.kw(1) != 1000  # type: ignore[comparison-overlap]  # a Power is not an int


def test_energy_and_average() -> None:
    assert fx.kw(4.2).energy(isp_minutes=15) == fx.kwh(1.05)
    assert fx.Power.average("1 kWh", isp_minutes=15, rounding="exact") == fx.kw(4)
    with pytest.raises(fx.Error) as refused:
        fx.Power.average("1 Wh", isp_minutes=7, rounding="exact")
    assert refused.value.kind == "isp_duration"
    assert refused.value.hint and "15" in refused.value.hint
    with pytest.raises(TypeError):
        fx.Power.average("1 kWh", isp_minutes=15)  # type: ignore[call-arg]


def test_negative_amount_refused() -> None:
    with pytest.raises(fx.Error) as refused:
        fx.Power.feed_in("-1 kW")
    assert refused.value.kind == "negative_amount"


def test_errors_are_value_errors() -> None:
    assert issubclass(fx.Error, ValueError)
    with pytest.raises(ValueError):
        fx.Power("4.2 kV")


def test_free_threaded_sharing(day: fx.Grid, evening: fx.Window, dso: fx.Provenance) -> None:
    envelope = fx.Envelope.unbounded(day).apply(fx.Limit.consumption_cap(evening, fx.kw(4.2), dso))
    measured = fx.PowerSeries(day, [4500 if 69 <= isp <= 76 else 7000 for isp in day.numbers])
    plan = fx.Schedule(measured, dso)

    def work(_: int) -> tuple[int, str]:
        actual = measured.over(evening)
        s = fx.settle(
            baseline.mbma(measured, evening, n=4, gap=1),
            actual,
            fx.DeviationSeries.filled(actual.grid, "-3 kW"),
            measured_at=fx.MeasurementPoint.CONNECTION_POINT,
        )
        return len(plan.check(envelope)), str(s.digest())

    with ThreadPoolExecutor(8) as pool:
        results = set(pool.map(work, range(64)))
    assert len(results) == 1
    assert next(iter(results))[0] == 8


def test_a_year_of_quarter_hours_is_fast() -> None:
    np = pytest.importorskip("numpy")
    year = fx.Grid("2026-01-01T00:00:00Z", 35_040, isp_minutes=15, zone="UTC")
    watts = np.arange(35_040, dtype=np.int64) - 17_520
    fx.PowerSeries(year, watts).to_numpy()  # warm up
    started = time.perf_counter()
    series = fx.PowerSeries(year, watts)
    back = series.to_numpy()
    elapsed = time.perf_counter() - started
    assert (back == watts).all()
    assert elapsed < 0.1, f"{elapsed * 1000:.0f} ms"


def test_imports_without_frame_libraries() -> None:
    script = textwrap.dedent(
        """
        import sys
        for name in ("numpy", "pandas", "polars"):
            sys.modules[name] = None
        import flexibility as fx
        grid = fx.Grid.day("2026-12-01", "Europe/Berlin", isp_minutes=15)
        series = fx.PowerSeries(grid, [1000] * 96)
        assert series.energy() == fx.kwh(24)
        try:
            series.to_pandas()
        except ImportError as e:
            assert "pandas" in str(e), e
        else:
            raise AssertionError("to_pandas without pandas")
        """
    )
    subprocess.run([sys.executable, "-c", script], check=True)


def test_a_decimal_with_a_huge_exponent_is_refused_unwritten() -> None:
    for text in ("1e999999999", "1e-999999999", "0e999999999"):
        with pytest.raises(fx.Error, match="exponent") as refused:
            fx.kw(Decimal(text))
        assert refused.value.kind == "overflow"
    assert fx.kw(Decimal("4.2e3")) == fx.kw(4200)
