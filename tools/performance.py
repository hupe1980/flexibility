"""Measure isolated binding jobs. Reports go to stdout."""

import argparse
import datetime as dt
import hashlib
import importlib.metadata
import json
import math
import platform
import statistics
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
STAGES = [
    "baseline",
    "settle",
    "write",
    "digest",
    "read",
    "diff-first",
    "diff-last",
    "diff-equal",
]
JOBS = (
    [f"{stage}/{size}" for size in (8, 92, 96, 100) for stage in STAGES]
    + [
        f"xofy-{kind}/{n}"
        for n in (10, 90, 366)
        for kind in ("none", "additive", "ratio")
    ]
    + [
        f"{stage}/{n}"
        for n in (1, 100, 1000)
        for stage in ("aggregate", "headroom", "split", "violation")
    ]
    + [
        f"{stage}/{n}"
        for n in (8, 96)
        for stage in ("construct", "numpy", "pandas", "polars")
    ]
    + ["xofy-refuse/10", "batch/1000"]
)
STRESS = ["grid/527040", "bad-row/527040"] + [
    f"bytes/{96 * 1024**2 + i}" for i in (-1, 0, 1)
]
LIMIT = 4 * 1024**3
METRICS = {"median_ns": 1.10, "p95_ns": 1.15, "peak_bytes": 1.15}


def sha(data):
    return hashlib.sha256(data).hexdigest()


def workload(job, fx):
    stage, size = job.split("/")
    size = int(size)
    point = fx.MeasurementPoint.CONNECTION_POINT
    if stage == "bytes":
        raw = b" " * size
        return lambda: refusal(
            lambda: fx.Settlement.from_canonical(raw, "UTC")
        ), "receipt"
    if stage in ("grid", "bad-row"):
        g = fx.Grid("2026-01-01T00:00:00Z", size, isp_minutes=1, zone="UTC")
    elif stage.startswith("xofy"):
        g = fx.Grid.day("2026-12-01", "UTC", isp_minutes=15)
        history = [
            fx.PowerSeries.filled(
                fx.Grid.day(g.date - dt.timedelta(days=i), "UTC", isp_minutes=15), 4000
            )
            for i in range(1, size + 1)
        ]
        a = fx.baseline.Adjustment
        adjustments = {
            "xofy-none": a.none(),
            "xofy-additive": a.additive(window=4, gap=1, cap=500),
            "xofy-ratio": a.ratio(window=4, gap=1, cap_percent=20),
            "xofy-refuse": a.none(),
        }
        actual = fx.PowerSeries.filled(g, 6000)
        event = g.slice(69, 76).span

        def compute():
            return fx.baseline.xofy(
                g, event, history, actual, x=5, y=size, adjustment=adjustments[stage]
            )

        if stage == "xofy-refuse":
            history[0] = fx.PowerSeries.filled(
                fx.Grid(
                    g.start - dt.timedelta(hours=23), 96, isp_minutes=15, zone="UTC"
                ),
                4000,
            )
            return lambda: refusal(compute), "method"
        b = compute()
        expected = {"xofy-none": 4000, "xofy-additive": 4500, "xofy-ratio": 4800}[stage]
        if [v.watts for v in b.series.values] != [
            expected
        ] * 8 or b.derivation.days != [s.grid.date for s in history[:5]]:
            raise ValueError("history result changed")
        return compute, str(b.digest())
    else:
        date = {92: "2026-03-29", 100: "2026-10-25"}.get(
            size if stage in STAGES else 96, "2026-12-01"
        )
        g = fx.Grid.day(date, "Europe/Berlin", isp_minutes=15)
    who = fx.Provenance("agr", "synthetic", g.start)
    if stage in ("aggregate", "split", "headroom", "violation"):
        device = fx.EnergyEnvelope(fx.Envelope.unbounded(g), "0 Wh")
        plan = fx.Schedule(fx.PowerSeries.filled(g, 1), who)
        devices = [device] * size
        splits = [(device, plan)] * size
        pool = fx.Schedule(fx.PowerSeries.filled(g, size), who)
        if stage == "aggregate":
            op = lambda: fx.pool.aggregate(devices, who)
            if not op().is_exact:
                raise ValueError("expected exact aggregate")
        elif stage == "headroom":
            op = lambda: [d.steady_headroom(plan, g.span) for d in devices]
            if any(v is None for v in op()):
                raise ValueError("missing headroom")
        else:
            if stage == "violation":
                splits[-1] = (
                    device,
                    fx.Schedule(fx.PowerSeries(g, [1] * 95 + [0]), who),
                )
            op = lambda: fx.pool.check_split(pool, splits)
            if op().fits != (stage == "split"):
                raise ValueError("split result changed")
        return op, job
    if size == 8:
        case = json.loads((ROOT / "vectors/evening.json").read_bytes())
        m = fx.PowerSeries(g, case["measured"])
        actual = m.slice(69, 76)
        order = fx.DeviationSeries(actual.grid, case["ordered"])
        baseline = lambda: fx.baseline.mbma(m, actual.grid.span, n=4, gap=1)
    else:
        actual = fx.PowerSeries.filled(g, 4000)
        plan = fx.Schedule(actual, who)
        order = fx.DeviationSeries.filled(g, -500)
        baseline = lambda: fx.baseline.schedule(plan, g.span)
    b = baseline()
    settle = lambda: fx.settle(b, actual, order, measured_at=point)
    s = settle()
    raw = s.canonical().encode()
    if size == 8 and raw != (ROOT / "vectors/evening.receipt.json").read_bytes():
        raise ValueError("evening changed")
    if size != 8 and (
        s.delivered.watt_seconds != 0
        or s.deficiency.watt_seconds != 500 * g.count * g.isp_minutes * 60
    ):
        raise ValueError("totals changed")
    if stage == "bad-row":
        left, sep, right = raw.rpartition(b'"deficiency":500')
        if not sep:
            raise ValueError("missing row")
        bad = left + b'"deficiency":501' + right
        return lambda: refusal(
            lambda: fx.Settlement.from_canonical(bad, "UTC")
        ), "receipt"
    read = lambda: fx.Settlement.from_canonical(raw, "UTC")
    if s.diff(read()) is not None:
        raise ValueError("read-back differs")
    values = [w.watts for w in actual.values]
    jobs = {
        "baseline": baseline,
        "settle": settle,
        "write": s.canonical,
        "digest": s.digest,
        "read": read,
        "grid": read,
        "construct": lambda: fx.PowerSeries(actual.grid, values),
        "batch": lambda: [s.digest() for _ in range(size)],
    }
    if stage.startswith("diff"):
        other = read()
        if stage != "diff-equal":
            index = 0 if stage == "diff-first" else -1
            values[index] += 1
            other = fx.settle(
                b, fx.PowerSeries(actual.grid, values), order, measured_at=point
            )
            if s.diff(other).label.isp != list(actual.grid.numbers)[index]:
                raise ValueError("wrong difference")
        return lambda: s.diff(other), sha(raw)
    if stage in ("numpy", "pandas", "polars"):
        convert = getattr(actual, "to_" + stage)
        frame = convert()
        if stage == "polars":
            if frame["isp"].to_list() != list(actual.grid.numbers):
                raise ValueError("ISP numbers")
            frame = frame["watts"]
        if list(frame) != values:
            raise ValueError("frame changed")
        return convert, sha(raw)
    return jobs[stage], sha(raw)


def refusal(op):
    try:
        op()
    except ValueError as exc:
        return exc.kind
    raise ValueError("expected refusal")


def worker(job, quick):
    import resource

    if job in STRESS:
        if not sys.platform.startswith("linux"):
            raise RuntimeError("stress requires Linux RLIMIT_AS")
        resource.setrlimit(resource.RLIMIT_AS, (LIMIT, LIMIT))
    start = time.perf_counter_ns()
    import flexibility as fx

    cold = time.perf_counter_ns() - start
    op, answer = workload(job, fx)
    if answer in ("method", "receipt") and op() != answer:
        raise ValueError("wrong refusal")
    setup = time.perf_counter_ns() - start - cold

    def batch(n):
        start = time.perf_counter_ns()
        for _ in range(n):
            op()
        return time.perf_counter_ns() - start

    loops = 1
    if not quick and job not in STRESS:
        while batch(loops) < 100_000_000:
            loops *= 2
        for _ in range(5):
            batch(loops)
    samples = [batch(loops) for _ in range(1 if job in STRESS else 3 if quick else 30)]
    median = statistics.median(samples) / loops
    return {
        "answer": answer,
        "loops": loops,
        "raw_ns": samples,
        "median_ns": median,
        "p95_ns": sorted(samples)[math.ceil(0.95 * len(samples)) - 1] / loops,
        "jobs_per_second": 1e9 / median,
        "import_ns": cold,
        "setup_ns": setup,
        "peak_bytes": resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
        * (1 if sys.platform == "darwin" else 1024),
    }


def isolated(job, quick, timeout):
    cmd = [sys.executable, __file__, "worker", job] + (["--quick"] if quick else [])
    try:
        p = subprocess.run(
            cmd, check=False, capture_output=True, text=True, timeout=timeout
        )
    except subprocess.TimeoutExpired:
        return {"error": "timeout"}
    if p.returncode:
        return {
            "error": p.stderr.strip().splitlines()[-1]
            if p.stderr
            else f"exit {p.returncode}"
        }
    return json.loads(p.stdout)


def run(quick, jobs, build):
    import flexibility as fx

    timeout = 120
    packages = {}
    for name in ("numpy", "pandas", "polars"):
        try:
            packages[name] = importlib.metadata.version(name)
        except importlib.metadata.PackageNotFoundError:
            packages[name] = None
    env = {
        "packages": packages,
        "compiler": subprocess.check_output(
            ["rustc", "-V"], cwd=ROOT, text=True
        ).strip(),
        "host": platform.node(),
        "cpu": platform.processor(),
        "platform": platform.platform(),
        "python": sys.version,
        "build": build,
        "workers": 1,
        "quick": quick,
        "timeout_s": timeout,
        "stress_limit_bytes": LIMIT,
        "protocol": sha(Path(__file__).read_bytes()),
        "vectors": (ROOT / "tools/vectors.sha256").read_text().strip(),
    }
    results = {job: [] for job in jobs}
    for _ in range(1 if quick else 3):
        for job in jobs:
            results[job].append(isolated(job, quick, timeout))
    return {
        "environment": env,
        "version": fx.__version__,
        "lock": sha((ROOT / "Cargo.lock").read_bytes()),
        "extension": sha(Path(fx._native.__file__).read_bytes()),
        "dirty": bool(
            subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT)
        ),
        "revision": subprocess.check_output(
            ["git", "rev-parse", "HEAD"], cwd=ROOT, text=True
        ).strip(),
        "results": results,
    }


def valid_sample(row):
    """Recompute timing summaries before trusting a worker's report."""
    times = row.get("raw_ns")
    loops = row.get("loops")
    return (
        isinstance(times, list)
        and len(times) == 30
        and all(type(t) is int and 0 < t < 2**63 for t in times)
        and type(loops) is int
        and 0 < loops < 2**63
        and type(row.get("peak_bytes")) is int
        and row["peak_bytes"] > 0
        and isinstance(row.get("answer"), str)
        and bool(row["answer"])
        and row.get("median_ns") == statistics.median(times) / loops
        and row.get("p95_ns") == sorted(times)[28] / loops
    )


def compare(ref, new):
    a, b = ref["results"], new["results"]
    if (
        ref["environment"] != new["environment"]
        or ref["environment"].get("quick")
        or ref["lock"] != new["lock"]
        or a.keys() != b.keys()
        or not a
    ):
        return {"report": "inconclusive: match environment and jobs"}
    findings = {}
    for job, old in a.items():
        fresh = b[job]
        rows = old + fresh
        if any("error" in r for r in rows):
            findings[job] = "failed: inspect worker errors"
        elif (
            len(old) != 3
            or len(fresh) != 3
            or job in STRESS
            or not all(valid_sample(r) for r in rows)
        ):
            findings[job] = "inconclusive: require three complete warm runs"
        elif len({r["answer"] for r in rows}) != 1:
            findings[job] = "failed: changed answer"
        else:
            for group in (old, fresh):
                med = [r["median_ns"] for r in group]
                if max(med) - min(med) > 0.05 * statistics.median(med):
                    findings[job] = "inconclusive: unstable, rerun on an idle host"
                    break
            else:
                flags = [
                    k
                    for k, factor in METRICS.items()
                    if sum(y[k] > x[k] * factor for x, y in zip(old, fresh)) >= 2
                ]
                findings[job] = "repeat: " + ", ".join(flags) if flags else "ok"
    return findings


def review(path, approved, new):
    raw = Path(path).read_bytes()
    if sha(raw) != approved:
        raise ValueError("unapproved reference")
    return compare(json.loads(raw), new)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="action", required=True)
    for name in ("run", "worker"):
        sub = commands.add_parser(name)
        sub.add_argument("--quick", action="store_true")
        if name == "worker":
            sub.add_argument("job", choices=JOBS + STRESS)
        else:
            sub.add_argument("--job", action="append", choices=JOBS)
            sub.add_argument("--stress", action="store_true")
            sub.add_argument("--build", default="development")
    sub = commands.add_parser("compare")
    sub.add_argument("reference")
    sub.add_argument("candidate")
    sub.add_argument("--approved", required=True)
    args = parser.parse_args()
    if args.action == "worker":
        print(json.dumps(worker(args.job, args.quick)))
    elif args.action == "run":
        result = run(
            args.quick, (args.job or JOBS) + (STRESS if args.stress else []), args.build
        )
        print(json.dumps(result, sort_keys=True, indent=2))
        sys.exit(
            int(
                any(
                    "error" in row
                    for group in result["results"].values()
                    for row in group
                )
            )
        )
    else:
        try:
            result = review(
                args.reference,
                args.approved,
                json.loads(Path(args.candidate).read_bytes()),
            )
        except (OSError, ValueError, TypeError, KeyError, AttributeError) as exc:
            sys.exit(f"Invalid report: {exc}")
        print(json.dumps(result, indent=2))
        sys.exit(int(any(v != "ok" for v in result.values())))
