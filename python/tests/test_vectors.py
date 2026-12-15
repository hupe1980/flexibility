"""publish-replay-vectors/SR-001 publish-replay-vectors/SR-002 publish-replay-vectors/SR-003
publish-replay-vectors/SR-004 publish-replay-vectors/SR-005"""

import hashlib
import json
import shutil
import subprocess
import sys
from pathlib import Path

import pytest

from flexibility._case import MAX_BYTES, decode

ROOT = Path(__file__).resolve().parents[2]


def test_pack(tmp_path: Path) -> None:
    tools = tmp_path / "tools"
    tools.mkdir()
    for name in ("check_vectors.py", "reference.py", "vectors.sha256"):
        shutil.copy(ROOT / "tools" / name, tools)
    folder = shutil.copytree(ROOT / "vectors", tmp_path / "vectors")

    def run(ok: bool, message: str) -> None:
        proc = subprocess.run(
            [sys.executable, str(tools / "check_vectors.py")], capture_output=True, text=True
        )
        assert (proc.returncode == 0) == ok, proc.stderr
        assert message in proc.stdout + proc.stderr

    run(True, "cases passed")
    path = folder / "evening.receipt.json"
    original = path.read_bytes()
    path.write_bytes(original + b"\n")
    run(False, "modified receipt")
    path.write_bytes(original)
    case = folder / "evening.json"
    raw = case.read_bytes()
    obj = json.loads(raw)
    obj["measured"][68] += 1
    case.write_text(json.dumps(obj))
    run(False, "ISP 69")
    case.write_bytes(raw)
    manifest = folder / "manifest.json"
    data = json.loads(manifest.read_bytes())
    del data["evening"]["origin"]
    manifest.write_text(json.dumps(data))
    run(False, "unapproved manifest")

    def approve() -> None:
        (tools / "vectors.sha256").write_text(
            "sha256:" + hashlib.sha256(manifest.read_bytes()).hexdigest()
        )

    approve()
    run(False, "missing synthetic origin")
    del data["evening"]
    manifest.write_text(json.dumps(data))
    approve()
    run(False, "unexpected or missing files")


def test_case_boundary() -> None:
    with pytest.raises(ValueError, match="duplicate"):
        decode(b'{"x":{"start":1,"start":2}}')
    with pytest.raises(ValueError, match="too large"):
        decode(b" " * (MAX_BYTES + 1))
    assert decode(b"{}") == {}


def test_reference_pack(tmp_path: Path) -> None:
    """cross-check-methods/SR-001 cross-check-methods/SR-002 cross-check-methods/SR-003
    cross-check-methods/SR-004 cross-check-methods/SR-005"""
    tools = tmp_path / "tools"
    tools.mkdir()
    for name in ("check_vectors.py", "reference.py", "vectors.sha256"):
        shutil.copy(ROOT / "tools" / name, tools)
    # Any accidental product import must fail even when testing an installed wheel.
    (tools / "flexibility.py").write_text("raise AssertionError('engine imported')")
    folder = shutil.copytree(ROOT / "vectors", tmp_path / "vectors")
    manifest = folder / "manifest.json"
    entries = json.loads(manifest.read_bytes())

    def run(message: str, ok: bool = False) -> None:
        proc = subprocess.run(
            [sys.executable, str(tools / "check_vectors.py"), "--reference-only"],
            capture_output=True,
            text=True,
        )
        assert (proc.returncode == 0) == ok, proc.stderr
        assert message in proc.stdout + proc.stderr

    def digest(path: Path) -> str:
        return "sha256:" + hashlib.sha256(path.read_bytes()).hexdigest()

    def approve() -> None:
        manifest.write_text(json.dumps(entries))
        (tools / "vectors.sha256").write_text(digest(manifest))

    run("10 positive cases passed across 4 methods. 2 refusals skipped", True)
    case = folder / "schedule.json"
    raw = case.read_bytes()
    case.write_bytes(b" " * (MAX_BYTES + 1))
    run("exceeds 4 MiB")
    case.write_bytes(raw)
    run("2 refusals skipped", True)
    case.write_bytes(b'{"first":1,' + raw[1:])
    run("duplicate key")
    case.write_bytes(raw.replace(b"schedule@1", b"schedule@2"))
    run("unsupported revision or method")
    case.write_bytes(raw)
    del entries["schedule"]["origin"]
    approve()
    run("missing synthetic origin")
    entries["schedule"]["origin"] = "synthetic"
    baseline = folder / "schedule.baseline.json"
    baseline.write_bytes(baseline.read_bytes() + b"\n")
    approve()
    run("modified baseline")
    entries["schedule"]["baseline"] = digest(baseline)
    approve()
    run("baseline differs at byte")
    del entries["schedule"]
    for path in folder.glob("schedule.*"):
        path.unlink()
    approve()
    run("incomplete revision 1 coverage")


def test_declared_slice() -> None:
    import runpy

    from flexibility._case import calculate

    reference = runpy.run_path(str(ROOT / "tools/reference.py"))["calculate"]
    for method in ("schedule", "dprognosis"):
        case = decode((ROOT / "vectors" / f"{method}.json").read_bytes())
        case.update(schedule=[1, 2, 4, 8, 16], first=2, ordered=[1, -2, 0])
        base, result = reference(case)
        assert base["series"]["watts"] == [2, 4, 8]
        native, receipt = calculate(case)
        assert json.loads(native.canonical()) == base
        assert json.loads(receipt.canonical()) == result
        case["schedule"][0] += 1
        changed, _ = reference(case)
        assert changed["series"] == base["series"]
        assert changed["inputs"] != base["inputs"]
