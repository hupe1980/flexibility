+++
title = "Documentation"
description = "Learn flexibility: units, ISP grids, limits, storage, baselines, UFTP-exact settlement, and converters for eight grid protocols."
sort_by = "weight"
template = "section.html"
+++

Use the Rust or Python library to check a schedule against power limits, calculate
a baseline and settle an order. To investigate a discrepancy, [audit a receipt offline](@/docs/audit.md).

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
- **Audit.** [Find a discrepancy and replay the result offline](@/docs/audit.md).
- **Protocols.** [The overview](@/docs/protocols.md), then the page for yours.
- **Reference.** [Design](@/docs/design.md) for what the crate guarantees, and the
  [Glossary](@/docs/glossary.md).

The API may change before 1.0. What a method id or a canonical text computes does not: see
[Design](@/docs/design.md).
