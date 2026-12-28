"""User story 4: pools, storage and deviation requests. The crate's `charge_by_seven` and
`offer_from_a_pool` examples, ported; the text is the crate's own."""

from __future__ import annotations

import pytest

import flexibility as fx
from flexibility import pool


@pytest.fixture
def night(day: fx.Grid) -> fx.Grid:
    """Midnight to 07:00: ISPs 1–28."""
    return day.slice(1, 28)


def car(night: fx.Grid, charger: fx.Envelope, reference: str, need: fx.Energy) -> fx.EnergyEnvelope:
    return fx.EnergyEnvelope(charger, fx.kwh(0)).level_at(
        night.local("07:00"),
        fx.Level.at_least(need),
        fx.Provenance("emob.example", reference, night.start),
    )


def test_charge_by_seven(night: fx.Grid) -> None:
    all_night = fx.Window(night.start, night.end)
    cpo = fx.Provenance("emob.example", "charger-11kW", night.start)
    charger = fx.Envelope.unbounded(night).apply(fx.Limit.band(all_night, fx.kw(0), fx.kw(11), cpo))
    anna = car(night, charger, "departure-anna", fx.kwh(30))
    ben = car(night, charger, "departure-ben", fx.kwh(20))

    def flat(power: str) -> fx.Schedule:
        return fx.Schedule(
            fx.PowerSeries.filled(night, power), fx.Provenance("cpo.example", "plan", night.start)
        )

    report = anna.check(flat("4 kW"))
    assert report.power == []
    assert not report.fits and not report
    assert [str(v) for v in report.level] == [
        "after ISP 28 (06:45–07:00 +01:00): level 28 kWh below min 30 kWh "
        "set by emob.example departure-anna"
    ]
    assert report.level[0].broken == "below_min"
    assert anna.check(flat("5 kW")).fits

    aggregate = pool.aggregate([anna, ben], fx.Provenance("cpo.example", "depot", night.start))
    assert not aggregate.is_exact
    assert str(aggregate.envelope.power.bounds(1)) == "0 W to 22 kW"
    assert str(aggregate.envelope.level_after(28)) == "min 50 kWh"

    split = pool.check_split(flat("8 kW"), [(anna, flat("6 kW")), (ben, flat("2 kW"))])
    assert not split.fits
    [(device, r)] = split.devices
    assert device == 1
    assert str(r.level[0]) == (
        "after ISP 28 (06:45–07:00 +01:00): level 14 kWh below min 20 kWh "
        "set by emob.example departure-ben"
    )
    assert pool.check_split(flat("8 kW"), [(anna, flat("5 kW")), (ben, flat("3 kW"))]).fits


def test_offer_from_a_pool(day: fx.Grid) -> None:
    evening = day.slice(69, 76)

    def who(reference: str) -> fx.Provenance:
        return fx.Provenance("agr.example", reference, evening.start)

    need = fx.Band(fx.Deviation("-30 kW"), fx.Deviation("-10 kW"), disposition="requested")
    request = fx.DeviationEnvelope(
        evening,
        [need if isp <= 73 else None for isp in evening.numbers],
        fx.Provenance("dso.example", "request-7", evening.start),
    )

    inverter = fx.Envelope.unbounded(evening).apply(
        fx.Limit.band(fx.Window(evening.start, evening.end), fx.kw(-5), fx.kw(5), who("inverter"))
    )

    def battery(kwh: int) -> fx.EnergyEnvelope:
        def at(percent: int) -> fx.Energy:
            return fx.Energy(kwh * 3_600_000 * percent // 100)

        return fx.EnergyEnvelope(inverter, at(50)).level_always(
            fx.Level.between(at(10), at(90)), who("soc")
        )

    batteries = [battery(5), battery(10), battery(15)]
    idle = fx.Schedule(fx.PowerSeries.filled(evening, "0 W"), who("plan"))

    def down(until: str) -> list[int]:
        window = fx.Window(evening.start, evening.local(until))
        rooms = [b.steady_headroom(idle, window) for b in batteries]
        return [-(r.down.watts if r is not None and r.down is not None else 0) for r in rooms]

    hour = down("18:00")
    assert hour == [2000, 4000, 5000]
    assert down("18:15") == [1600, 3200, 4800]

    total = 11_000

    def less_until_18(watts: int) -> fx.Schedule:
        values = [-watts if isp <= 72 else 0 for isp in evening.numbers]
        return fx.Schedule(fx.PowerSeries(evening, values), who("plan"))

    def split_by(weights: list[int]) -> pool.SplitReport:
        shares = [total * w // sum(weights) for w in weights]
        shares[0] += total - sum(shares)
        devices = list(zip(batteries, map(less_until_18, shares), strict=True))
        return pool.check_split(less_until_18(total), devices)

    by_power = split_by([5000] * 3)
    assert not by_power.fits
    assert str(by_power.devices[0][1].level[0]) == (
        "after ISP 71 (17:30–17:45 +01:00): level -251 Wh below min 500 Wh set by agr.example soc"
    )
    assert split_by(hour).fits

    # The offer names ISPs 69–72 and leaves 73 out.
    offer = [-total if isp <= 72 else None for isp in range(69, 74)]
    [misfit] = request.check(offer, grid=day.slice(69, 73))
    assert misfit.isp == 73
    assert misfit.kind == "not_offered"
    assert str(misfit) == (
        "ISP 73 (18:00–18:15 +01:00): not offered, outside -30 kW to -10 kW (requested) "
        "set by dso.example request-7"
    )


def test_band_requires_a_disposition() -> None:
    with pytest.raises(TypeError):
        fx.Band(fx.Deviation("-3 kW"), fx.Deviation("-1 kW"))  # type: ignore[call-arg]
    with pytest.raises(fx.Error) as refused:
        fx.Band(fx.Deviation("-1 kW"), fx.Deviation("-3 kW"), disposition="requested")
    assert refused.value.kind == "inverted_band"


def test_find_split(night: fx.Grid) -> None:
    all_night = fx.Window(night.start, night.end)
    cpo = fx.Provenance("emob.example", "charger-11kW", night.start)
    charger = fx.Envelope.unbounded(night).apply(fx.Limit.band(all_night, fx.kw(0), fx.kw(11), cpo))
    anna = car(night, charger, "departure-anna", fx.kwh(30))
    ben = car(night, charger, "departure-ben", fx.kwh(20))

    def flat(power: str) -> fx.Schedule:
        return fx.Schedule(
            fx.PowerSeries.filled(night, power), fx.Provenance("cpo.example", "plan", night.start)
        )

    plans = pool.find_split(flat("8 kW"), [anna, ben])
    assert isinstance(plans, list)
    assert pool.check_split(flat("8 kW"), list(zip([anna, ben], plans, strict=True))).fits

    why = pool.find_split(flat("7 kW"), [anna, ben])
    assert isinstance(why, pool.Obstacle)
    assert str(why) == "ISPs 1–28: the plan takes 49 kWh, the devices at least 50 kWh"
    assert (why.kind, why.isps, why.planned, why.possible) == (
        "too_little",
        list(range(1, 29)),
        fx.kwh(49),
        fx.kwh(50),
    )
    assert why.device is None and why.after is None

    far = car(night, charger, "departure-far", fx.kwh(80))
    why = pool.find_split(flat("8 kW"), [anna, far])
    assert isinstance(why, pool.Obstacle)
    assert (why.kind, why.device, why.isps, why.planned) == ("device", 1, [], None)
    assert why.after is not None and why.after.isp == 28

    with pytest.raises(TypeError, match="an EnergyEnvelope, got int"):
        pool.find_split(flat("8 kW"), [1])  # type: ignore[list-item]
    with pytest.raises(fx.Error, match="at least one device"):
        pool.find_split(flat("8 kW"), [])
