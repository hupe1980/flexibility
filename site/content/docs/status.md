+++
title = "Status"
description = "Is flexibility production-ready? What its tests and CI prove, the command behind each claim, and what is not proven: certification, field use, interop."
weight = 102

[extra]
seo_title = "Status: what is proven and what is not"
group = "Reference"
+++

flexibility is pre-1.0: a minor release may break the API. A method id and a canonical
receipt never change meaning ([Design](@/docs/design.md)). Report a vulnerability as the
[security policy](https://github.com/hupe1980/flexibility/blob/main/SECURITY.md) says.

## Proven

| Claim | Evidence |
|---|---|
| Settlement reproduces UFTP 3.1 § 2.6 to the watt | The specification's settlement example, row for row: `cargo test --test settle` |
| A method id computes what it computed when a settlement named it | A snapshot per id: `cargo test --test snapshots` |
| Ten published cases recompute without this crate | `python3 tools/check_vectors.py --reference-only`: an independent implementation over four methods, in CI's Python job |
| Rust and Python write the same receipt bytes | `just vectors` replays every case through both; CI's Python job runs the Python half |
| Every converter round-trips what both sides carry and refuses the rest | Property and refusal tests per protocol: `cargo test --all-features` |
| Caps read from CLS.EEDI evidence are those the device held, second by second | Random controls through `cls-eedi`'s own device: `cargo test --features cls --test cls` |
| An OpenADR cap is held at every instant any VEN may apply it | Random events and offsets through `openadr`'s own reader: `cargo test --features openadr --test openadr` |
| A pool split exists exactly when `find_split` returns one | Every split of small pools, searched: `cargo test --test pool` |
| Readers of received bytes are fuzzed for crashes, hangs and misreadings | Five targets (receipts, OpenADR, S2, UFTP, CLS.EEDI), 20 seconds each on every push: `just fuzz` |
| Each threat in each feature's model is mitigated | `cargo test --all-features --test security` |
| The library reads no clock, environment, file, network or float | `just purity`, clippy with the bans in `clippy.toml` |
| A release's bill of materials lists what the crate links, with the archive's SHA-512 | `just sbom` compares it with `cargo tree`; CI's gate runs it |
| The published crate builds alone and on its MSRV | CI's `just ci` (with `cargo publish --dry-run` and `cargo deny`) and MSRV jobs |

## Not proven

- **Certification and field use.** No test lab, grid operator or aggregator has run it in
  production. No protocol certificate covers it.
- **Interoperability beyond this stack.** The converters are tested against the stack's own
  protocol crates (`uftp`, `eebus`, `s2-kit`, `openadr`, `ieee2030-5`, `iec60870`,
  `cls-eedi`), not against an independent implementation or device.
- **Open UFTP questions.** The sign of `DeliveredFlexPower` and `PowerDeficiency` on the wire
  is not settled by the specification; the [UFTP page](@/docs/uftp.md) names the choices.
- **Your clock and your contract.** Instants, time zones, baseline methods and parameters are
  the caller's; a matching digest proves bytes, not their sender.
- **Absence of parser bugs.** Fuzzing runs are short. The EEBUS, CSIP-AUS, IEC 60870-5-104 and
  metering converters take typed values and are property-tested, not fuzzed.
