"""Offline inspection, comparison and replay of flexibility receipts."""

import argparse
import json
import sys
from pathlib import Path
from typing import Any, BinaryIO, Never

from . import Deviation, Difference, Digest, Error, Power, Settlement
from ._case import MAX_BYTES, Missing, calculate, decode

CODES = {
    "consistent": 0,
    "equal": 0,
    "replayed": 0,
    "different": 1,
    "invalid": 2,
    "incomplete": 3,
    "error": 4,
}


class Usage(Exception):
    pass


class Parser(argparse.ArgumentParser):
    def error(self, message: str) -> Never:
        # argparse errors can echo arbitrary filenames and private values.
        raise Usage


def _read(stream: BinaryIO) -> bytes:
    data = stream.read(MAX_BYTES + 1)
    if len(data) > MAX_BYTES:
        raise ValueError("input exceeds limit")
    return data


def _load(path: str) -> bytes:
    if path == "-":
        return _read(sys.stdin.buffer)
    with Path(path).open("rb") as stream:
        return _read(stream)


def _difference(diff: Difference, received: Settlement) -> dict[str, Any]:
    result: dict[str, Any] = {"field": diff.field or diff.kind, "kind": diff.kind}
    label = diff.label
    if label is not None:
        display = received.grid.label(label.isp)
        if display is not None:
            result.update(
                isp=display.isp, start=display.start.isoformat(), end=display.end.isoformat()
            )
    for name, value in (("ours", diff.ours), ("theirs", diff.theirs)):
        if isinstance(value, Power | Deviation):
            result[name + "_w"] = value.watts
    return result


def _audit(args: argparse.Namespace, report: dict[str, Any]) -> tuple[str, str]:
    raw = _load(args.receipt)
    received = Settlement.from_canonical(raw, args.zone)
    digest = Digest.of(raw)
    expected = Digest(args.expected) if args.expected is not None else None
    local = base = None
    missing = None
    if args.job == "compare":
        local = Settlement.from_canonical(_load(args.other), args.zone)
        report["other_checks"] = local.check_inputs()
    elif args.job == "replay":
        if args.case is None:
            missing = "--case"
        else:
            try:
                base, local = calculate(decode(_load(args.case)))
            except Missing as exc:
                missing = str(exc)
    checks = received.check_inputs(baseline=base)
    if expected is not None:
        checks["receipt"] = digest == expected
    report.update(
        method=received.method,
        checks=checks,
        digest=str(digest),
        delivered_ws=received.delivered.watt_seconds,
        delivered_up_ws=received.delivered_up.watt_seconds,
        delivered_down_ws=received.delivered_down.watt_seconds,
        deficiency_ws=received.deficiency.watt_seconds,
    )
    if missing:
        report["missing"] = missing
        if False not in checks.values():
            return "incomplete", f"Supply {missing} with the original local inputs."
    if local is not None:
        # The first argument is ours in compare. Replay uses local evidence as ours.
        diff = received.diff(local) if args.job == "compare" else local.diff(received)
        if diff is not None:
            report["difference"] = _difference(diff, received)
            return "different", "Compare the indicated field with the original records."
    for side in ("checks", "other_checks"):
        for key, match in report.get(side, {}).items():
            if match is False:
                report["difference"] = {"kind": "commitment", "field": key, "side": side}
                return "different", f"Check the {key} digest against its source."
    if args.job == "replay":
        return "replayed", "Local settlement agrees. Verify issuer and meter accuracy separately."
    if args.job == "compare":
        return "equal", "Receipts agree. Replay with local inputs to check source evidence."
    return (
        "consistent",
        "Arithmetic and row digests agree. Replay with local inputs to check the baseline.",
    )


def main(argv: list[str] | None = None) -> int:
    args = sys.argv[1:] if argv is None else argv
    parser = Parser(
        prog="flexibility",
        description="Audit exact receipts offline. Each input is at most 4 MiB. Use - for stdin.",
        allow_abbrev=False,
    )
    parser.add_argument("job", choices=["inspect", "compare", "replay"])
    parser.add_argument("receipt", help="exact receipt bytes, without a final newline")
    parser.add_argument("other", nargs="?", help="second receipt for compare")
    parser.add_argument("--case", help="local input JSON for replay")
    parser.add_argument("--zone", default="UTC", help="display zone (default UTC)")
    parser.add_argument("--expected", help="trusted sha256: digest of first receipt")
    parser.add_argument("--json", action="store_true", help="emit one machine-readable result")
    report: dict[str, Any] = {"profile": "flexibility.audit@1", "operation": None}
    try:
        opts = parser.parse_args(args)
        report["operation"] = opts.job
        if (
            (opts.other is not None) != (opts.job == "compare")
            or (opts.case is not None and opts.job != "replay")
            or [opts.receipt, opts.other, opts.case].count("-") > 1
        ):
            raise Usage
        status, message = _audit(opts, report)
    except Usage:
        status, message = "error", "Check arguments with flexibility --help. Use stdin only once."
    except OSError:
        status, message = "error", "Check file paths and read permissions."
    except Error as exc:
        # Native refusal paths contain input locations. Do not print received values.
        report["rule"] = exc.kind
        status, message = "invalid", f"Check {exc.kind}, grid, units and exact receipt bytes."
    except (ValueError, TypeError, OverflowError, RecursionError):
        status, message = (
            "invalid",
            "Check UTF-8, unique fields, integer units, digest and 4 MiB limit.",
        )
    report.update(outcome=status, message=message)
    if "--json" in args:
        print(json.dumps(report, sort_keys=True, allow_nan=False))
    else:
        stream = sys.stderr if status in ("invalid", "error") else sys.stdout
        print(f"{status.upper()}  {message}", file=stream)
        if "difference" in report:
            d = report["difference"]
            print("Field", d["field"])
            if "isp" in d:
                print(f"ISP {d['isp']}  {d['start']} to {d['end']}")
                print(f"Ours {d['ours_w']} W   Theirs {d['theirs_w']} W")
        if status == "consistent":
            up, down = report["delivered_up_ws"], report["delivered_down_ws"]
            delivered = f"{up} Ws and {down} Ws" if up and down else f"{up + down} Ws"
            print(
                f"{report['method']}  Delivered {delivered}  "
                f"Deficiency {report['deficiency_ws']} Ws",
                file=stream,
            )
        if "digest" in report:
            print(report["digest"], file=stream)
    return CODES[status]


if __name__ == "__main__":
    raise SystemExit(main())
