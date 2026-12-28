"""User stories 2 and 3: settle and prove; evaluate a method. The crate's `settle_an_order`
and `verify_a_receipt` examples and baseline tests, ported; the text and digests are the
crate's own."""

from __future__ import annotations

import datetime as dt
import hashlib
import pickle
from fractions import Fraction

import pytest

import flexibility as fx
from flexibility import accuracy, baseline

DSO_DIGEST = "sha256:00af50698c75d276f952462e20b73341d5f58a7e51606e4aa070ca405895fa98"
OURS = "sha256:e8e9e0a9f0809e6998ea12a4ef314d8761c1e85478a958f1c51ef7cab1320574"
THEIRS = "sha256:8cf716641d05b76a14ed95b73a50cf8641b125385f151c5953d98bf6fbe68fa8"
CONNECTION = fx.MeasurementPoint.CONNECTION_POINT


def order_day(day: fx.Grid) -> fx.PowerSeries:
    """7 kW; 4.5 kW during the order, 3 kW in its last half hour; 9 kW in the hour after."""

    def level(isp: int) -> fx.Power:
        if 75 <= isp <= 76:
            return fx.kw(3)
        if 69 <= isp <= 76:
            return fx.kw(4.5)
        if 77 <= isp <= 80:
            return fx.kw(9)
        return fx.kw(7)

    return fx.PowerSeries(day, [level(isp) for isp in day.numbers])


def settle_evening(day: fx.Grid, evening: fx.Window, isp71: fx.Power) -> fx.Settlement:
    measured = fx.PowerSeries(
        day,
        [
            isp71 if isp == 71 else fx.kw(4.5) if 69 <= isp <= 76 else fx.kw(7)
            for isp in day.numbers
        ],
    )
    base = baseline.mbma(measured, evening, n=4, gap=1)
    actual = measured.over(evening)
    ordered = fx.DeviationSeries.filled(actual.grid, "-3 kW")
    return fx.settle(base, actual, ordered, measured_at=CONNECTION)


def test_settle_an_order(day: fx.Grid, evening: fx.Window) -> None:
    measured = order_day(day)
    base = baseline.mbma(measured, evening, n=4, gap=1)
    actual = measured.over(evening)
    ordered = fx.DeviationSeries.filled(actual.grid, fx.Deviation("-3 kW"))
    dso = fx.settle(base, actual, ordered, measured_at=CONNECTION)

    assert str(dso.lines[0].delivered) == "-2.5 kW"
    assert str(dso.lines[0].deficiency) == "500 W"
    assert str(dso.lines[7].delivered) == "-3 kW"
    assert str(dso.lines[0]) == (
        "ISP 69 (17:00–17:15 +01:00): baseline 7 kW, actual 4.5 kW, ordered -3 kW, "
        "delivered -2.5 kW, deficiency 500 W"
    )
    assert str(dso.digest()) == DSO_DIGEST
    assert str(dso.delivered) == "-5.25 kWh"
    assert str(dso.deficiency) == "750 Wh"
    assert dso.method == "mbma@1"
    assert dso.measured_at == CONNECTION

    copy = fx.PowerSeries(day, measured.watts)
    agr = fx.settle(
        baseline.mbma(copy, evening, n=4, gap=1),
        copy.over(evening),
        ordered,
        measured_at=CONNECTION,
    )
    assert agr.digest() == dso.digest()
    assert agr.diff(dso) is None
    assert agr == dso

    after = day.window("19:00", "20:00")
    through = fx.Window(evening.start, after.end)
    rebound = dso.rebound(
        baseline.mbma(measured, through, n=4, gap=1), measured.over(after), measured_at=CONNECTION
    )
    assert rebound.total == fx.kwh(2)
    assert (
        str(rebound.lines[0])
        == "ISP 77 (19:00–19:15 +01:00): baseline 7 kW, actual 9 kW, rebound 2 kW"
    )
    assert str(rebound.digest()) == (
        "sha256:5083ab2e771e716cb1403fa5c5f4ac12c0cedb92766030e3d188d85b3c3140c0"
    )
    assert rebound.settlement == dso.digest()


def test_verify_a_receipt(day: fx.Grid, evening: fx.Window) -> None:
    sent = settle_evening(day, evening, fx.kw(4.4)).canonical()
    published = fx.Digest.of(sent.encode())
    theirs = fx.Settlement.from_canonical(sent, "Europe/Berlin")
    assert theirs.digest() == published
    assert str(published) == "sha256:" + hashlib.sha256(sent.encode()).hexdigest()
    assert fx.Settlement.from_canonical(sent.encode(), "Europe/Berlin") == theirs

    ours = settle_evening(day, evening, fx.kw(4.5))
    assert str(ours.digest()) == OURS
    assert str(theirs.digest()) == THEIRS
    difference = ours.diff(theirs)
    assert difference is not None
    assert str(difference) == "ISP 71 (17:30–17:45 +01:00): actual ours 4.5 kW, theirs 4.4 kW"
    assert difference.field == "actual"
    assert difference.ours == fx.kw(4.5)
    assert difference.theirs == fx.kw(4.4)

    edited = sent.replace('"deficiency":500', '"deficiency":0', 1)
    with pytest.raises(fx.Error) as refused:
        fx.Settlement.from_canonical(edited, "Europe/Berlin")
    assert refused.value.kind == "receipt"
    assert refused.value.path == "lines[0].deficiency"
    assert str(refused.value) == "receipt at `lines[0].deficiency`: sent 0, the rule gives 500"
    assert refused.value.hint


def test_settlement_frames_and_pickle(day: fx.Grid, evening: fx.Window) -> None:
    s = settle_evening(day, evening, fx.kw(4.5))
    assert pickle.loads(pickle.dumps(s)) == s
    records = s.records()
    assert records[0]["isp"] == 69
    assert records[0]["deficiency_w"] == 500
    pd = pytest.importorskip("pandas")
    frame = s.to_pandas()
    assert isinstance(frame, pd.DataFrame)
    assert list(frame.columns)[:2] == ["isp", "baseline_w"]
    assert int(frame["delivered_w"].sum()) * 900 == s.delivered.watt_seconds
    pytest.importorskip("polars")
    assert s.to_polars()["deficiency_w"].to_list() == [500] * 8


def test_declared_baselines(day: fx.Grid, evening: fx.Window) -> None:
    agr = fx.Provenance("agr.example", "d-prognosis", day.start)
    plan = fx.Schedule(fx.PowerSeries.filled(day, "6 kW"), agr)
    for b in (baseline.dprognosis(plan, evening), baseline.schedule(plan, evening)):
        assert b.series.watts == [6000] * 8
        assert b.series.grid.start == evening.start
        assert b.derivation.kind == "declared"
        assert b.derivation.provenance == agr
    assert baseline.dprognosis(plan, evening).method == "dprognosis@1"


def test_mbma_names_its_isps(day: fx.Grid, evening: fx.Window) -> None:
    values = [1000] * 96
    values[63:67] = [4000, 4000, 6000, 6000]
    values[67] = 50_000  # ISP 68: inside the gap
    b = baseline.mbma(fx.PowerSeries(day, values), evening, n=4, gap=1)
    assert b.series.watts == [5000] * 8
    assert b.derivation.isps == range(64, 68)
    assert set(b.inputs) == {"measured"}
    assert str(b.inputs["measured"]).startswith("sha256:")


def history(levels: dict[int, int]) -> list[fx.PowerSeries]:
    return [
        fx.PowerSeries.filled(
            fx.Grid.day(dt.date(2026, 11, d), "Europe/Berlin", isp_minutes=15), fx.w(watts)
        )
        for d, watts in levels.items()
    ]


def test_xofy(day: fx.Grid, evening: fx.Window) -> None:
    ten = history({d: 1000 * d for d in range(21, 31)})
    b = baseline.xofy(day, evening, ten, None, x=5, y=10, adjustment=baseline.Adjustment.none())
    assert b.series.watts == [28_000] * 8
    assert b.derivation.days == [dt.date(2026, 11, d) for d in range(30, 25, -1)]
    assert b.derivation.shift is None and b.derivation.ratio is None


def test_xofy_adjustments(day: fx.Grid, evening: fx.Window) -> None:
    today = fx.PowerSeries.filled(day, "6 kW")
    five = history({d: 5000 for d in range(21, 31)})
    capped = baseline.xofy(
        day,
        evening,
        five,
        today,
        x=5,
        y=10,
        adjustment=baseline.Adjustment.additive(window=2, gap=1, cap=fx.w(500)),
    )
    assert capped.series.watts == [5500] * 8
    assert capped.derivation.shift == fx.Deviation(500)
    four = history({d: 4000 for d in range(21, 31)})
    scaled = baseline.xofy(
        day,
        evening,
        four,
        today,
        x=5,
        y=10,
        adjustment=baseline.Adjustment.ratio(window=4, gap=1, cap_percent=20),
    )
    assert scaled.series.watts == [4800] * 8
    assert scaled.derivation.ratio == Fraction(6, 5)


def test_methods_refuse(day: fx.Grid, evening: fx.Window) -> None:
    ten = history({d: 1000 * d for d in range(21, 31)})
    with pytest.raises(fx.Error, match="got 9") as refused:
        baseline.xofy(day, evening, ten[1:], None, x=5, y=10, adjustment=baseline.Adjustment.none())
    assert refused.value.kind == "method"
    with pytest.raises(fx.Error, match="x = 11"):
        baseline.xofy(day, evening, ten, None, x=11, y=10, adjustment=baseline.Adjustment.none())


def test_parameters_have_no_defaults(day: fx.Grid, evening: fx.Window) -> None:
    measured = fx.PowerSeries.filled(day, "1 kW")
    with pytest.raises(TypeError):
        baseline.mbma(measured, evening, n=4)  # type: ignore[call-arg]
    with pytest.raises(TypeError):
        fx.settle(  # type: ignore[call-arg]
            baseline.mbma(measured, evening, n=4, gap=1),
            measured.over(evening),
            fx.DeviationSeries.filled(measured.over(evening).grid, "-1 kW"),
        )


def test_cards() -> None:
    assert [c.id for c in baseline.cards()] == list(baseline.METHODS)
    for card in baseline.cards():
        assert card.summary and card.formula and card.rounding and card.fits
        assert isinstance(card.parameters, dict)
        assert isinstance(card.gaming, dict)
        assert card.id in str(card)
    assert "n ISPs" in baseline.card("mbma@1").formula
    with pytest.raises(fx.Error) as refused:
        baseline.card("mbma@2")
    assert refused.value.kind == "parse_method"


def test_accuracy() -> None:
    grid = fx.Grid("1970-01-01T00:00:00Z", 3, isp_minutes=15, zone="UTC")
    base = fx.PowerSeries.filled(grid, "10 kW")
    actual = fx.PowerSeries(grid, ["9 kW", "10 kW", "11 kW"])
    score = accuracy.score([(base, actual)])
    assert score.count == 3
    assert score.bias == fx.Deviation(0)
    assert score.rmse.watts == 816
    assert score.rrmse_basis_points == 816
    with pytest.raises(fx.Error) as refused:
        accuracy.score([])
    assert refused.value.kind == "no_data"


def test_delivery_in_both_directions_does_not_read_as_none(day: fx.Grid) -> None:
    grid = day.slice(1, 2)
    plan = fx.Schedule(
        fx.PowerSeries.filled(grid, "5 kW"), fx.Provenance("agr.example", "plan", grid.start)
    )
    s = fx.settle(
        fx.baseline.dprognosis(plan, fx.Window(grid.start, grid.end)),
        fx.PowerSeries(grid, ["2 kW", "8 kW"]),
        fx.DeviationSeries(grid, ["-3 kW", "3 kW"]),
        measured_at=CONNECTION,
    )
    assert (s.delivered, s.delivered_up, s.delivered_down) == (
        fx.kwh(0),
        fx.kwh("0.75"),
        fx.kwh("-0.75"),
    )
    assert "delivered 750 Wh and -750 Wh" in str(s)
