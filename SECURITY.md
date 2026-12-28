# Security policy

## Reporting a vulnerability

Report it privately through GitHub's
[security advisory form](https://github.com/hupe1980/flexibility/security/advisories/new), not
in a public issue. Say which version and feature flags you use, and what a counterparty's
message, receipt or case file can make the crate do.

You get an answer within five working days. A confirmed vulnerability is fixed in a patch
release, published as a GitHub security advisory and to the RustSec database, and named in
the changelog.

## Supported versions

The latest minor release of the crate and of the Python package. Before 1.0 a fix is not
backported.

## Scope

In scope: anything a received protocol message (UFTP, EEBUS, S2, OpenADR, CSIP-AUS,
IEC 60870-5-104, CLS.EEDI and its delivery evidence), a canonical receipt or a replay case can
make the library or the `flexibility` CLI do: crash, grow without bound, accept edited bytes as
the original, widen a limit, change a settled number, or let one sign or unit pass as another.

Out of scope, by design: transport and authentication of a peer (the protocol crates and your
application own them), the clock and time zone you pass in, and a contract's choice of
baseline method and parameters. A matching digest proves the bytes, not who sent them; see
[Design](https://hupe1980.github.io/flexibility/docs/design/).

## What the code defends against

- **Exact arithmetic.** Integer watts and watt-seconds; overflow is an error, a remainder needs
  a named rounding, and the library reads no clock, file, network or randomness.
- **Converters refuse.** What a protocol cannot carry is an error naming the field; a limit
  is never widened or clamped, and the sign changes only at the boundary.
- **Receipts are canonical.** One byte sequence per settlement and a SHA-256 digest over it;
  re-encoded or edited bytes are refused when read back.
- **Bounded input.** Expansion of protocol schedules and replay cases is bounded before work.
- **Readers are fuzzed.** Receipts and OpenADR, S2, UFTP and CLS.EEDI messages, on every push:
  what is read must be what was sent.
- **Evidence is not guessed.** Delivery records with a missing number, an unknown outcome, contradictory
  times, a corrected clock or two devices are refused; an interval a limit covers only in part is
  never judged.
- **Pinned dependencies.** Protocol crates are optional, without default features, one copy
  each; `cargo deny` gates advisories, licences and sources in CI. Each GitHub release carries a
  CycloneDX bill of materials with the published archive's SHA-512.

Each threat model is tested in `tests/security.rs`. [Status](https://hupe1980.github.io/flexibility/docs/status/)
lists what is proven and what is not.
