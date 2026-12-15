# Replay cases, revision 1

Use the input file alone for a calculation. Compare your two outputs to the matching
`.baseline.json` and `.receipt.json` files byte for byte. All files are UTF-8. Canonical
outputs end at the closing brace. Even a newline changes the digest. The case input is a
separate interchange format. Its own hash is over the file as stored.

## Check without installing the engine

From the repository root with Python 3.11+ and IANA time zone data run

```sh
python3 tools/check_vectors.py --reference-only
```

The [reference calculation](../tools/reference.py) reproduces ten positive cases
across four methods. It compares both canonical documents byte for byte. It checks
the integrity of the two refusal inputs and skips their refusal semantics.
On hosts without zone data, install `tzdata` or use a system with the IANA database.

For the engine and refusal checks run `cargo test --test vectors` and, after `just python`,
`target/python/bin/python tools/check_vectors.py`. The latter checks the manifest against
`tools/vectors.sha256`. Keep that digest separately when sharing a trusted revision.
Changing both files together defeats the check. Preserve published revisions and assign a
fresh ID to a correction. The synthetic cases are available under the repository's MIT
or Apache-2.0 terms. No customer data is included.

## Input contract

All fields are required for the selected method. Reject duplicates, unrecognized keys,
fractional numbers, booleans in numeric fields and integer magnitudes above 2^53.
The CLI reads up to 4 MiB per file.

- `grid` has `start` (RFC 3339 instant), `first` (one-based ISP number), `count`
  and `isp` (whole minutes such as `PT15M`). `zone` is the IANA zone for local history.
- `measured` contains signed integer watts over the whole grid, consumption positive.
  The top-level `first` names the first event ISP. The signed `ordered` deviations in
  watts determine event length. `point` is `"connection-point"` or `{"device":"id"}`.
- [evening.json](evening.json) uses `method` equal to `mbma@1` with `n` observations and
  `gap` excluded intervals immediately before the event. Average ISPs 64–67, skip 68,
  then apply 4063 W to ISPs 69–76. The reference also checks both signs of half-watt
  rounding in [spring](spring.json) and [fold](fold.json).
- [schedule.json](schedule.json) and [dprognosis.json](dprognosis.json) take `schedule`
  in watts over the full grid plus `provenance` with `issuer`, `reference` and
  `issued_at`. Only the five reduction quantities follow Shapeshifter UFTP 3.1 §2.6.
  The metadata, baseline documents and encoded outputs are project examples.
- [xofy-ratio.json](xofy-ratio.json) takes `x`, `y`, and `history`, one object with
  `start` and `watts` per comparable day. Each uses the target grid length and local
  times. Rank by total event consumption, breaking ties in favor of later dates.
  Round each selected mean before adjusting. `adjustment` is `"none"` or an object
  with `kind`, `window`, `gap` and either `cap` (additive, watts or null) or
  `cap_percent` (ratio). Mean and adjustment ties round away from zero.

[manifest.json](manifest.json) records purpose, origin, revision, evidence, digests and
expected refusals. Output bytes are engine-derived. The `evidence` field records which checks were available when revision 1 was
created. The current checker also covers the positive cases originally marked `engine`.

## Reconstruct the commitments

Encode compact UTF-8 JSON with sorted keys, exact integer numbers and no trailing LF.
Hash with SHA-256 and prefix the lowercase hex with `sha256:`. For these cases,
a series inside a schedule or history has exactly `grid` and `watts`.

- Schedule and D-prognosis hash a document with `profile` set to
  `flexibility.schedule@1`, `provenance` and the full declared `series`.
  Only the event slice enters the baseline values. Preserve the method ID.
- X-of-Y hashes `flexibility.history@1` with `days` holding **all** comparable
  series in ascending date order. The derivation lists selected dates in rank order.
  At the ratio cap boundary, retain the two sums as `[6,4]`. Reducing the fraction
  would change the digest.
- For MBMA and adjusted X-of-Y, commit to the entire measured grid with `grid`,
  `watts` and `profile` set to `flexibility.power-series@1`. The receipt commits
  separately to actual and ordered event series. Orders use
  `flexibility.deviation-series@1`. The baseline commitment covers its whole document.
