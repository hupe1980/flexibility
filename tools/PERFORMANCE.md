# Measuring settlement costs

Use a dedicated Linux or macOS machine. From the repository root, `just python` prepares
an editable development build, and `just perf` checks the workload matrix. Use the same
locked release build for a comparison. Keep a copy of every original report.

```sh
(cd python && VIRTUAL_ENV="$PWD/../target/python" ../target/python/bin/maturin develop --release --locked --uv)
target/python/bin/python tools/performance.py run --build release \
  --job digest/96 --job read/96 --job settle/96 > target/reference.json
shasum -a 256 target/reference.json
```

Record the approved hash separately. Repeat with the candidate build into another file.
Use the same job list or omit all `--job` flags for the full suite. Set CPU power mode and
thread limits consistently and record those settings with the report. Interleave runs of
the two revisions to spot drift. A dirty checkout records the checked-out revision and
the extension digest. Use clean revisions for published comparisons.

```sh
target/python/bin/python tools/performance.py compare target/reference.json target/candidate.json \
  --approved "$APPROVED_SHA256"
```

Each worker records import time, setup and validation time, raw batch times in ns, loop
count, median and nearest-rank p95 per call, calls/s and whole-worker peak resident bytes.
The Python binding is included. Each warm run calibrates a batch to at least 100 ms,
warms five times, then measures 30 batches. The percentiles describe batch averages.
Three fresh workers run each job. Quick mode is for functional checks only.

- Check results before timing. A failed worker, changed answer or missing sample cannot pass.
- The reviewer recomputes median and p95 from the raw batches and loop count.
  Invalid samples or inconsistent summaries cannot pass.
- A different Cargo.lock, host, build mode, protocol, job set or dependency environment, or a spread of
  worker medians above 5% of their median, calls for a rerun.
- A rise above 10% in median cost or 15% in p95 or peak RSS on at least two of three pairs
  triggers another complete comparison. Confirm on an independent repeat. Before release
  record the job, reference hash, suspected cause, disposition and reviewer for any confirmed
  regression. Preserve the old reference.
- Add `--stress` on Linux only. Each stress worker has a 4 GiB virtual address ceiling and
  120 second timeout. This exercises the 527040-row grid, last-row rejection and malformed
  inputs at the 96 MiB reader ceiling ±1 byte. Stress reports are single observations.
  Other platforms report an unsupported stress worker. Avoid running on shared hosts.

Sizes after the slash mean event intervals for receipt and conversion jobs, comparable
days for X-of-Y, devices for pool jobs, or digest calls for batch. Inputs are synthetic.
The 92 and 100 interval cases exercise the two Berlin clock changes. Frame jobs need the
optional packages installed by `just python`.
