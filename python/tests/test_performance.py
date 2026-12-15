"""measure-performance/SR-001, measure-performance/SR-002, measure-performance/SR-003."""

import hashlib
import json
import runpy
import sys
from pathlib import Path
from typing import Any

import pytest

MODULE = Path(__file__).resolve().parents[2] / "tools/performance.py"
perf = runpy.run_path(str(MODULE))


def sample(**changes: Any) -> dict[str, Any]:
    median = changes.get("median_ns", 100)
    tail = changes.get("p95_ns", median)
    row = dict(
        median_ns=median,
        p95_ns=tail,
        peak_bytes=100,
        raw_ns=[median] * 28 + [tail] * 2,
        answer="known",
        loops=1,
    )
    row.update(changes)
    return {
        "lock": "same",
        "environment": {"host": "local"},
        "results": {"job": [row.copy() for _ in range(3)]},
    }


def test_performance_review(tmp_path: Path) -> None:
    ref = tmp_path / "ref.json"
    ref.write_text(json.dumps(sample()))
    approved = hashlib.sha256(ref.read_bytes()).hexdigest()

    def compare(candidate: dict[str, Any]) -> str:
        return str(perf["review"](ref, approved, candidate)["job"])

    assert compare(sample()) == "ok"
    for metric, n in [("median_ns", 11), ("peak_bytes", 16), ("p95_ns", 16)]:
        assert compare(sample(**{metric: 100 + n})) == "repeat: " + metric
    assert compare(sample(answer="changed")).startswith("failed")
    assert compare(sample(raw_ns=[0] * 29)).startswith("inconclusive")
    for bad in (sample(raw_ns=[200] * 30), sample(loops=0), sample(peak_bytes=-1)):
        assert compare(bad).startswith("inconclusive")
    other = sample()
    other["lock"] = "changed"
    assert "inconclusive" in perf["review"](ref, approved, other)["report"]
    other = sample()
    other["environment"]["host"] = "another"
    assert "inconclusive" in perf["review"](ref, approved, other)["report"]
    other = sample()
    other["results"]["job"][0] = sample(median_ns=140)["results"]["job"][0]
    assert compare(other).startswith("inconclusive")
    ref.write_text(json.dumps(sample(median_ns=130)))
    with pytest.raises(ValueError, match="unapproved"):
        compare(sample())


@pytest.mark.skipif(sys.platform not in ("darwin", "linux"), reason="POSIX workers")
def test_worker_limits() -> None:
    isolated = perf["isolated"]
    failure = isolated("grid/527040", True, 0)
    assert failure == {"error": "timeout"}
    report = sample()
    report["results"]["job"][0] = failure
    assert perf["compare"](sample(), report)["job"].startswith("failed")
    assert isolated("read/8", True, 10)["peak_bytes"] > 0
    if sys.platform == "darwin":
        assert "requires Linux" in isolated("bytes/100663297", True, 10)["error"]
