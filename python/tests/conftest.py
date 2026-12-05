"""Shared fixtures: the crate's examples' day in Berlin and its parties."""

from __future__ import annotations

import pytest

import flexibility as fx


@pytest.fixture
def day() -> fx.Grid:
    """1 December 2026 in Berlin, 96 quarter hours."""
    return fx.Grid.day("2026-12-01", "Europe/Berlin", isp_minutes=15)


@pytest.fixture
def evening(day: fx.Grid) -> fx.Window:
    """17:00 to 19:00 local, ISPs 69–76."""
    return day.window("17:00", "19:00")


@pytest.fixture
def dso(day: fx.Grid) -> fx.Provenance:
    return fx.Provenance("dso.example", "order-42", day.local("12:00"))
