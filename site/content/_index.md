+++
template = "index.html"

[extra]
[[extra.roles]]
who = "Grid operators (DSO)"
does = "Cap a feeder's sites per quarter hour, keep the § 14a minimum, and settle the flexibility you bought, with a receipt the aggregator can check."
link = "@/docs/limits-and-envelopes.md"

[[extra.roles]]
who = "Aggregators and flexibility providers"
does = "Plan a pool inside every limit, calculate what you delivered against the agreed baseline, and catch a wrong settlement before you sign it."
link = "@/docs/verifying-a-settlement.md"

[[extra.roles]]
who = "Energy managers (HEMS, CEM)"
does = "Turn LPC, S2, OpenADR or CSIP-AUS limits into one envelope, check a heat pump's or a car's plan against it, and send each device what it must keep."
link = "@/docs/s2-and-openadr.md"

[[extra.roles]]
who = "Auditors and regulators"
does = "Compare receipts to locate the first disputed interval. Replay the settlement using independent records."
link = "@/docs/audit.md"

[[extra.protocols]]
name = "UFTP 3.1"
what = "Requests, offers, orders and settlement items (Shapeshifter)"
link = "@/docs/uftp.md"

[[extra.protocols]]
name = "EEBUS"
what = "LPC and LPP power limits both ways, both failsafes for one Energy Guard, the connection's maximum"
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
what = "Control-box limits behind a smart meter gateway, and proof that they were kept"
link = "@/docs/control-protocols.md"

[[extra.protocols]]
name = "Metering"
what = "The § 14a minimum, Lastgang energy as power"
link = "@/docs/eebus-and-metering.md"

[[extra.faq]]
q = "What is grid flexibility?"
a = "Grid flexibility is the ability to change electricity consumption or generation when the grid needs it. For example, an aggregator can delay vehicle charging to reduce evening demand."

[[extra.faq]]
q = "What is a demand response baseline?"
a = "A baseline estimates the power a site would have used without an activation. The method ID fixes how to calculate it. Both parties need the same method, parameters and input data."

[[extra.faq]]
q = "What does a settlement digest verify?"
a = "A matching SHA-256 digest checks that the receipt bytes agree with a trusted copy. It cannot authenticate the issuer or verify the meter. Replay the settlement with independent inputs to check the calculation."

[[extra.faq]]
q = "How do I check an EEBUS limit against a heat pump plan?"
a = "Read the LPC cap with eebus::limit. Apply it to an envelope with the § 14a minimum from metering::guarantee. Schedule::check identifies each violation and the source of the limit."

[[extra.faq]]
q = "How does a § 14a control box state its EEBUS failsafes?"
a = "Plan the consumption and feed-in fallbacks as caps of one length and check them against the § 14a minimum. eebus::write_failsafe turns them into the FailsafeValues the Energy Guard is built from; unequal lengths are refused."

[[extra.faq]]
q = "How do I prove that a § 14a limit was kept?"
a = "Read the control box's delivery evidence with cls::in_force: it returns the caps the equipment held, and when, and refuses evidence with a missing record or a corrected clock. Limit::check then compares each cap with the measured power, preferably per minute, and names every interval that broke it."

[[extra.faq]]
q = "Can a pool of batteries or cars follow a plan?"
a = "pool::find_split decides it exactly, for power and stored energy together. It returns one plan per device in whole watts, or names the device or the quarter hours that rule every split out. In Python: pool.find_split."

[[extra.faq]]
q = "How are OpenADR capacity limits with a randomized start handled?"
a = "openadr::limits holds each cap wherever a VEN may apply it: from its start minus randomizeStart until its end plus randomizeStart. A plan inside the resulting envelope keeps the cap whichever offset the VEN draws."

[[extra.faq]]
q = "How do I model a connection limit?"
a = "Use eebus::nominal_max for LPC and LPP. Consumption sets the upper bound. Feed-in sets a negative lower bound. Combine them with Bounds::new."

[[extra.faq]]
q = "Which units does settlement use?"
a = "Power is expressed in whole watts and energy in watt-seconds. Consumption is positive and feed-in is negative. Conversions that leave a remainder require an explicit rounding rule."

[[extra.faq]]
q = "Does flexibility communicate with devices?"
a = "No. Your application handles transport. The Rust core calculates limits, schedules and settlements. The offline CLI reads local files or standard input."

[[extra.faq]]
q = "How do I install the Python package?"
a = "Run pip install flexibility with Python 3.11 or newer. The package includes the Rust engine and the flexibility command. NumPy, pandas and Polars are optional."

[[extra.faq]]
q = "Is flexibility production-ready?"
a = "It is pre-1.0 and not certified. Tests and CI prove the UFTP settlement example, stable method IDs, independent replay of the published cases and identical Rust and Python receipts. The Status page lists each claim with its evidence."

[[extra.faq]]
q = "How does settlement relate to UFTP?"
a = "The tests reproduce the settlement example of Shapeshifter UFTP 3.1 § 2.6, row for row. Your contract determines the baseline, measurement point and applicable rules."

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
    "ISP 69 (17:00–17:15 +01:00): 7.4 kW above max 4.2 kW set by dso.example order-42"
);
```
