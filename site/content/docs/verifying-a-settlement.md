+++
title = "Verifying a settlement"
description = "Check another party's flexibility settlement: recompute its sha256 digest outside Rust, read it back, diff it, and check a UFTP settlement."
weight = 70

[extra]
seo_title = "Verify a flexibility settlement by SHA-256 digest"
group = "Baselines and settlement"
+++

UFTP has the DSO send its settlement to the aggregator for verification. This page is the
aggregator's (or an auditor's) side: from the cheapest check to the most thorough.

For a command-line walkthrough, [audit a receipt offline](@/docs/audit.md).

## 1. Is the digest the digest of this text?

A digest is `sha256:` and the SHA-256 of the
[`canon@1`](@/docs/settlement.md#the-canonical-text-and-digest) text, nothing more. Anyone
holding the canonical text can recompute it with a standard tool, no Rust needed. The repository ships
`scripts/digest.sh`:

```sh
scripts/digest.sh settlement.json      # or: ... | scripts/digest.sh
```

The file holds the text exactly as `Settlement::canonical()` (or `Baseline::canonical()`)
returns it. A trailing newline changes the digest. The script hashes every byte. The script uses
`sha256sum` where it exists and `shasum -a 256` otherwise. It is equivalent to:

```sh
printf 'sha256:%s\n' "$(printf '%s' "$CANONICAL" | shasum -a 256 | cut -d' ' -f1)"
```

Hash the received bytes directly. Parsing and reformatting first can conceal a noncanonical document.

For the [settlement of UFTP's example](@/docs/settlement.md#the-canonical-text-and-digest):

```text
$ scripts/digest.sh settlement.json
sha256:c7b9655aae3dffb93cd5dfdc321ce95b4518e6289cccccf3905a456e18440efd
```

The crate's test suite runs this script against the Rust digest.

## 2. Read the received settlement

`Settlement::from_canonical(&text, zone)` turns the received text back into a `Settlement`. The
zone is not in the text; it only labels the ISPs.

```rust
let theirs = Settlement::from_canonical(&text, berlin)?;
assert_eq!(theirs.digest(), Digest::of(text.as_bytes()));
```

It refuses (`Error::Receipt`, naming where in the text) anything that is not what it claims:

| Received | Refused as |
|---|---|
| whitespace outside strings, other key order, an extra or duplicated field, a non-canonical escape | `receipt: not in canonical form …` |
| a profile other than `flexibility.settlement@1`, an unknown method | a receipt error at `profile` or `method` |
| a line or total that the rule does not give from that line's baseline, actual and ordered | `` receipt at `lines[0].deficiency`: sent 0, the rule gives 500 `` |
| more than `MAX_RECEIPT_BYTES`, nesting deeper than 8, an integer beyond ±2^53 | before or while reading, without panicking |

So a `Settlement` you hold is always one the rule computed, whether you computed it or read it,
and its digest is the digest of the bytes you received. Disagreement on *inputs* is what the next
step finds.

The reader preserves the supplied input digests. Check them explicitly.

```rust
let checks = theirs.check_inputs(Some(&our_baseline), Some(published_digest))?;
assert!(checks.actual && checks.ordered);
assert_eq!(checks.baseline, Some(true));
assert_eq!(checks.receipt, Some(true));
```

Passing `None` skips the corresponding optional check. The baseline check compares
method, canonical grid, values and digest. A matching receipt hash binds bytes to a
reference. Keep its origin separate from the receipt.

## 3. Do I get the same settlement from my own inputs?

Run the same baseline method with the same parameters and `settle` on your own copy of the
meter data and orders, then compare:

```rust
use flexibility::baseline::{self, Mbma};
use flexibility::settle;

let ours = settle(
    &baseline::mbma(&our_copy, evening, Mbma { n: 4, gap: 1 })?,
    &our_copy.over(evening)?,
    &ordered, MeasurementPoint::ConnectionPoint,
)?;
if ours.digest() == their_digest {
    // Same method, same parameters, same inputs, same lines.
} else if let Some(difference) = ours.diff(&theirs) {
    println!("{difference}"); // e.g. ISP 71 (17:30–17:45 +01:00): actual ours 4 kW, theirs 4.001 kW
}
```

`theirs` is what step 2 read; `their_digest` can also be parsed from text:
`"sha256:00af5069…".parse::<flexibility::Digest>()?`. The full program is
`examples/verify_a_receipt.rs`: `cargo run --example verify_a_receipt`. The
input digests in the canonical text (`inputs.actual`, `inputs.baseline`, `inputs.ordered`) tell
you which input disagrees before you compare a single line; see
[Comparing two settlements](@/docs/settlement.md#comparing-two-settlements).

## 4. Is a received UFTP settlement consistent?

With the `uftp` feature, `uftp::check` checks a `FlexOrderSettlement` message from its own
fields (no baseline or meter data needed), and `uftp::compare` against your own settlement; see
[UFTP](@/docs/uftp.md) for both.

```rust
use flexibility::uftp::{self, FlexSign};

assert_eq!(uftp::check(&message, FlexSign::AsOrdered)?, []);
assert_eq!(uftp::compare(&message, &ours, FlexSign::AsOrdered)?, []);
```

A DSO that forgot the deficiency in ISP 73:

```text
ISP 73: PowerDeficiency sent 0 W, expected -50 kW
```

Both return every discrepancy, in ISP order. `sign` is how the wire signs delivered and
deficiency; see [UFTP](@/docs/uftp.md#sign).

## What verification does not prove

- **That the inputs are true.** A wrong meter series gives a correct settlement of a wrong
  series. Recompute the digest from an independently trusted series to check agreement.
- **Who sent it.** `Provenance` is opaque. Identity and signatures are the transport's: UFTP
  messages are signed.
- **That the method is fit for the site.** [Accuracy](@/docs/accuracy.md) measures that; the
  grid operator decides.
