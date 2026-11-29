+++
title = "Storage and pools"
description = "Energy envelopes for batteries, cars and heat buffers: level bounds at every ISP boundary, pools that say whether they are exact, split checks."
weight = 45

[extra]
group = "Shapes"
+++

A [power envelope](@/docs/limits-and-envelopes.md) is a box per ISP. A car that must have 30 kWh by 07:00 is not a box: 4 kW all
night fits an 11 kW charger in every ISP and still leaves the car short. Storage needs bounds on
the **level** it reaches, as well as on power.

## An energy envelope

```rust
let charger = Envelope::unbounded(night.clone())
    .apply(&Limit::new(all, Bounds::new(Some(kw!(0)), Some(kw!(11)))?, cpo))?;
let ev = EnergyEnvelope::new(charger, kwh!(0))
    .level_at(night.local(time(7, 0, 0, 0))?, Level::at_least(kwh!(30)), departure)?;

let report = ev.check(&plan)?; // 4 kW from 00:00
assert!(report.power.is_empty());
println!("{}", report.level[0]);
```

```text
after ISP 28 (06:45–07:00 +01:00): level 28 kWh below min 30 kWh set by emob.example departure
```

- The **level** is the initial level plus the exact integral of power, consumption (charging)
  positive, in watt-seconds. Losses and self-discharge are not modelled.
- `level_at(instant, level, who)` sets a bound after the ISP that ends at `instant`; an instant
  that does not end an ISP (07:05 on a quarter-hour grid) is refused, never moved.
  `level_always(level, who)` bounds every boundary: a battery's state-of-charge window. The
  initial level must already be inside it (`Error::InitialLevel` otherwise).
- Two bounds on one boundary keep the stricter of each side, each naming its source
  (`level_sources`).
- `check` returns a `Report`: every power `Violation` and every `LevelViolation`. Power is
  constant within an ISP, so checking the boundaries is exact.
- `kwh!(30)`, `wh!(500)`, `mwh!(1.2)` are exact literals; a fraction of a watt-hour does not
  compile.

A battery at 5 kWh kept between 1 and 9 kWh, discharging 4 kW for two hours, breaks its window
after the fifth ISP and every one after:

```text
after ISP 73 (18:00–18:15 +01:00): level 0 Wh below min 1 kWh set by emob.example capacity
```

## What can a pool offer?

`pool::aggregate(&devices, who)` sums the devices' power bounds per ISP, their initial levels,
and their level bounds per boundary. A side any device leaves open stays open. Guarantees are not
carried over.

The result says in its type whether it is exact:

| `Aggregate` | When | Means |
|---|---|---|
| `Exact` | no device has a level bound | every pool plan inside it has a split the devices can follow |
| `Outer` | any device has storage | every plan the devices can follow is inside it, but a plan inside it may have **no** split |

The second row is not hypothetical. A car that must charge 10 kW in both ISPs of a half hour, and
a 0–10 kW device beside it, aggregate to 0–20 kW with no level bound. A pool plan of 0 kW then
20 kW is inside it, and no split works: the car would need 10 kW in the first ISP while the other
device draws −10 kW.

## Does this split work?

Checking a split is this crate's job ([finding one is not](@/docs/design.md#check-never-solve)):

```rust
let split = pool::check_split(&pool_plan, &[(&anna, &plan_a), (&ben, &plan_b)])?;
for mismatch in &split.sums {
    println!("{mismatch}"); // ISP 69 (…): pool plans 10 kW, devices sum to 9.999 kW
}
for (device, report) in &split.devices {
    for v in &report.level {
        println!("device {device}: {v}");
    }
}
```

`split.fits()` is true when every ISP adds up and every device plan fits its own envelope. A
property test holds that every set of device plans that each fit sums to a plan inside the
aggregate; another, by brute force, that for power boxes the aggregate is exact.

The full program is `examples/charge_by_seven.rs`: `cargo run --example charge_by_seven`.
