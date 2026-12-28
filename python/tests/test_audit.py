"""audit-receipts/SR-001 audit-receipts/SR-002 audit-receipts/SR-003 audit-receipts/SR-004
verify-settlement-inputs/SR-001 verify-settlement-inputs/SR-002
verify-settlement-inputs/SR-003 verify-settlement-inputs/SR-004"""

import io
import json
from pathlib import Path
from typing import Any

import pytest

import flexibility as fx
from flexibility import Digest, Settlement, baseline
from flexibility._case import MAX_BYTES, calculate, decode
from flexibility.cli import _read, main

V = Path(__file__).resolve().parents[2] / "vectors"


def receipt(case: str) -> str:
    return str(V / f"{case}.receipt.json")


def test_audit(capsys: pytest.CaptureFixture[str], tmp_path: Path) -> None:
    def run(code: int, *args: str) -> dict[str, Any]:
        assert main([*args, "--json"]) == code
        out = capsys.readouterr()
        assert not out.err
        assert "synthetic-" not in out.out
        return dict(json.loads(out.out))

    for case in V.glob("*.receipt.json"):
        path = str(case)
        assert run(0, "inspect", path)["checks"]["baseline"] is None
        report = run(0, "replay", path, "--case", str(V / (case.name.split(".")[0] + ".json")))
        assert report["outcome"] == "replayed"
        assert report["checks"]["baseline"]
    r = receipt("ours")
    assert run(0, "compare", r, r)["outcome"] == "equal"
    d = run(1, "compare", r, receipt("theirs"), "--zone", "Europe/Berlin")["difference"]
    assert d["isp"] == 71 and d["ours_w"] == 4500 and d["theirs_w"] == 4400
    assert "17:30:00+01:00" in d["start"]
    utc = run(1, "replay", r, "--case", str(V / "theirs.json"))["difference"]
    assert utc["ours_w"] == 4400 and "16:30:00+00:00" in utc["start"]
    assert run(3, "replay", r)["outcome"] == "incomplete"
    run(4, "compare", r)
    run(4, "inspect", str(tmp_path / "secret\nfile"))
    bad = tmp_path / "bad"
    bad.write_text('{"method":"mbma@1"}')
    assert run(3, "replay", r, "--case", str(bad))["missing"] == "grid"
    bad.write_bytes(Path(r).read_bytes() + b"\n")
    run(2, "inspect", str(bad))
    run(1, "inspect", r, "--expected", str(Digest.of(b"other")))
    assert run(0, "inspect", r, "--expected", str(Digest.of(Path(r).read_bytes())))["checks"][
        "receipt"
    ]
    raw = Path(r).read_bytes()
    for field, digest in json.loads(raw)["inputs"].items():
        bad.write_bytes(raw.replace(digest.encode(), str(Digest.of(b"changed")).encode()))
        result = run(1, "replay", str(bad), "--case", str(V / "ours.json"))
        assert result["checks"][field] is False and result["difference"]["field"] == field
    run(1, "compare", receipt("fold"), r)
    bad.write_bytes(raw.replace(b"settlement@1", b"settlement@2"))
    run(2, "inspect", str(bad))
    assert main(["inspect", "secret\nfile"]) == 4
    err = capsys.readouterr().err
    assert "secret" not in err and len(err.splitlines()) == 1


def test_bounded_input() -> None:
    stream = io.BytesIO(b"x" * (MAX_BYTES + 10))
    with pytest.raises(ValueError):
        _read(stream)
    assert stream.tell() == MAX_BYTES + 1
    assert _read(io.BytesIO(b"ok")) == b"ok"


def test_repeated_hour_and_privacy() -> None:
    case = decode((V / "fold.json").read_bytes())
    raw = Path(receipt("fold")).read_bytes()
    theirs = Settlement.from_canonical(raw, "Europe/Berlin")
    assert theirs.lines[0].label.start.hour == theirs.lines[4].label.start.hour
    assert theirs.lines[0].label.start.utcoffset() != theirs.lines[4].label.start.utcoffset()
    case["point"] = {"device": "different"}
    _, other = calculate(case)
    diff = other.diff(theirs)
    assert diff and diff.kind == "measurement_point"


def test_receipt_limits_and_redaction(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    with pytest.raises(ValueError, match="limit"):
        Settlement.from_canonical(bytes(96 * 1024**2 + 1), "UTC")
    raw = Path(receipt("fold")).read_bytes()
    original = Settlement.from_canonical(raw, "UTC")
    assert original.check_inputs()["ordered"]
    private = tmp_path / "private"
    case = decode((V / "fold.json").read_bytes())
    case["point"] = {"device": "private-id"}
    _, other = calculate(case)
    private.write_bytes(other.canonical().encode())
    assert main(["compare", receipt("fold"), str(private)]) == 1
    text = capsys.readouterr().out
    assert "measurement_point" in text and "private-id" not in text and "synthetic-" not in text
    private.write_bytes(private.read_bytes() + b"\n")
    assert main(["inspect", str(private), "--json"]) == 2
    text = capsys.readouterr().out
    assert "private-id" not in text and "lines" not in text
    private.write_bytes(bytes(MAX_BYTES + 1))
    assert main(["inspect", str(private)]) == 2
    assert main(["inspect", receipt("fold")]) == 0


def test_a_two_way_order_shows_both_directions(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    grid = fx.Grid("2026-12-01T00:00:00Z", 2, isp_minutes=15, zone="UTC")
    plan = fx.Schedule(
        fx.PowerSeries.filled(grid, "5 kW"), fx.Provenance("agr.example", "plan", grid.start)
    )
    settled = fx.settle(
        baseline.dprognosis(plan, grid.span),
        fx.PowerSeries(grid, ["2 kW", "8 kW"]),
        fx.DeviationSeries(grid, ["-3 kW", "3 kW"]),
        measured_at=fx.MeasurementPoint.CONNECTION_POINT,
    )
    path = tmp_path / "two-way.json"
    path.write_text(settled.canonical())
    assert main(["inspect", str(path)]) == 0
    assert "Delivered 2700000 Ws and -2700000 Ws" in capsys.readouterr().out
