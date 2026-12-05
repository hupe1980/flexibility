+++
title = "Documentation"
description = "Learn flexibility: units, ISP grids, limits, storage, baselines, UFTP-exact settlement, and converters for eight grid protocols."
sort_by = "weight"
template = "section.html"
+++

`flexibility` computes what a grid operator and an aggregator have to agree on: the power a site
may use in each quarter hour, the baseline it is measured against, and the flexibility it
delivered. Everything is whole watts and watt-seconds, and the crate reads no clock and does no
I/O, so the same inputs give the same bytes on every machine.

New to the domain? The [glossary](@/docs/glossary.md) explains every term in a sentence or two.

- **Start.** [Getting started](@/docs/getting-started.md) adds the crate and settles an order,
  [Python](@/docs/python.md) does the same with `pip install flexibility`;
  [Units and sign](@/docs/units-and-sign.md) and [Time and ISPs](@/docs/time-and-isps.md) are
  the two things every other page builds on.
- **Shapes.** [Limits and envelopes](@/docs/limits-and-envelopes.md) for caps, guarantees and
  plans; [Storage and pools](@/docs/storage-and-pools.md) for batteries, cars and portfolios.
- **Baselines and settlement.** [Baselines](@/docs/baselines.md), then
  [Settlement](@/docs/settlement.md); [Verifying a settlement](@/docs/verifying-a-settlement.md)
  if you check someone else's numbers; [Accuracy](@/docs/accuracy.md) to choose a method.
- **Protocols.** [The overview](@/docs/protocols.md), then the page for yours.
- **Reference.** [Design](@/docs/design.md) for what the crate guarantees, and the
  [Glossary](@/docs/glossary.md).

The API may change before 1.0. What a method id or a canonical text computes does not: see
[Design](@/docs/design.md).
