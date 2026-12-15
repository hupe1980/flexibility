"""Read local evidence without deriving any missing input from the received receipt."""

import json
import re
from typing import Any

from . import (
    DeviationSeries,
    Grid,
    MeasurementPoint,
    PowerSeries,
    Provenance,
    Schedule,
    Settlement,
    baseline,
    settle,
)

MAX_BYTES = 4 * 1024 * 1024


class Missing(ValueError):
    """A required field is absent. Only schema-defined names go in this error."""


def _unique(items: list[tuple[str, Any]]) -> dict[str, Any]:
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("duplicate key")
    return result


def decode(raw: bytes) -> dict[str, Any]:
    if len(raw) > MAX_BYTES:
        raise ValueError("input too large")
    obj = json.loads(raw.decode("utf-8"), object_pairs_hook=_unique)
    if not isinstance(obj, dict):
        raise ValueError("expected an object")
    return obj


def _fields(obj: Any, keys: str) -> None:
    if not isinstance(obj, dict) or obj.keys() - set(keys.split()):
        raise ValueError("unexpected field")
    for key in keys.split():
        if key not in obj:
            raise Missing(key)


def _number(value: Any) -> int:
    if type(value) is not int or abs(value) > 2**53:
        raise ValueError("expected an exact integer")
    return value


def _text(value: Any) -> str:
    if not isinstance(value, str):
        raise ValueError("expected text")
    return value


def _watts(values: Any) -> list[int]:
    if not isinstance(values, list) or not values:
        raise ValueError("expected a nonempty series")
    return [_number(v) for v in values]


def _adjustment(obj: Any) -> baseline.Adjustment:
    if obj == "none":
        return baseline.Adjustment.none()
    if not isinstance(obj, dict) or obj.get("kind") not in ("additive", "ratio"):
        raise ValueError("invalid adjustment")
    ratio = obj["kind"] == "ratio"
    _fields(obj, "kind window gap " + ("cap_percent" if ratio else "cap"))
    window, gap = _number(obj["window"]), _number(obj["gap"])
    if ratio:
        return baseline.Adjustment.ratio(
            window=window, gap=gap, cap_percent=_number(obj["cap_percent"])
        )
    cap = obj["cap"]
    return baseline.Adjustment.additive(
        window=window, gap=gap, cap=None if cap is None else _number(cap)
    )


def calculate(case: dict[str, Any]) -> tuple[baseline.Baseline, Settlement]:
    """Rebuild the baseline and settle on the recipient's grid and measurement point."""
    if "method" not in case:
        raise Missing("method")
    method = _text(case["method"])
    extra = {
        "mbma@1": "n gap",
        "xofy@1": "x y adjustment history",
        "schedule@1": "schedule provenance",
        "dprognosis@1": "schedule provenance",
    }
    if method not in extra:
        raise ValueError("unknown method")
    _fields(case, "method grid zone first ordered measured point " + extra[method])
    g = case["grid"]
    _fields(g, "start isp first count")
    duration = re.fullmatch(r"PT([1-9][0-9]{0,3})M", _text(g["isp"]))
    if not duration:
        raise ValueError("expected whole minutes")
    zone = _text(case["zone"])
    grid = Grid(
        _text(g["start"]),
        _number(g["count"]),
        first=_number(g["first"]),
        isp_minutes=int(duration[1]),
        zone=zone,
    )
    measured = PowerSeries(grid, _watts(case["measured"]))
    first = _number(case["first"])
    order = _watts(case["ordered"])
    actual = measured.slice(first, first + len(order) - 1)
    event = actual.grid.span
    point = case["point"]
    if point == "connection-point":
        at = MeasurementPoint.CONNECTION_POINT
    else:
        _fields(point, "device")
        at = MeasurementPoint.device(_text(point["device"]))
    if method == "mbma@1":
        base = baseline.mbma(measured, event, n=_number(case["n"]), gap=_number(case["gap"]))
    elif method == "xofy@1":
        days = case["history"]
        if not isinstance(days, list) or len(days) > 366:
            raise ValueError("invalid history")
        history = []
        for day in days:
            _fields(day, "start watts")
            previous = Grid(
                _text(day["start"]),
                grid.count,
                isp_minutes=grid.isp_minutes,
                first=grid.first,
                zone=zone,
            )
            history.append(PowerSeries(previous, _watts(day["watts"])))
        base = baseline.xofy(
            grid,
            event,
            history,
            measured,
            x=_number(case["x"]),
            y=_number(case["y"]),
            adjustment=_adjustment(case["adjustment"]),
        )
    else:
        p = case["provenance"]
        _fields(p, "issuer reference issued_at")
        who = Provenance(_text(p["issuer"]), _text(p["reference"]), _text(p["issued_at"]))
        plan = Schedule(PowerSeries(grid, _watts(case["schedule"])), who)
        declare = baseline.schedule if method == "schedule@1" else baseline.dprognosis
        base = declare(plan, event)
    return base, settle(base, actual, DeviationSeries(actual.grid, order), measured_at=at)
