"""Verify the revision 1 replay pack against a separately retained manifest hash."""

import argparse
import hashlib
import json
import sys
from pathlib import Path
from zoneinfo import ZoneInfoNotFoundError

from reference import calculate as reference

ROOT = Path(__file__).resolve().parents[1]
MAX_BYTES = 4 * 1024**2
METHODS = {"mbma@1", "xofy@1", "schedule@1", "dprognosis@1"}
REFUSALS = {"out-of-range": "integer-range", "short-history": "method"}


def digest(raw):
    return "sha256:" + hashlib.sha256(raw).hexdigest()


def read(path):
    with path.open("rb") as stream:
        raw = stream.read(MAX_BYTES + 1)
    if len(raw) > MAX_BYTES:
        raise ValueError(f"{path.name} exceeds 4 MiB")
    return raw


def unique(items):
    result = dict(items)
    if len(result) != len(items):
        raise ValueError("duplicate key")
    return result


def decode(raw):
    obj = json.loads(raw.decode("utf-8"), object_pairs_hook=unique)
    if not isinstance(obj, dict):
        raise TypeError("expected an object")
    return obj


def compare(name, field, expected, actual):
    if actual == expected:
        return
    first = next(
        (i for i, (a, b) in enumerate(zip(expected, actual)) if a != b),
        min(len(expected), len(actual)),
    )
    detail = ""
    if field == "receipt":
        for a, b in zip(decode(expected)["lines"], decode(actual)["lines"]):
            if a != b:
                detail = f" at ISP {a['isp']}"
                break
    raise ValueError(f"{name} {field} differs at byte {first}{detail}")


def engine(raw, refusal):
    # The independent path must work without the installed product.
    from flexibility import Error
    from flexibility._case import calculate, decode

    case = decode(raw)
    if not refusal:
        base, result = calculate(case)
        checks = result.check_inputs(baseline=base)
        if not all(checks[k] for k in ("actual", "ordered", "baseline")):
            raise ValueError("input commitments differ")
        return base, result
    try:
        calculate(case)
    except Error as exc:
        rule = exc.kind
    except ValueError as exc:
        if str(exc) != "expected an exact integer":
            raise
        rule = "integer-range"
    else:
        raise ValueError("expected refusal")
    if rule != refusal:
        raise ValueError(f"wrong refusal {rule}")


def check(folder, approved, reference_only=False):
    raw = read(folder / "manifest.json")
    if digest(raw) != approved:
        raise ValueError("unapproved manifest")
    manifest = decode(raw)
    methods, refusals = set(), set()
    files = {"manifest.json"}
    for name, entry in manifest.items():
        if (
            not name.isascii()
            or not name.replace("-", "").isalnum()
            or entry.get("origin") != "synthetic"
        ):
            raise ValueError("unknown case or missing synthetic origin")
        path = folder / f"{name}.json"
        files.add(path.name)
        raw = read(path)
        case = decode(raw)
        if entry["revision"] != 1 or case["method"] not in METHODS:
            raise ValueError("unsupported revision or method")
        refusal = REFUSALS.get(name)
        if entry.get("refusal", {}).get("rule") != refusal:
            raise ValueError("unexpected refusal classification")
        if refusal:
            refusals.add(name)
            if not reference_only:
                engine(raw, refusal)
        else:
            methods.add(case["method"])
            docs = reference(case)
            native = None if reference_only else engine(raw, None)
            for i, field in [(1, "receipt"), (0, "baseline")]:
                path = folder / f"{name}.{field}.json"
                files.add(path.name)
                expected = read(path)
                if digest(expected) != entry[field]:
                    raise ValueError(f"{name} modified {field}")
                encoded = json.dumps(
                    docs[i], sort_keys=True, ensure_ascii=False, separators=(",", ":")
                ).encode()
                compare(name, field, expected, encoded)
                if native:
                    compare(name, field, expected, native[i].canonical().encode())
        if digest(raw) != entry["input"]:
            raise ValueError(f"{name} modified inputs")
    if files != {p.name for p in folder.glob("*.json")}:
        raise ValueError("unexpected or missing files")
    if methods != METHODS or refusals != REFUSALS.keys() or len(manifest) != 12:
        raise ValueError("incomplete revision 1 coverage")
    return len(manifest) - len(refusals), len(refusals)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--reference-only",
        action="store_true",
        help="skip the native engine and refusal semantics",
    )
    args = parser.parse_args()
    try:
        approved = read(ROOT / "tools/vectors.sha256").decode("ascii").strip()
        positive, negative = check(ROOT / "vectors", approved, args.reference_only)
    except ZoneInfoNotFoundError:
        sys.exit("Install IANA time zone data for Europe/Berlin.")
    except (
        OSError,
        ValueError,
        KeyError,
        TypeError,
        IndexError,
        AttributeError,
        RecursionError,
        OverflowError,
    ) as exc:
        sys.exit(f"Vector check failed: {exc}")
    action = "skipped" if args.reference_only else "verified by engine"
    print(
        f"{positive} positive cases passed across {len(METHODS)} methods. {negative} refusals {action}."
    )
