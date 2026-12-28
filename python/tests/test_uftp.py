"""User story 7: UFTP 3.1 messages as plain XML. The fixtures are the crate's
`check_a_settlement` order and the `offer_from_a_pool` request, encoded by the `uftp` crate."""

from __future__ import annotations

from pathlib import Path

import pytest

import flexibility as fx
from flexibility import baseline, uftp

FIXTURES = Path(__file__).parent / "fixtures" / "uftp"


def read(name: str) -> bytes:
    return (FIXTURES / f"{name}.xml").read_bytes()


def test_request_and_offer() -> None:
    request = uftp.request(read("flex_request"))
    assert len(request.grid) == 96
    assert str(request.grid.zone) == "Europe/Amsterdam"
    assert request.provenance.issuer == "dso.example"
    band = request.band(69)
    assert band is not None
    assert str(band) == "-30 kW to -10 kW (requested)"
    assert request.band(74) is None

    grid, deviations = uftp.offer(read("flex_offer"), option="A")
    assert grid.first == 69 and grid.last == 72
    assert deviations == [fx.Deviation("-11 kW")] * 4
    [misfit] = request.check(uftp.offer(read("flex_offer"), option="A"))
    assert misfit.isp == 73
    assert misfit.kind == "not_offered"
    assert request.check(uftp.offer(read("flex_offer"), option="B")) == []


def test_unknown_option_names_the_known_ones() -> None:
    with pytest.raises(fx.Error, match="it has A, B") as refused:
        uftp.offer(read("flex_offer"), option="C")
    assert refused.value.kind == "uftp"


def test_ordered_is_power_times_activation() -> None:
    ordered = uftp.ordered(read("flex_order"), rounding="exact")
    assert ordered.grid.first == 69 and len(ordered) == 8
    assert ordered.watts == [-150_000] * 8


def ours() -> fx.Settlement:
    """The DSO's settlement of ORD-1: a 400 kW D-Prognosis and the metered power."""
    ordered = uftp.ordered(read("flex_order"), rounding="exact")
    event = ordered.grid
    prognosis = fx.Schedule(
        fx.PowerSeries.filled(event, "400 kW"),
        fx.Provenance("agr.example", "d-prognosis", "2026-11-30T12:00:00Z"),
    )
    actual = fx.PowerSeries(event, [f"{k} kW" for k in (250, 250, 260, 280, 300, 320, 350, 400)])
    return fx.settle(
        baseline.dprognosis(prognosis, event.span),
        actual,
        ordered,
        measured_at=fx.MeasurementPoint.CONNECTION_POINT,
    )


def test_check_a_settlement() -> None:
    assert uftp.check(read("flex_settlement"), sign="as_ordered") == {"ORD-1": []}
    [wrong] = uftp.check(read("flex_settlement_wrong"), sign="as_ordered")["ORD-1"]
    assert str(wrong) == "ISP 73: PowerDeficiency sent 0 W, expected -50 kW"
    assert (wrong.isp, wrong.kind, wrong.field) == (73, "field", "PowerDeficiency")
    assert (wrong.sent, wrong.expected) == (fx.w(0), fx.kw(-50))


def test_compare_with_ours() -> None:
    s = ours()
    assert uftp.compare(read("flex_settlement"), s, order="ORD-1", sign="as_ordered") == []
    [d] = uftp.compare(read("flex_settlement_wrong"), s, order="ORD-1", sign="as_ordered")
    assert d.isp == 73 and d.field == "PowerDeficiency"
    with pytest.raises(fx.Error, match="no item for order"):
        uftp.compare(read("flex_settlement"), s, order="ORD-2", sign="as_ordered")


def test_sign_is_required_and_named() -> None:
    with pytest.raises(TypeError):
        uftp.check(read("flex_settlement"))  # type: ignore[call-arg]
    with pytest.raises(fx.Error) as refused:
        uftp.check(read("flex_settlement"), sign="abs")  # type: ignore[arg-type]
    assert refused.value.kind == "sign"
    assert refused.value.hint == "name the contract's reading: magnitude or as_ordered"


def test_wrong_message_type_refused() -> None:
    with pytest.raises(fx.Error, match="Expected a FlexRequest, got a FlexOrder") as refused:
        uftp.request(read("flex_order"))
    assert refused.value.kind == "uftp"
    assert refused.value.hint


@pytest.mark.parametrize(
    "document",
    [b"", b"<x/>", b"\xff\xfe", "<FlexRequest/>", b"<" * 10_000, b"<a>" * 5_000],
)
def test_invalid_documents_refused(document: str | bytes) -> None:
    with pytest.raises(fx.Error) as refused:
        uftp.request(document)
    assert refused.value.kind == "uftp"


def test_str_and_bytes_agree() -> None:
    assert uftp.request(read("flex_request").decode()) == uftp.request(read("flex_request"))


def test_two_items_for_one_order_cannot_hide_each_other() -> None:
    text = read("flex_settlement").decode()
    start = text.index("<FlexOrderSettlement")
    close = "</FlexOrderSettlement>"
    item = text[start : text.index(close) + len(close)]
    twice = text.replace(item, item + item)
    with pytest.raises(fx.Error, match=r"two items for order .*ORD-1"):
        uftp.check(twice, sign="as_ordered")
    with pytest.raises(fx.Error, match=r"two items for order .*ORD-1"):
        uftp.compare(twice, ours(), order="ORD-1", sign="as_ordered")
