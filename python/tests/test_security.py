"""Security requirements SR-001 to SR-004 of the Python package."""

from __future__ import annotations

import datetime as dt
import hashlib
import json
from collections.abc import Callable
from decimal import Decimal
from pathlib import Path
from typing import Any

import pytest
from hypothesis import given, settings
from hypothesis import strategies as st

import flexibility as fx
from flexibility import baseline, openadr, s2, uftp

CONNECTION = fx.MeasurementPoint.CONNECTION_POINT
ESCAPES = ("\x1b", "\n", "\r", "\x00")


def survive(calls: list[Callable[[], object]], *refusals: type[Exception]) -> None:
    """Each call gives a result or one of `refusals`; the interpreter keeps running."""
    for call in calls:
        try:
            call()
        except refusals:
            pass


# SR-001: values read exactly or refused.


def test_sr001_exact_readings_agree() -> None:
    expected = fx.w(4200)
    for value in (
        fx.kw(4.2),
        fx.kw("4.2"),
        fx.kw(Decimal("4.2")),
        fx.Power(4200),
        fx.Power("4.2 kW"),
    ):
        assert value == expected
        assert value.watts == 4200


@pytest.mark.parametrize(
    "build",
    [
        lambda: fx.Power(4.2),  # type: ignore[arg-type]
        lambda: fx.Power(True),
        lambda: fx.Power(Decimal("4200")),  # type: ignore[arg-type]
        lambda: fx.Deviation(-4.2),  # type: ignore[arg-type]
        lambda: fx.kw(4.0001),
        lambda: fx.kw(float("nan")),
        lambda: fx.kw(float("inf")),
        lambda: fx.kw(True),
        lambda: fx.Level(min=30),  # type: ignore[arg-type]
        lambda: fx.Level.at_least(30),  # type: ignore[arg-type]
        lambda: fx.Power(2**63),
        lambda: fx.Grid(dt.datetime(2026, 12, 1), 96, isp_minutes=15, zone="UTC"),
        lambda: fx.Grid("2026-12-01T00:00:00", 96, isp_minutes=15, zone="UTC"),
    ],
)
def test_sr001_inexact_refused(build: Any) -> None:
    with pytest.raises((TypeError, fx.Error)) as refused:
        build()
    assert str(refused.value)


def test_sr001_aware_clock_time_refused(day: fx.Grid) -> None:
    with pytest.raises(TypeError):
        day.local(dt.time(7, 0, tzinfo=dt.UTC))


# SR-002: nothing aborts the interpreter.


def test_sr002_deep_json() -> None:
    cem = fx.Provenance("ems.example", "x", "2024-08-24T12:00:00Z")
    deep = "[" * 100_000 + "]" * 100_000
    with pytest.raises(fx.Error):
        s2.limits(deep, quantity="ELECTRIC.POWER.L1", provenance=cem)
    deep_mapping: Any = []
    for _ in range(5_000):
        deep_mapping = [deep_mapping]
    with pytest.raises((fx.Error, TypeError, RecursionError)):
        s2.limits({"a": deep_mapping}, quantity="ELECTRIC.POWER.L1", provenance=cem)


json_values = st.recursive(
    st.none() | st.booleans() | st.integers() | st.floats(allow_nan=False) | st.text(),
    lambda inner: st.lists(inner, max_size=4) | st.dictionaries(st.text(), inner, max_size=4),
    max_leaves=20,
)


@settings(max_examples=200, deadline=None)
@given(json_values)
def test_sr002_random_documents(document: Any) -> None:
    cem = fx.Provenance("ems.example", "x", "2024-08-24T12:00:00Z")
    window = fx.Window("2024-08-24T12:00:00Z", "2024-08-24T13:00:00Z")
    survive(
        [
            lambda: s2.limits(json.dumps(document), quantity="ELECTRIC.POWER.L1", provenance=cem),
            lambda: openadr.limits(
                json.dumps(document), window=window, received=window.start, provenance=cem
            ),
        ],
        fx.Error,
        TypeError,
    )


def test_sr002_hostile_xml() -> None:
    """Entities, a billion laughs, a DOCTYPE and a deep or huge document are refused by the
    `uftp` decoder's limits; nothing is expanded or fetched."""
    laughs = (
        b'<?xml version="1.0"?><!DOCTYPE l [<!ENTITY a "aaaaaaaaaa">'
        b'<!ENTITY b "&a;&a;&a;&a;&a;&a;&a;&a;&a;&a;">]><FlexRequest>&b;</FlexRequest>'
    )
    external = b'<!DOCTYPE x [<!ENTITY e SYSTEM "file:///etc/passwd">]><FlexOrder>&e;</FlexOrder>'
    deep = b"<a>" * 100_000 + b"</a>" * 100_000
    huge = b"<FlexOrder " + b'x="1" ' * 2_000_000 + b"/>"
    for document in (laughs, external, deep, huge):
        with pytest.raises(fx.Error) as refused:
            uftp.ordered(document, rounding="exact")
        assert refused.value.kind == "uftp"
        assert "root:" not in str(refused.value)


@settings(max_examples=200, deadline=None)
@given(st.binary(max_size=512) | st.text(max_size=512))
def test_sr002_random_xml(document: bytes | str) -> None:
    survive(
        [
            lambda: uftp.request(document),
            lambda: uftp.offer(document, option="A"),
            lambda: uftp.ordered(document, rounding="exact"),
            lambda: uftp.check(document, sign="magnitude"),
        ],
        fx.Error,
    )


@settings(max_examples=300, deadline=None)
@given(
    st.integers(min_value=-(2**63), max_value=2**63 - 1),
    st.integers(min_value=-(2**63), max_value=2**63 - 1),
)
def test_sr002_arithmetic_at_the_edges(a: int, b: int) -> None:
    for call in (
        lambda: fx.Power(a) + fx.Power(b),
        lambda: fx.Power(a) - fx.Power(b),
        lambda: -fx.Power(a),
        lambda: abs(fx.Deviation(a)),
        lambda: fx.Power(a).energy(isp_minutes=15),
        lambda: fx.Energy(a),
    ):
        try:
            call()
        except fx.Error as e:
            assert e.kind in {"overflow", "power_out_of_range", "negative_amount"}


@settings(max_examples=200, deadline=None)
@given(
    st.one_of(
        st.none(),
        st.integers(),
        st.floats(),
        st.text(),
        st.binary(),
        st.lists(st.integers()),
        st.dictionaries(st.text(), st.integers()),
    )
)
def test_sr002_random_arguments(value: Any) -> None:
    survive(
        [
            lambda: fx.Power(value),
            lambda: fx.kw(value),
            lambda: fx.Energy(value),
            lambda: fx.Grid.day(value, "UTC", isp_minutes=15),
            lambda: fx.Grid.day("2026-12-01", value, isp_minutes=15),
            lambda: fx.Digest(value),
            lambda: fx.Settlement.from_canonical(value, "UTC"),
            lambda: fx.MeasurementPoint.device(value),
        ],
        fx.Error,
        TypeError,
    )


def test_sr002_largest_grid() -> None:
    with pytest.raises(fx.Error) as refused:
        fx.Grid("2026-01-01T00:00:00Z", 2**32 - 1, isp_minutes=1, zone="UTC")
    assert refused.value.kind == "grid_size"


# SR-003: quoted text escaped.


@pytest.mark.parametrize(
    "build",
    [
        lambda: fx.Grid.day("2026-12-01", "Europe/Berlin\x1b[2J\n", isp_minutes=15),
        lambda: fx.kwh("3\x1b[31m kWh"),
        lambda: fx.Power("4\n kW"),
        lambda: fx.MeasurementPoint.device("meter\n7"),
        lambda: fx.Provenance("dso\x1b", "x", "2026-01-01T00:00:00Z"),
        lambda: fx.Digest("sha256:\x1b[2J"),
        lambda: baseline.card("mbma\n@1"),
        lambda: uftp.offer(
            Path(__file__).with_name("fixtures").joinpath("uftp/flex_offer.xml").read_bytes(),
            option="\x1b[2J",
        ),
        lambda: uftp.request(b"<FlexRequest\x1b[2J/>"),
        lambda: s2.limits(
            '{"message_type": "\\u001b[2J"}',
            quantity="ELECTRIC.POWER.L1",
            provenance=fx.Provenance("a", "b", "2026-01-01T00:00:00Z"),
        ),
    ],
)
def test_sr003_escaped(build: Any) -> None:
    with pytest.raises((fx.Error, TypeError)) as refused:
        build()
    message = str(refused.value)
    assert not any(c in message for c in ESCAPES), repr(message)


# SR-004: the receipt byte for byte.


def receipt(day: fx.Grid, evening: fx.Window) -> str:
    measured = fx.PowerSeries(
        day, [fx.kw(4.5) if 69 <= isp <= 76 else fx.kw(7) for isp in day.numbers]
    )
    actual = measured.over(evening)
    s = fx.settle(
        baseline.mbma(measured, evening, n=4, gap=1),
        actual,
        fx.DeviationSeries.filled(actual.grid, "-3 kW"),
        measured_at=CONNECTION,
    )
    return s.canonical()


def test_sr004_as_received(day: fx.Grid, evening: fx.Window) -> None:
    text = receipt(day, evening)
    for received in (text, text.encode()):
        s = fx.Settlement.from_canonical(received, "Europe/Berlin")
        assert str(s.digest()) == "sha256:" + hashlib.sha256(text.encode()).hexdigest()
        assert s.canonical() == text


def test_sr004_edits_refused(day: fx.Grid, evening: fx.Window) -> None:
    text = receipt(day, evening)
    edited = text.replace('"deficiency":500', '"deficiency":499', 1)
    variants: list[str | bytes] = [
        edited,
        "﻿" + text,
        json.dumps(json.loads(text), indent=1),
        text.encode() + b"\xff",
        text + "\n",
    ]
    for received in variants:
        with pytest.raises(fx.Error) as refused:
            fx.Settlement.from_canonical(received, "Europe/Berlin")
        assert refused.value.kind == "receipt", (received[:20], refused.value)
    with pytest.raises(fx.Error) as refused:
        fx.Settlement.from_canonical(edited, "Europe/Berlin")
    assert refused.value.path == "lines[0].deficiency"


# SR-007: the UFTP reader says it verifies nothing.


def test_sr007_unverified_is_stated() -> None:
    assert uftp.__doc__ is not None and "no signature" in uftp.__doc__
    guide = Path(__file__).parents[2] / "site/content/docs/python.md"
    if guide.exists():  # the sdist has no site
        assert "No signature is checked" in guide.read_text()
