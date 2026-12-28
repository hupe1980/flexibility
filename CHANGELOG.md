# Changelog

All notable changes are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the crate follows
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.12.0] - 2026-12-28

### Security

- `eebus` 0.22, re-exported as `eebus::wire`: versions before 0.20 accept a peer that claims another
  peer's identity. The converters do not use that code; an application that connects through the
  re-export must upgrade.
- `openadr` 0.16, re-exported as `openadr::wire`: fixes in its VTN, VEN and client, which this crate
  does not enable.
- A displayed `Provenance` escapes control and text-direction characters, so a name in a received
  message cannot rewrite a terminal or a log line.

### Added

- `pool::find_split(&plan, &devices)`: one plan per device that follows a pool plan, power and stored
  energy both, or the `Obstacle` that rules every split out. In Python: `pool.find_split`.
- `cls::correct_clock(&mut records, right)`: puts evidence on the device's clock as it was at a moment
  known to be right.
- `Settlement::delivered_up` and `Settlement::delivered_down`: delivered energy per direction, in
  Python too. Receipts and digests are unchanged.

### Changed

- **Breaking:** Rust 1.89 is required.
- **Breaking:** the re-exported protocol crates are `eebus` 0.22, `openadr` 0.16, `cls-eedi` 0.7,
  `ieee2030-5` 0.3, `uftp` 0.5, `s2-kit` 0.9 and `iec60870` 0.7.
- **Breaking:** `cls::in_force(records, exported, until, issuer)` takes the moment of the export
  (`LocalDevice::stamp`). Evidence with a corrected clock and an `until` after the export are refused.
  Evidence JSON written by `cls-eedi` before 0.7 is not read.
- **Breaking:** `csip::envelope(events, overlap, defaults, grid, provenance)` takes an `Overlap`:
  whether a displaced control resumes. `Overlap::Displace` is the earlier behaviour. Pass one site's
  controls; of two with equal primacy and creation time the greater mRID wins.
- **Breaking:** `uftp::settlement` refuses a settlement that lacks an ISP of the order, or whose ordered
  power is not the order's.
- **Breaking:** `openadr::usage` refuses a `readingType` other than `DIRECT_READ`, `ESTIMATED` or
  `SUMMED`; a `FORECAST` was read as metered power.
- `openadr::limits`: an event cancelled with `PT0S` sets no limits, and a label only the programme
  describes divides a cap of several values.

### Fixed

- `openadr::limits`, in Python too: a cap after an interval with `randomizeStart` was held too briefly,
  and a cap that a VEN may move into the window was left out. An open-ended cap no longer reaches past
  the window.
- `csip::envelope`: a running control ended early when its replacement was itself displaced before it
  started. 10 000 controls take milliseconds; the time grew with about the cube of their number.
- Python: `uftp.check` and `uftp.compare` refuse two items or options of one reference; the second could
  hide a wrong one.
- Python: a `Decimal` such as `1e999999999` is refused without being written out in full.
- `flexibility inspect` shows both directions of a two-way order, with `delivered_up_ws` and
  `delivered_down_ws` in its JSON.

## [0.11.0] - 2026-12-24

### Added

- `cls::in_force(records, until, issuer)`: the caps a device's equipment held, from `cls-eedi`'s
  delivery evidence. A later accepted control replaces the earlier one of its direction, a refused
  one changes nothing, and a missing record, an unknown outcome or contradictory records are refused.
- `Limit::check(&measured)`: whether measured power kept a limit, judged on the ISPs wholly inside
  its window. The `Adherence` names them. In Python: `Limit.check`.
- `Grid::isps_within(window)`: the ISPs wholly inside a window. In Python: `Grid.isps_within`.
- The `prove_a_limit` example: a § 14a limit from evidence to verdict.
- `just fuzz`: fuzz targets for receipts, OpenADR, S2, UFTP and CLS.EEDI, each checking what was read
  against what was sent. CI runs them on every push.
- Each GitHub release carries a CycloneDX 1.6 bill of materials of the crate; `just sbom` builds it.

### Changed

- **Breaking:** `Violation::planned` is `Violation::power`, in Python too, since it also names measured
  power. Its text drops the word: `ISP 69 (…): 7.4 kW above max 4.2 kW set by …`.
- **Breaking:** `cls-eedi` 0.5 (re-exported as `cls::wire`): `LocalDevice::new` takes a `ControlPath`,
  evidence records are numbered, and older device checkpoints are refused. The converters are unchanged.
- **Breaking:** `openadr` 0.15 (re-exported as `openadr::wire`), in Python too: a usage report without
  `clientID` is refused, as OpenADR 1.1.0 requires it. The build no longer compiles a second `syn`.
- **Breaking:** `metering` 0.40 (re-exported as `metering::wire`). The converters are unchanged.

## [0.10.0] - 2026-12-21

### Added

- `SECURITY.md`: private reporting, supported versions, scope. A [Status](https://hupe1980.github.io/flexibility/docs/status/)
  page and README section: what is proven, by which command, and what is not.
- `eebus::FailsafeValues` is re-exported.

### Changed

- **Breaking:** `eebus` 0.19. `eebus::write_failsafe(caps)` takes a control box's planned caps,
  at most one per direction and all of one length, and returns the `FailsafeValues` an
  `EnergyGuardActor` is built from: `write_failsafe([&lpc, &lpp])`, or `[&lpc]` for one.
  Caps of unequal length, a direction twice, or none are refused.
- **Breaking:** `metering` 0.39 (`Para14aConfig::bk6_22_300()` replaces `VERMUTUNG`;
  `mindestleistung_direktansteuerung` returns an `Option`). The § 14a guarantee is unchanged.
- `iec60870` 0.6. The set-point mapping is unchanged.

## [0.9.0] - 2026-12-15

### Added

- Offline `flexibility inspect`, `compare` and `replay` in the Python package with structured JSON outcomes.
- `Settlement::check_inputs` in Rust and `Settlement.check_inputs` in Python verify actual and ordered series digests, with optional baseline and receipt checks.
- Twelve replay cases, standalone reference calculations for all four baseline methods, a performance suite and `CITATION.cff`.

### Changed

- **Breaking:** `scripts/digest.sh` now hashes every byte, including trailing newlines and embedded NULs. Use `printf %s` to pipe canonical text without adding a newline.
- Settlement writing avoids a map allocation per interval. Canonical bytes remain unchanged.

## [0.8.0] - 2026-12-13

### Added

- `eebus::nominal_max(direction, nominal, rounding)`: a device's nominal or an energy manager's
  contractual maximum (LPC/LPP-041, -042) as the connection's `Bounds`, LPC as a maximum and LPP
  as a negative minimum. `eebus::NominalMax` is re-exported.

### Changed

- **Breaking:** `eebus` 0.18 (re-exported as `eebus::wire`). The converters are unchanged; in
  `eebus::wire`, `ship::Data::payload` is a `codec::RawJson` and `model::to_json_value` /
  `from_json_value` are gone.

## [0.7.0] - 2026-12-13

### Added

- `eebus::write_failsafe(&limit)`: the `(Direction, Failsafe)` an Energy Guard states with
  `require_failsafe`, the cap's magnitude and its window's length as the least duration. A
  window outside 2 to 24 hours is refused, not clamped. `eebus::Failsafe` is re-exported.

### Changed

- **Breaking:** `eebus` 0.17 (re-exported as `eebus::wire`), whose Energy Guard owns the
  failsafe values.
- **Breaking:** `eebus::failsafe(direction, &failsafe, since, rounding, provenance)` reads a
  `Failsafe` as the cap from `since` for its least duration; it took a value and your window.
  A least duration outside 2 to 24 hours is refused.

## [0.6.0] - 2026-12-05

### Added

- **The Python package** [`flexibility`](https://pypi.org/project/flexibility/): the crate,
  typed, immutable and free-threaded, with numpy, pandas and Polars frames out, and OpenADR 3,
  S2 and UFTP 3.1 messages in (`flexibility.openadr`, `.s2`, `.uftp`). Every parameter that
  changes a result is required, as in the crate. Wheels for Linux, macOS and Windows on x86-64
  and ARM, CPython 3.11+ and 3.14t, published with attestations. See the
  [Python guide](https://hupe1980.github.io/flexibility/docs/python/).
- `just python` and `just python-dist`.

### Changed

- **Breaking:** `openadr` 0.14 (re-exported as `openadr::wire`). A programme in 3.0 form
  (`payloadDescriptors`) is refused when read, naming the 1.1.0 keys; it used to read with no
  descriptors, which `openadr::limits` then refused for want of a unit. A `Timestamp` with a
  fraction of a second no longer serializes; `openadr::event` still refuses such a start first,
  naming the field.
- **Breaking:** `uftp` 0.4 (re-exported as `uftp::wire`).
- The repository root is a Cargo workspace (`python` is a member, not published to
  crates.io); the crate and the Python package share `[workspace.package] version`.

### Fixed

- A `ParsePower`, `ParseDigest` or `ParseMethod` error quoted control characters of the text
  it refused as they came; they are escaped, as in every other message that quotes received
  text.

## [0.5.0] - 2026-12-03

### Changed

- **Breaking:** `openadr` 0.13, OpenADR 3 **1.1.0** (re-exported as `openadr::wire`). A
  programme's defaults are its `eventPayloadDescriptors`; a 3.0 `payloadDescriptors` gives none.
- `openadr::limits` and `openadr::usage` read labelled payloads (`payloadLabel`) as their
  descriptor's type and units; a labelled cap was skipped. Two caps of one type in an interval
  are refused, naming both.
- `openadr::limits` holds a cap with `randomizeStart` *r* from its start − *r*, as a VEN may
  shift either way; it held only until its end + *r*.
- `openadr::event` refuses a cap that starts off a whole second; the wire would publish it
  early.

## [0.4.0] - 2026-12-01

### Added

- `eebus::write_open`: an LPC or LPP write without a duration, which the device holds until it
  is released or replaced.

### Changed

- **Breaking:** `eebus::limit` and `eebus::failsafe` take a `Rounding`. `TowardZero` reads an
  acknowledged 4 200.5 W as a 4 200 W cap; `Exact` refuses it, as before.
- **Breaking:** `s2-kit` 0.8 (re-exported as `s2::wire`) and `cls-eedi` 0.3 (as `cls::wire`).

## [0.3.0] - 2026-11-30

### Added

- `EnergyEnvelope::steady_headroom(&plan, window)`: the range of one constant deviation over a
  window that keeps a plan inside its power and level bounds, level bounds after the window
  included. A pool deviation split in proportion to it fits every device.
- `MisfitKind`: `Outside`, `Unrequested` and `NotOffered`, for an ISP an offer leaves out where
  the band excludes 0 W (UFTP 3.1 § 3.8.3 allows partial offers).
- `examples/offer_from_a_pool.rs`.

### Changed

- **Breaking:** `Misfit` is `{ label, kind, source }`. `DeviationEnvelope::check` takes a
  `Series<Deviation>` or a `Series<Option<Deviation>>`.
- **Breaking:** `uftp::profile` returns `Series<Option<Deviation>>`, `None` in an ISP between
  named ones; it read as 0 W offered before. `uftp::ordered` is unchanged (0 W there).
- **Breaking:** `iec60870` 0.3 (re-exported as `iec104::wire`).
- `Aggregate::Exact` documents that stored energy is checked only as level bounds.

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

[Unreleased]: https://github.com/hupe1980/flexibility/compare/v0.12.0...HEAD
[0.12.0]: https://github.com/hupe1980/flexibility/compare/v0.11.0...v0.12.0
[0.11.0]: https://github.com/hupe1980/flexibility/compare/v0.10.0...v0.11.0
[0.10.0]: https://github.com/hupe1980/flexibility/compare/v0.9.0...v0.10.0
[0.9.0]: https://github.com/hupe1980/flexibility/compare/v0.8.0...v0.9.0
[0.8.0]: https://github.com/hupe1980/flexibility/compare/v0.7.0...v0.8.0
[0.7.0]: https://github.com/hupe1980/flexibility/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/hupe1980/flexibility/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/hupe1980/flexibility/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/hupe1980/flexibility/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/hupe1980/flexibility/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/hupe1980/flexibility/compare/v0.1.2...v0.2.0
[0.1.2]: https://github.com/hupe1980/flexibility/compare/v0.1.1...v0.1.2
[0.1.1]: https://github.com/hupe1980/flexibility/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/hupe1980/flexibility/releases/tag/v0.1.0
