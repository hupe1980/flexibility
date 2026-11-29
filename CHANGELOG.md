# Changelog

All notable changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/).

## [0.2.0] - 2026-11-29

### Changed

- **Breaking:** `openadr` 0.11 (re-exported as `openadr::wire`). Decimals on the wire are exact or
  refused, and durations are written as `PT1H`, not `PT3600S`.

## [0.1.2] - 2026-11-29

### Added

- `openadr::event`: consumption and feed-in caps as the OpenADR 3 event a VTN publishes, in exact
  kW, which `openadr::limits` reads back unchanged, through JSON too.

## [0.1.1] - 2026-11-29

### Changed

- The `canon` module docs and `scripts/digest.sh` describe the digest on its own terms, without
  pointing to an outside specification.

## [0.1.0] - 2026-11-29

The first release.

### Added

- **Units.** `Power` (whole watts, consumption positive), `Deviation` and `Energy`
  (watt-seconds), with exact literals (`kw!`, `w!`, `mw!`, `kwh!`, …), text that round-trips, and
  `Rounding` (`Exact`, `HalfAwayFromZero`, `TowardZero`) wherever a division can leave a
  remainder.
- **Time.** `Grid` of ISPs in a time zone (92, 96 or 100 quarter hours on a Central European day),
  `Window` from local times that refuses skipped and repeated ones, `IspLabel`, `Series`.
- **Shapes.** `Limit` (caps, floors and bands), `Envelope` with per-bound provenance, `explain` and
  `headroom`, `Guarantee` (the § 14a EnWG minimum), `Schedule`, `DeviationEnvelope` for
  flexibility requests, `EnergyEnvelope` and `Level` for storage, and `pool` to aggregate devices
  and check a split.
- **Baselines.** `dprognosis@1`, `schedule@1`, `mbma@1` and `xofy@1` (with additive or ratio
  adjustment), each with required parameters and a method card; `accuracy` scores a method.
- **Settlement.** `settle`, exactly as UFTP 3.1 § 2.6, at a recorded `MeasurementPoint`; a
  canonical text (RFC 8785) and `sha256:` digest; `Settlement::from_canonical` and `diff` to
  compare with the other party; `Settlement::rebound`; `scripts/digest.sh` to recompute a digest
  outside Rust.
- **Converters**, each a feature: `uftp` (UFTP 3.1), `eebus` (LPC and LPP), `metering` (the § 14a
  minimum and Lastgang energy), `s2` (PEBC and PPBC), `openadr` (OpenADR 3 capacity limits and
  usage), `csip` (CSIP-AUS operating envelopes), `iec104` (IEC 60870-5-104 set points) and `cls`
  (CLS.EEDI control boxes).
- `Error` with a `hint()` for every refusal. No clock, I/O or floating-point arithmetic. MSRV 1.88
  for every feature.

[0.2.0]: https://github.com/hupe1980/flexibility/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/hupe1980/flexibility/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/hupe1980/flexibility/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/hupe1980/flexibility/releases/tag/v0.1.0
