+++
template = "index.html"

[extra]
[[extra.roles]]
who = "Grid operators (DSO)"
does = "Cap a feeder's sites per quarter hour, keep the § 14a minimum, and settle the flexibility you bought, with a receipt the aggregator can check."
link = "@/docs/limits-and-envelopes.md"

[[extra.roles]]
who = "Aggregators and flexibility providers"
does = "Plan a pool inside every limit, prove what you delivered against the agreed baseline, and catch a wrong settlement before you sign it."
link = "@/docs/verifying-a-settlement.md"

[[extra.roles]]
who = "Energy managers (HEMS, CEM)"
does = "Turn LPC, S2, OpenADR or CSIP-AUS limits into one envelope, check a heat pump's or a car's plan against it, and send each device what it must keep."
link = "@/docs/s2-and-openadr.md"

[[extra.roles]]
who = "Auditors and regulators"
does = "Recompute any settlement from its canonical text, with a shell script or any RFC 8785 library, and find the first quarter hour two parties disagree on."
link = "@/docs/settlement.md"

[[extra.protocols]]
name = "UFTP 3.1"
what = "Requests, offers, orders and settlement items (Shapeshifter)"
link = "@/docs/uftp.md"

[[extra.protocols]]
name = "EEBUS"
what = "LPC and LPP power limits and failsafes, both ways; the connection's maximum"
link = "@/docs/eebus-and-metering.md"

[[extra.protocols]]
name = "S2"
what = "PEBC power envelopes, PPBC power sequences (EN 50491-12-2)"
link = "@/docs/s2-and-openadr.md"

[[extra.protocols]]
name = "OpenADR 3 (1.1.0)"
what = "Import and export capacity limits, both ways; usage reports"
link = "@/docs/s2-and-openadr.md"

[[extra.protocols]]
name = "CSIP-AUS"
what = "Dynamic operating envelopes over IEEE 2030.5"
link = "@/docs/control-protocols.md"

[[extra.protocols]]
name = "IEC 60870-5-104"
what = "Active-power set points from a control centre"
link = "@/docs/control-protocols.md"

[[extra.protocols]]
name = "CLS.EEDI"
what = "Control-box limits behind a smart meter gateway"
link = "@/docs/control-protocols.md"

[[extra.protocols]]
name = "Metering"
what = "The § 14a minimum, Lastgang energy as power"
link = "@/docs/eebus-and-metering.md"

[[extra.faq]]
q = "What is grid flexibility?"
a = "Changing when or how much power a site draws or feeds in, because the grid needs it: less consumption on a congested evening, more feed-in when demand peaks. A grid operator (DSO) buys it from an aggregator, who moves heat pumps, cars, batteries and plants, and both have to agree afterwards on how much was delivered."

[[extra.faq]]
q = "What is a baseline, and why does it need a method id?"
a = "The power a site would have drawn without the activation. Delivered flexibility is measured against it, so the method decides the money. flexibility names each method with a version (mbma@1, xofy@1) whose computation never changes, so a settlement can be recomputed years later and give the same watts."

[[extra.faq]]
q = "How do two parties prove they settled the same thing?"
a = "Every baseline and settlement has a canonical JSON text (RFC 8785) and a sha256: digest. Both sides compute it from their own inputs and compare one hash; if they differ, Settlement::diff names the first quarter hour, field or input where they part."

[[extra.faq]]
q = "How do I check a § 14a EEBUS limit against a heat pump's plan?"
a = "Read the LPC write with eebus::limit as a consumption cap, apply it to an envelope that holds the § 14a minimum from metering::guarantee, and check the plan with Schedule::check: every violation names the quarter hour and who set the bound. Plan the failsafe as a cap too, and eebus::write_failsafe gives the values the Energy Guard writes."

[[extra.faq]]
q = "How do I bound a site by its contractual connection power over EEBUS?"
a = "Read the contractual (or nameplate) maximum with eebus::nominal_max for LPC and for LPP: consumption becomes a maximum, feed-in a negative minimum. Bounds::new joins them, and applied to an envelope as a limit, every explanation names the contract when it binds."

[[extra.faq]]
q = "Why no floating point?"
a = "Because 0.1 kW is not representable in binary, and a settlement that depends on the rounding of a float is not reproducible. Power is whole watts in an i64, energy whole watt-seconds; a remainder is refused unless you name a rounding. Floats on the wire (S2, IEC 104) are read once, as the decimal written."

[[extra.faq]]
q = "Does it talk to devices or the network?"
a = "No. It is pure arithmetic: no clock, file, network or environment. Protocol crates parse and send messages; flexibility turns their values into limits, schedules and settlements and back, so an integration gets the same numbers in a test, a replay and production."

[[extra.faq]]
q = "Can I use it from Python?"
a = "Yes: pip install flexibility. The Python package is the same crate, typed, with the same numbers, canonical text and digests, pandas and Polars frames out, and OpenADR 3, S2 and UFTP messages in. Wheels cover Linux, macOS and Windows for CPython 3.11 and later, and free-threaded 3.14."

[[extra.faq]]
q = "Which markets and rules does it follow?"
a = "Settlement follows UFTP 3.1 § 2.6 exactly, and the crate reproduces the specification's own table. Signs follow UFTP § 4.2.1 (consumption positive). It models the German § 14a EnWG minimum, records the measurement point the EU network code on demand response asks for, and maps the protocols listed above."
+++

```rust
use flexibility::jiff::{civil::{date, time}, tz::TimeZone};
use flexibility::*;

let berlin = TimeZone::get("Europe/Berlin")?;
let grid = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?;
let noon = grid.local(time(12, 0, 0, 0))?;

// The grid operator caps consumption at 4.2 kW from 17:00 to 19:00, local time.
let evening = grid.window(time(17, 0, 0, 0), time(19, 0, 0, 0))?;
let dso = Provenance::new("dso.example", "order-42", noon);
let envelope = Envelope::unbounded(grid.clone()).apply(&Limit::consumption_cap(evening, kw!(4.2), dso))?;

// A car planned at 7.4 kW all evening breaks it in ISPs 69 to 76, and says who set the cap.
let plan = Schedule::new(Series::filled(grid, kw!(7.4)), Provenance::new("agr.example", "plan-7", noon));
let violations = plan.check(&envelope)?;
assert_eq!(
    violations[0].to_string(),
    "ISP 69 (17:00–17:15 +01:00): planned 7.4 kW above max 4.2 kW set by dso.example order-42"
);
```
