+++
title = "Glossary"
description = "Grid flexibility terms explained: ISP, DSO, aggregator, baseline, delivered flexibility, deficiency, envelope, § 14a, rebound, digest, protocols."
weight = 105

[extra]
terms = true
seo_title = "Grid flexibility glossary: ISP, DSO, baseline, rebound"
group = "Reference"
+++

The words this documentation uses, each in a sentence or two, with where the crate uses it.

## The market

### Flexibility

Changing when or how much power a site draws or feeds in, because the grid needs it: less
consumption on a congested evening, more feed-in at a peak, a charge moved to the night.

### DSO (distribution system operator)

The operator of the low- and medium-voltage grid. It sees congestion coming, caps sites, and
buys flexibility to avoid overloading a transformer or a line.

### Aggregator, FSP

A flexibility service provider that pools many sites — heat pumps, cars, batteries, plants — and
sells their combined flexibility to the DSO. In UFTP, the AGR.

### Activation: request, offer, order

In UFTP, the DSO sends a FlexRequest (where it needs a deviation), the aggregator answers with
FlexOffers, and the DSO accepts one with a FlexOrder: the activation that is later settled.

### Congestion

More power on a grid element than it can carry. Congestion management is the DSO's reason to buy
flexibility.

### ISP (imbalance settlement period)

The time slot that power is planned, measured and settled in: a quarter hour in Europe. A
Central European day has 96 of them, and 92 or 100 when the clocks change. See
[Time and ISPs](@/docs/time-and-isps.md).

### DER

A distributed energy resource: a PV array, a battery, a heat pump, a wallbox — anything at a site
that produces, stores or shifts power.

### Energy manager (CEM, HEMS)

The controller at a site that decides when its devices run: a customer energy manager in S2's
terms, a home energy management system in a household.

## Power and energy

### Sign convention

Positive power is consumption, negative is feed-in, everywhere in the crate, as in UFTP 3.1
§ 4.2.1. Converters change the sign at the protocol boundary and nowhere else. See
[Units and sign](@/docs/units-and-sign.md).

### Deviation

Power relative to a baseline: actual minus baseline. A `Deviation` is a type of its own, so it
cannot be mixed up with absolute power.

### Lastgang

The German load profile: a meter's energy per quarter hour (1-0:1.29.0 for import, 1-0:2.29.0
for export), which the crate turns into average power per ISP.

### Watt-second

The unit of energy in the crate: power × duration, exact for whole watts over whole minutes.

## Shapes

### Limit

Bounds on power — a maximum, a minimum or both — over a window, with the provenance of whoever
set them: a cap, a floor or a band.

### Envelope

The allowed range of power per ISP, from every limit combined. It only gets stricter, and every
bound remembers who set it. See [Limits and envelopes](@/docs/limits-and-envelopes.md).

### Provenance

Who set a bound and in what: an issuer, a reference and an instant. Every violation and
explanation names it.

### Guarantee

Power an envelope must keep allowing: a minimum no cap may cut below. The § 14a minimum is one.

### Schedule

Planned power per ISP, checked against an envelope.

### Energy envelope

Bounds on a stored level as well as on power: a car's departure energy, a battery's capacity.
See [Storage and pools](@/docs/storage-and-pools.md).

### Steady headroom

How far a device can move its plan by one constant deviation over a window and stay inside its
power and level bounds. See [Storage and pools](@/docs/storage-and-pools.md#how-far-can-each-device-move).

### Deviation envelope

What a flexibility request asks for: bounds on the deviation from a baseline per ISP, rather
than on absolute power.

## Baselines and settlement

### Baseline

The power a site would have drawn without the activation. Delivered flexibility is measured
against it, so the baseline decides the money. See [Baselines](@/docs/baselines.md).

### D-Prognosis

The aggregator's forecast of a site's power, sent to the DSO in UFTP before the day; as a
baseline, `dprognosis@1`.

### Method id

A baseline method's name and version, such as `mbma@1` (meter before, meter after) or
`xofy@1` (the X highest of Y comparable days). An id never changes what it computes.

### Delivered flexibility

The part of the ordered deviation the site actually achieved in an ISP: capped at the order,
never in the wrong direction (UFTP 3.1 § 2.6). See [Settlement](@/docs/settlement.md).

### Power deficiency

How far a site fell short of the order in an ISP: never negative, and larger than the order if
the site moved the wrong way.

### Measurement point

Which meter measured the actual power: the connection point (the default under the EU network
code on demand response) or a named dedicated device. It is in every settlement's receipt.

### Rebound

Deferred load returning after an activation: the deviation opposite to the order, in the window
right after it.

### Canonical text and digest

The settlement as RFC 8785 canonical JSON, and its `sha256:` hash. Two parties with the same
inputs compute the same digest, and compare one string. See
[Verifying a settlement](@/docs/verifying-a-settlement.md).

## Regulation

### § 14a EnWG

The German rule for controllable consumers (heat pumps, wallboxes): the DSO may reduce them, but
only down to a guaranteed minimum (BNetzA BK6-22-300). In the crate, a `Guarantee`.

### BNetzA

The Bundesnetzagentur, Germany's energy regulator; its determination BK6-22-300 sets the § 14a
minimum.

### Smart meter gateway, control box

The secure communication unit of a German smart meter, and the device behind it that switches
or dims a § 14a consumer (FNN Steuerbox). CLS.EEDI is how a grid backend talks to it.

### Failsafe

The limit a device falls back to when it loses its connection to whoever controls it, and in
EEBUS the least time it stays there (2 to 24 hours). Used by EEBUS LPC/LPP and
CLS.EEDI.

### NC DR

The EU network code on demand response: market rules for flexibility, including which meter
settles and that baselines consider rebound.

## Protocols

### UFTP, Shapeshifter

The USEF Flex Trading Protocol, maintained by LF Energy as Shapeshifter: how a DSO requests,
orders and settles flexibility with an aggregator. See [UFTP](@/docs/uftp.md).

### Energy Guard

The EEBUS role that sets a device's LPC and LPP limits and failsafes: a control box or an energy
manager. One guard serves both use cases, with one failsafe duration. The device it controls
is the Controllable System.

### EEBUS LPC and LPP

EEBUS use cases for limiting a device's power consumption (LPC) and production (LPP), with a
failsafe when the connection is lost.

### Nominal maximum, contractual maximum

The most a device can draw or feed in by its nameplate (EEBUS LPC/LPP-041), or, for an energy
manager, what the customer's contract allows (LPC/LPP-042). Read as the connection's bounds.

### S2

EN 50491-12-2: how an energy manager (CEM) and a device describe and control flexibility. PEBC
(power envelope based control) bounds a device's power; PPBC (power profile based control) lets
it offer alternative power sequences; FRBC (fill rate based control) describes storage.

### OpenADR 3

Open Automated Demand Response: a utility's server (VTN) sends events — prices, capacity limits —
to sites (VENs), which report usage back.

### CSIP-AUS, IEEE 2030.5

The Australian profile of IEEE 2030.5 for dynamic operating envelopes: per-site import and
export limits from a utility server, for a connection point identified by its NMI (national
metering identifier). Overlapping controls are ordered by their program's primacy, then by age.

### IEC 60870-5-104

The telecontrol protocol between a control centre and a substation or plant; its set-point
commands carry active-power limits. What a command's number means — which point, which unit,
what 100 % is — is in the operator's point list, not in the message.

### CLS.EEDI

The German interface between a grid backend and a control box behind a smart meter gateway:
power limits and failsafes for § 14a. Its delivery evidence says which limits a device accepted,
and when.
