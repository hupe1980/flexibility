"""Independent reference for the positive revision 1 quarter-hour cases.

Uses only the Python standard library and the rules in the Baselines and
Settlement guides. The supplied UTC grid fixes the instants even on DST days.
"""

import hashlib
import json
from datetime import UTC, datetime, timedelta
from zoneinfo import ZoneInfo

SECONDS = 900


def _digest(document):
    # All profile keys are ASCII and all numbers are exact integers.
    data = json.dumps(
        document, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    )
    return "sha256:" + hashlib.sha256(data.encode("utf-8")).hexdigest()


def _series_digest(grid, kind, watts):
    return _digest(
        {"grid": grid, "profile": f"flexibility.{kind}-series@1", "watts": watts}
    )


def nearest(n, d):
    magnitude = (2 * abs(n) + d) // (2 * d)
    return -magnitude if n < 0 else magnitude


def _xofy(case):
    grid, history = case["grid"], case["history"]
    x, y = case["x"], case["y"]
    count = grid["count"]
    start = case["first"] - grid["first"]
    end = start + len(case["ordered"])
    if case["method"] != "xofy@1" or grid["isp"] != "PT15M":
        raise ValueError("unsupported case")
    if not (0 <= start < end <= count == len(case["measured"])):
        raise ValueError("invalid event or measurement length")
    if not (1 <= x <= y == len(history) <= 366):
        raise ValueError("invalid history count")

    zone = ZoneInfo(case["zone"])

    def local_grid(timestamp):
        instant = datetime.fromisoformat(timestamp)
        if instant.tzinfo is None:
            raise ValueError("missing offset")
        utc = instant.astimezone(UTC)
        slots = [
            (utc + timedelta(minutes=15 * i)).astimezone(zone) for i in range(count)
        ]
        return slots[0].date(), [slot.time() for slot in slots]

    target, times = local_grid(grid["start"])
    seen = set()
    ranked = []
    for day in history:
        date, clocks = local_grid(day["start"])
        if (
            date >= target
            or date in seen
            or clocks != times
            or len(day["watts"]) != count
        ):
            raise ValueError("incomparable history")
        seen.add(date)
        ranked.append((sum(day["watts"][start:end]), date, day))
    selected = sorted(ranked, reverse=True)[:x]

    def mean(i):
        return nearest(sum(day["watts"][i] for _, _, day in selected), x)

    base = [mean(i) for i in range(start, end)]
    derivation = {"days": [date.isoformat() for _, date, _ in selected]}
    adj = case["adjustment"]
    if adj == "none":
        return base, derivation

    size = adj["window"]
    stop = start - adj["gap"]
    if not 0 <= stop - size < stop <= start:
        raise ValueError("invalid pre-event window")
    actual = sum(case["measured"][stop - size : stop])
    expected = sum(mean(i) for i in range(stop - size, stop))
    if adj["kind"] == "additive":
        shift = nearest(actual - expected, size)
        cap = adj["cap"]
        if cap is not None:
            if cap < 0:
                raise ValueError("negative additive cap")
            shift = min(cap, max(-cap, shift))
        derivation["additive"] = shift
        return [w + shift for w in base], derivation
    elif adj["kind"] == "ratio":
        cap = adj["cap_percent"]
        if expected <= 0 or cap < 0:
            raise ValueError("invalid ratio")
        low, high = max(0, 100 - cap), 100 + cap
        n, d = actual, expected
        if 100 * n < low * d:
            n, d = low, 100
        elif 100 * n > high * d:
            n, d = high, 100
        derivation["ratio"] = [n, d]
        return [nearest(w * n, d) for w in base], derivation
    else:
        raise ValueError("unknown adjustment")


def _baseline(case, start, stop, event, grid):
    day, measured = case["grid"], case["measured"]
    method = case["method"]
    parameters = {"event": event}
    if method == "mbma@1":
        n, gap = case["n"], case["gap"]
        end = start - gap
        if n < 1 or gap < 0 or end < n:
            raise ValueError("invalid or incomplete MBMA history")
        watts = [nearest(sum(measured[end - n : end]), n)] * (stop - start)
        parameters.update(n=n, gap=gap)
        derivation = {"isps": [end - n + 1, end]}
        inputs = {"measured": _series_digest(day, "power", measured)}
    elif method in ("schedule@1", "dprognosis@1"):
        if len(case["schedule"]) != day["count"]:
            raise ValueError("incomplete schedule")
        watts = case["schedule"][start:stop]
        derivation = {"declared": case["provenance"]}
        inputs = {
            "declared": _digest(
                {
                    "profile": "flexibility.schedule@1",
                    "provenance": case["provenance"],
                    "series": {"grid": day, "watts": case["schedule"]},
                }
            )
        }
    elif method == "xofy@1":
        watts, derivation = _xofy(case)
        parameters.update(x=case["x"], y=case["y"], adjustment=case["adjustment"])
        inputs = {
            "history": _digest(
                {
                    "profile": "flexibility.history@1",
                    "days": [
                        {"grid": dict(day, start=h["start"]), "watts": h["watts"]}
                        for h in sorted(case["history"], key=lambda h: h["start"])
                    ],
                }
            )
        }
        if case["adjustment"] != "none":
            inputs["same_day"] = _series_digest(day, "power", measured)
    else:
        raise ValueError("unsupported method")
    return {
        "derivation": derivation,
        "inputs": inputs,
        "method": method,
        "parameters": parameters,
        "profile": "flexibility.baseline@1",
        "series": {"grid": grid, "watts": watts},
    }


def calculate(case):
    day, measured, ordered = case["grid"], case["measured"], case["ordered"]
    first = case["first"]
    start = first - 1
    stop = start + len(ordered)
    if day["isp"] != "PT15M" or day["first"] != 1 or start < 0:
        raise ValueError("expected a day numbered from 1 with 15-minute ISPs")
    if len(measured) != day["count"] or not ordered or stop > len(measured):
        raise ValueError("incomplete day or invalid event")

    origin = datetime.strptime(day["start"], "%Y-%m-%dT%H:%M:%SZ")

    def boundary(index):
        return (origin + timedelta(seconds=index * SECONDS)).isoformat() + "Z"

    event = {"from": boundary(start), "until": boundary(stop)}
    grid = dict(day, start=event["from"], first=first, count=len(ordered))
    baseline = _baseline(case, start, stop, event, grid)
    actual = measured[start:stop]
    lines = []
    for isp, (watts, order, base) in enumerate(
        zip(actual, ordered, baseline["series"]["watts"], strict=True), first
    ):
        deviation = watts - base
        direction = (order > 0) - (order < 0)
        along = deviation * direction
        lines.append(
            {
                "actual": watts,
                "baseline": base,
                "deficiency": max(0, abs(order) - along),
                "delivered": direction * min(abs(order), max(0, along)),
                "deviation": deviation,
                "isp": isp,
                "ordered": order,
            }
        )

    settlement = {
        "grid": grid,
        "inputs": {
            "actual": _series_digest(grid, "power", actual),
            "ordered": _series_digest(grid, "deviation", ordered),
            "baseline": _digest(baseline),
        },
        "lines": lines,
        "measured_at": case["point"],
        "method": case["method"],
        "profile": "flexibility.settlement@1",
        "totals": {
            "deficiency_ws": SECONDS * sum(line["deficiency"] for line in lines),
            "delivered_ws": SECONDS * sum(line["delivered"] for line in lines),
        },
    }
    return baseline, settlement
