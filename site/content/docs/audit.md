+++
title = "Audit a receipt offline"
description = "Audit a flexibility settlement receipt offline: inspect the arithmetic, find the first disputed ISP, and replay it from your own meter data."
weight = 71

[extra]
seo_title = "Audit a flexibility settlement receipt offline"
group = "Baselines and settlement"
+++

The Python package installs the `flexibility` command. It runs locally with the Rust
engine. No account, upload or optional data-frame packages are needed.

## Find a 100 W disagreement

From a checkout, install the package in an active virtual environment with
`python -m pip install ./python`. Use the [synthetic cases](https://github.com/hupe1980/flexibility/tree/main/vectors)
from the same revision.

```sh
flexibility inspect vectors/ours.receipt.json
flexibility compare vectors/ours.receipt.json vectors/theirs.receipt.json --zone Europe/Berlin
```

The second command exits with 1. It identifies the first different field.

```text
DIFFERENT  Compare the indicated field with the original records.
Field actual
ISP 71  2026-12-01T17:30:00+01:00 to 2026-12-01T17:45:00+01:00
Ours 4500 W   Theirs 4400 W
```

Check the meter reading for this interval before disputing the totals. The offset
distinguishes repeated local hours. The default display zone is UTC. The calculation
uses the zone in your local case.

## Choose a check

| Command | What success establishes |
|---|---|
| `inspect FILE` | Exact canonical bytes, correct arithmetic and matching actual and order digests reconstructed from the rows |
| `compare OURS THEIRS` | Both pass inspection and the settlements agree, including their input digests |
| `replay RECEIVED --case LOCAL` | Local inputs reconstruct the baseline and the entire settlement |

```sh
flexibility replay vectors/evening.receipt.json --case vectors/evening.json --json
```

The result says `replayed`. To investigate a real dispute, prepare the local case
from **your own** records using the [input contract](https://github.com/hupe1980/flexibility/blob/main/vectors/README.md).
The case includes the full measurement grid, event start, deviations, measurement point
and method-specific evidence. Copying inputs from the sender cannot establish independent agreement.

Use `--expected sha256:…` for a digest received through a trusted channel. It checks
the first receipt. Use `-` once to read from stdin. Each input is limited to 4 MiB.
Receipt files must end at the closing brace. Keep raw meter data private.

## Automation

`--json` emits one `flexibility.audit@1` result on stdout. Read `operation` together
with `outcome`. In `checks`, true means matched, false means different and null means
unchecked. On disagreement, inspect `difference.field`, the ISP when available and
`ours_w` and `theirs_w` in whole watts. Totals use signed watt-seconds for delivery
and nonnegative watt-seconds for deficiency. The output omits device IDs.

| Exit | Meaning | Next action |
|---|---|---|
| 0 | Requested job succeeded | Only `replayed` indicates full local recomputation |
| 1 | Different | Check the named value or digest |
| 2 | Invalid | Check exact bytes, method, input schema and limits |
| 3 | Incomplete | Supply the named missing evidence |
| 4 | Usage or read failure | Check `flexibility --help` and file access |

No result authenticates a sender or determines whether a meter was accurate.
For Rust and Python see [verification](@/docs/verifying-a-settlement.md) and
[the Python guide](@/docs/python.md).

## Verify the examples without installing the engine

From a checkout, use Python 3.11 or newer with IANA time zone data.

```sh
python3 tools/check_vectors.py --reference-only
```

Expect ten positive cases across four methods and two skipped refusals.
The [reference calculation](https://github.com/hupe1980/flexibility/blob/main/tools/reference.py)
uses only the standard library. It recalculates both the baseline and receipt
from each synthetic input. Run `just python` followed by `just vectors` to
verify the two refusal rules with the engine as well. This check covers the
published examples. Use `flexibility replay` for your own settlement.
