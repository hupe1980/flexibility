//! OpenADR 3 (1.1.0) capacity limits and usage reports, behind the `openadr` feature.
//!
//! [`wire`] is the `openadr` crate these functions take and return: name its types through it
//! (`flexibility::openadr::wire::model::EventRequest`) and one copy is built.
//!
//! - [`limits`] (at the VEN): an event's `IMPORT_CAPACITY_LIMIT` and `EXPORT_CAPACITY_LIMIT`
//!   intervals as [`Limit`]s, a consumption cap and a feed-in cap, each over its interval's own
//!   window. Applied to an [`Envelope`](crate::Envelope), an interval that covers part of an ISP
//!   constrains the whole ISP, the strict reading.
//! - [`event`] (at the VTN): the inverse, caps as the event to publish, which [`limits`] reads
//!   back unchanged.
//! - [`usage`]: a report resource's `USAGE` readings (energy per interval) as average power
//!   per ISP.
//!
//! The `openadr` crate's `IntervalExpander` places the intervals in time: inherited periods,
//! subdivided payloads, an event's `duration` looping and truncating. A payload's `type` may be a
//! `payloadLabel`; it then has its descriptor's type and units. A value's unit comes from the
//! event's payload descriptor, or its programme's (User Guide §7.6), and is required:
//! *"meaning is indicated by units in associated eventPayloadDescriptor"* (the payload
//! definitions), so there is no default, and this crate does not guess. Limits are `KW`, usage
//! `KWH`; both are exact decimals, so a limit must be whole watts, and usage is rounded only as
//! named.
//!
//! ```
//! use flexibility::openadr::{self, wire::model::{EventRequest, ObjectId}};
//! use flexibility::{Envelope, Grid, IspDuration, Limit, Provenance, Window, w};
//! # use flexibility::jiff::{Timestamp, tz::TimeZone};
//! # let start: Timestamp = "2026-12-01T16:00:00Z".parse()?;
//! let grid = Grid::new(start, IspDuration::FIFTEEN_MINUTES, 8, TimeZone::UTC)?;
//! let fms = Provenance::new("fms.example", "site-7", start);
//!
//! // The VTN publishes 250.001 kW for the first hour: exact, no float on the way.
//! let hour = Window::new(start, "2026-12-01T17:00:00Z".parse()?)?;
//! let cap = Limit::consumption_cap(hour, w!(250_001), fms.clone());
//! let json = serde_json::to_string(&openadr::event(ObjectId::new("site-caps")?, &[cap.clone()])?)?;
//! assert!(json.contains(r#""values":[250.001]"#) && json.contains(r#""duration":"PT1H""#));
//!
//! // The VEN reads it back as the same cap and keeps its plan within it.
//! let received: EventRequest = serde_json::from_str(&json)?;
//! let horizon = Window::new(grid.start(), grid.end())?;
//! let caps = openadr::limits(&received, None, horizon, start, &fms)?;
//! assert_eq!(caps, [cap]);
//! let envelope = Envelope::unbounded(grid).apply(&caps[0])?;
//! assert_eq!(envelope.bounds(3).unwrap().max(), Some(w!(250_001)));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};

use crate::power::div_round;
use crate::{Error, Grid, Limit, Power, Provenance, Rounding, Series, Window};

/// The `openadr` crate (OpenADR 3 1.1.0) this feature maps to.
pub use ::openadr as wire;

use wire::core::{ExpandedInterval, IntervalExpander};
use wire::model::{
    Decimal, Duration, EventPayloadDescriptor, EventRequest, Interval, IntervalPeriod, ObjectId,
    PayloadType, Program, ReadingType, ReportRequest, StartTime, Unit, Value, ValuesMap,
    resolve_payload_type,
};

const PROTOCOL: &str = "OpenADR";
const IMPORT: &str = "IMPORT_CAPACITY_LIMIT";
const EXPORT: &str = "EXPORT_CAPACITY_LIMIT";
const USAGE: &str = "USAGE";

fn refuse(field: &'static str, value: &impl ToString, reason: &'static str) -> Error {
    Error::Unrepresentable {
        protocol: PROTOCOL,
        field,
        value: value.to_string(),
        reason,
    }
}

fn to_wire(t: Timestamp) -> wire::model::Timestamp {
    t.into()
}

fn from_wire(t: wire::model::Timestamp) -> Timestamp {
    t.into()
}

fn expanded(e: &impl ToString) -> Error {
    refuse("intervals", e, "cannot be placed in time")
}

/// The one value of a payload, as `(mantissa, scale)` and its text: a number, or refused.
fn decimal(field: &'static str, values: &[Value]) -> Result<((i128, u32), String), Error> {
    match values {
        [v] => v
            .as_decimal()
            .map(|d| ((d.mantissa(), d.scale()), d.to_string()))
            .ok_or_else(|| refuse(field, &format!("{v:?}"), "is not a number")),
        _ => Err(refuse(
            field,
            &format!("{} values", values.len()),
            "has not exactly one value",
        )),
    }
}

/// `mantissa · 10^-scale · factor / divisor` as watts, rounded as named.
fn scaled(
    field: &'static str,
    (mantissa, scale): (i128, u32),
    factor: i128,
    divisor: i128,
    rounding: Rounding,
) -> Result<Power, Error> {
    let too_big = || refuse(field, &mantissa, "is outside the range of watts");
    let n = mantissa.checked_mul(factor).ok_or_else(too_big)?;
    let d = 10_i128
        .checked_pow(scale)
        .and_then(|p| p.checked_mul(divisor))
        .ok_or_else(too_big)?;
    let w = div_round(n, d, rounding)?;
    i64::try_from(w)
        .map(Power::from_watts)
        .map_err(|_| too_big())
}

/// `program` if it is `event`'s: a programme with another id contributes nothing [UG §7.6].
fn own_program<'a>(event: &EventRequest, program: Option<&'a Program>) -> Option<&'a Program> {
    program.filter(|p| p.id == event.program_id)
}

/// The unit of the payload whose wire `type` is `payload` (a label or an enumerated type): the
/// event's own descriptor, whole, else its programme's default [UG §7.6].
fn unit_of<'a>(
    event: &'a EventRequest,
    program: Option<&'a Program>,
    payload: &str,
) -> Option<&'a Unit> {
    event
        .payload_descriptor(payload)
        .or_else(|| {
            own_program(event, program)?
                .content
                .event_payload_descriptor(payload)
        })
        .and_then(|d| d.units.as_ref())
}

/// The enumerated type behind a payload's wire `type`: a label resolves to its descriptor's
/// `payloadType`, the event's descriptors before its programme's [CL API-17].
fn type_of<'a>(
    event: &'a EventRequest,
    program: Option<&'a Program>,
    wire: &'a PayloadType,
) -> &'a str {
    let programme = own_program(event, program)
        .into_iter()
        .flat_map(|p| p.content.event_payload_descriptors.iter().flatten());
    resolve_payload_type(
        wire,
        event.payload_descriptors.iter().flatten().chain(programme),
    )
    .as_str()
}

/// The capacity limits `event` sets within `window`: one [`Limit`] per interval with an
/// `IMPORT_CAPACITY_LIMIT` (a consumption cap) or an `EXPORT_CAPACITY_LIMIT` (a feed-in cap),
/// labelled or not, in the event's order. Descriptors come from the event, else from `program` (the programme it
/// belongs to). `received` is the instant `StartTime::Now` (`0001-01-01`) means. An open-ended
/// interval lasts until `window` ends; an interval with `randomizeStart` *r* is held from its
/// start − *r* until its end + *r*, every instant any VEN may apply it. A VEN moves the intervals
/// after it by the same offset, so *r* holds for them too, until one names its own. Other payload types
/// (prices, subscriptions, reservations) are not limits and are left alone.
///
/// # Errors
/// [`Error::Unrepresentable`] for a limit without a `KW` descriptor, a value that is not one
/// non-negative whole number of watts, two limits of one type in an interval, a negative
/// `randomizeStart`, or intervals the expander cannot place; [`Error::EmptyWindow`] for a
/// zero-length interval among others (an event of nothing else is cancelled: no limits).
pub fn limits(
    event: &EventRequest,
    program: Option<&Program>,
    window: Window,
    received: Timestamp,
    provenance: &Provenance,
) -> Result<Vec<Limit>, Error> {
    let reaches = reaches(event, program)?;
    let widest = reaches.iter().flatten().max().copied().unwrap_or_default();
    // An interval outside `window` that a VEN may move into it counts too.
    let from = window.from().checked_sub(widest).unwrap_or(Timestamp::MIN);
    let until = window.until().checked_add(widest).unwrap_or(Timestamp::MAX);
    let labels = own_program(event, program)
        .and_then(|p| p.content.event_payload_descriptors.clone())
        .unwrap_or_default();
    let mut intervals = IntervalExpander::at(to_wire(received))
        .with_descriptors(labels)
        .expand_window(event, to_wire(from), to_wire(until))
        .map_err(|e| expanded(&e))?;
    // As the event lists them; the expander sorts by time.
    intervals.sort_by_key(|i| (i.occurrence, i.index, i.subinterval));
    let mut out = Vec::new();
    for interval in &intervals {
        let Some(reach) = reaches.get(interval.index).copied().flatten() else {
            continue;
        };
        let Some(span) = span(interval, reach, window)? else {
            continue;
        };
        for payload in [IMPORT, EXPORT] {
            let found = only(&interval.payloads, payload, |t| type_of(event, program, t))?;
            let Some(values) = found else {
                continue;
            };
            let wire = values.value_type.as_str();
            let unit = unit_of(event, program, wire);
            if unit != Some(&Unit::Kw) {
                return Err(refuse(
                    "units",
                    &format!("{wire}: {unit:?}"),
                    "is not KW; OpenADR names no default unit",
                ));
            }
            let (value, text) = decimal(payload, &values.values)?;
            let power = scaled(payload, value, 1_000, 1, Rounding::Exact).map_err(|e| match e {
                Error::Inexact { .. } => {
                    refuse(payload, &text, "kW is not a whole number of watts")
                }
                other => other,
            })?;
            if power < Power::ZERO {
                return Err(refuse(
                    payload,
                    &power,
                    "is negative; a capacity limit is a magnitude",
                ));
            }
            out.push(if payload == IMPORT {
                Limit::consumption_cap(span, power, provenance.clone())
            } else {
                Limit::feed_in_cap(span, power, provenance.clone())?
            });
        }
    }
    Ok(out)
}

/// The event that carries `limits` to a VEN, in programme `program`: each consumption cap an
/// `IMPORT_CAPACITY_LIMIT`, each feed-in cap an `EXPORT_CAPACITY_LIMIT` of its magnitude, in exact
/// `KW` with a `KW` descriptor, one interval per limit in the order given. Caps that follow one
/// another without a gap, all of one length, share the event's period; others carry their own.
/// [`limits`] over a window holding them, with their provenance, gives `limits` back, also
/// through JSON. Targets, name, priority and report descriptors are the caller's to set.
///
/// # Errors
/// [`Error::Unrepresentable`] for no limits, a limit that is not one consumption or feed-in cap
/// of at least 0 W (a band, a floor), a window that starts off a whole second (OpenADR 3
/// timestamps carry seconds), a fraction of a kW at 10¹⁵ W or more (more digits than a JSON
/// number is sure to carry), or a window OpenADR's duration cannot hold.
pub fn event(program: ObjectId, limits: &[Limit]) -> Result<EventRequest, Error> {
    let (first, rest) = limits.split_first().ok_or_else(|| {
        refuse(
            "intervals",
            &"0 limits",
            "is empty; an event carries limits",
        )
    })?;
    let length = |l: &Limit| l.window().from().duration_until(l.window().until());
    let shared = rest.iter().zip(limits).all(|(next, prev)| {
        next.window().from() == prev.window().until() && length(next) == length(first)
    });
    let period = |l: &Limit| -> Result<IntervalPeriod, Error> {
        let w = l.window();
        let duration = Duration::try_from(length(l))
            .map_err(|_| refuse("duration", &w, "does not fit an OpenADR duration"))?;
        Ok(IntervalPeriod::new(
            StartTime::At(to_wire(w.from())),
            duration,
        ))
    };
    let mut types = Vec::new();
    let mut intervals = Vec::with_capacity(limits.len());
    for (id, limit) in limits.iter().enumerate() {
        let from = limit.window().from();
        if from.subsec_nanosecond() != 0 {
            return Err(refuse(
                "start",
                &from,
                "is not a whole second, all an OpenADR 3 timestamp carries",
            ));
        }
        let b = limit.bounds();
        let (payload, watts) = match (b.min(), b.max()) {
            (None, Some(max)) if max >= Power::ZERO => (IMPORT, max),
            (Some(min), None) if min <= Power::ZERO => (EXPORT, min.checked_neg()?),
            _ => {
                return Err(refuse(
                    "bounds",
                    &b,
                    "is not one consumption or feed-in cap of at least 0 W, all OpenADR's capacity limits carry",
                ));
            }
        };
        let value = kw(payload, watts)?;
        let id = i32::try_from(id).map_err(|_| {
            refuse(
                "intervals",
                &limits.len(),
                "is more than an interval id counts",
            )
        })?;
        let mut interval = Interval::new(id, vec![ValuesMap::single(kind(payload)?, value)]);
        if !shared {
            interval = interval.with_period(period(limit)?);
        }
        intervals.push(interval);
        if !types.contains(&payload) {
            types.push(payload);
        }
    }
    let descriptors = types
        .into_iter()
        .map(|t| Ok(EventPayloadDescriptor::new(kind(t)?).with_units(Unit::Kw)))
        .collect::<Result<_, Error>>()?;
    let event = EventRequest::new(program)
        .with_intervals(intervals)
        .with_payload_descriptors(descriptors);
    Ok(if shared {
        event.with_interval_period(period(first)?)
    } else {
        event
    })
}

fn kind(name: &'static str) -> Result<PayloadType, Error> {
    name.parse()
        .map_err(|_| refuse("type", &name, "is not an OpenADR payload type"))
}

/// `watts` as kW: an integer when whole, else three decimals. Below 10¹⁵ W that is at most
/// fifteen significant digits, which a JSON number (binary64) always carries exactly.
fn kw(payload: &'static str, watts: Power) -> Result<Value, Error> {
    let w = watts.watts();
    if w % 1_000 == 0 {
        return Ok(Value::Integer(w / 1_000));
    }
    if w >= 1_000_000_000_000_000 {
        return Err(refuse(
            payload,
            &watts,
            "has a fraction of a kW beyond the fifteen digits OpenADR's JSON carries exactly",
        ));
    }
    Ok(Value::Number(Decimal::new(w, 3)))
}

/// The one payload in an interval whose `type` resolves to `name`, if any; two are refused,
/// naming both `type`s, rather than one of them silently read.
fn only<'a, 'b>(
    payloads: &'a [Arc<ValuesMap>],
    name: &'static str,
    resolve: impl Fn(&'a PayloadType) -> &'b str,
) -> Result<Option<&'a ValuesMap>, Error> {
    let mut found = payloads
        .iter()
        .map(Arc::as_ref)
        .filter(|p| resolve(&p.value_type) == name);
    let first = found.next();
    if let (Some(a), Some(b)) = (first, found.next()) {
        return Err(refuse(
            name,
            &format!("{} and {}", a.value_type.as_str(), b.value_type.as_str()),
            "both resolve to this type in one interval",
        ));
    }
    Ok(first)
}

/// How far a VEN may move each interval that sets a capacity limit, by the interval's place in the
/// event; `None` for the others [UG §intervalPeriod.randomizeStart].
///
/// A VEN draws once and moves every later interval by the same offset, until one names a
/// `randomizeStart` of its own. An interval without one is held for the wider of that range and the
/// event's default, whichever a VEN goes by.
fn reaches(
    event: &EventRequest,
    program: Option<&Program>,
) -> Result<Vec<Option<SignedDuration>>, Error> {
    let randomize = |p: &Option<IntervalPeriod>| p.as_ref()?.randomize_start.clone();
    let default = randomize(&event.interval_period);
    let mut carried = None;
    let intervals = event.intervals.iter().flatten().enumerate();
    intervals
        .map(|(index, interval)| {
            let own = randomize(&interval.interval_period);
            let wider = if own.is_some() { &None } else { &default };
            if own.is_some() || index == 0 {
                carried = own.clone().or_else(|| default.clone());
            }
            let limits =
                |p: &ValuesMap| matches!(type_of(event, program, &p.value_type), IMPORT | EXPORT);
            if !interval.payloads.iter().any(limits) {
                return Ok(None);
            }
            Ok(Some(reach(carried.as_ref())?.max(reach(wider.as_ref())?)))
        })
        .collect()
}

/// The length of a `randomizeStart`; zero without one.
fn reach(r: Option<&Duration>) -> Result<SignedDuration, Error> {
    let Some(r) = r else {
        return Ok(SignedDuration::ZERO);
    };
    let nanos = r
        .as_nanos()
        .ok_or_else(|| refuse("randomizeStart", r, "is not a fixed length"))?;
    if nanos < 0 {
        return Err(refuse(
            "randomizeStart",
            r,
            "is negative; it is the length of a range",
        ));
    }
    i64::try_from(nanos)
        .map(SignedDuration::from_nanos)
        .map_err(|_| refuse("randomizeStart", r, "is outside the time range"))
}

/// The window an interval holds: its start until its end, each `reach` further out, or until
/// `window`'s end if it has none. `None` if that is outside `window`.
fn span(
    interval: &ExpandedInterval,
    reach: SignedDuration,
    window: Window,
) -> Result<Option<Window>, Error> {
    let outside = || refuse("randomizeStart", &reach, "reaches outside the time range");
    let start = from_wire(interval.start);
    let from = start.checked_sub(reach).map_err(|_| outside())?;
    let end = interval.end.map(from_wire);
    let until = match end {
        Some(end) => end.checked_add(reach).map_err(|_| outside())?,
        None => window.until(),
    };
    if from >= window.until() || until <= window.from() {
        return Ok(None);
    }
    if let Some(end) = end {
        // Without length it is never in force, wherever a VEN moves it.
        Window::new(start, end)?;
    }
    Window::new(from, until).map(Some)
}

/// Refuses readings of payload type `wire` unless their descriptor says `KWH` and, if it names a
/// reading type, one of measured energy: a forecast has the same payload type.
fn measured_kwh(report: &ReportRequest, wire: &str) -> Result<(), Error> {
    let descriptor = report.payload_descriptor(wire);
    let units = descriptor.and_then(|d| d.units.as_ref());
    if units != Some(&Unit::Kwh) {
        return Err(refuse(
            "units",
            &format!("{wire}: {units:?}"),
            "is not KWH; OpenADR names no default unit",
        ));
    }
    match descriptor.and_then(|d| d.reading_type.as_ref()) {
        None | Some(ReadingType::DirectRead | ReadingType::Estimated | ReadingType::Summed) => {
            Ok(())
        }
        Some(other) => Err(refuse(
            "readingType",
            &other.as_str(),
            "is not a measured amount of energy",
        )),
    }
}

/// The average power per ISP of `grid` from the `USAGE` readings of resource `resource` in
/// `report`, labelled or not: energy per interval (`KWH`) ÷ the ISP length, rounded as named. `event` places
/// readings that carry only the event's interval ids. Every interval must be exactly one ISP
/// of `grid`, and every ISP must have one reading: a missing quarter is refused, not invented.
/// `USAGE` is consumed energy, so the power is never negative.
///
/// A `readingType` must be `DIRECT_READ`, `ESTIMATED` or `SUMMED` if the descriptor has one: a
/// `FORECAST` is not a measurement.
///
/// # Errors
/// [`Error::Unrepresentable`] for a missing or repeated resource, `USAGE` without `KWH` units,
/// another `readingType`, a
/// reading that is not one non-negative number or appears twice in one interval, an interval
/// that is not one ISP of `grid`, an ISP read twice or not at all, or intervals the expander
/// cannot place; [`Error::Inexact`] for a fraction of a watt under [`Rounding::Exact`].
pub fn usage(
    report: &ReportRequest,
    resource: &str,
    event: Option<&EventRequest>,
    grid: &Grid,
    rounding: Rounding,
) -> Result<Series<Power>, Error> {
    let descriptors = report.payload_descriptors.iter().flatten();
    let mut named = report
        .resources
        .iter()
        .filter(|r| r.resource_name.as_str() == resource);
    let r = named
        .next()
        .ok_or_else(|| refuse("resourceName", &resource, "is not in the report"))?;
    if named.next().is_some() {
        return Err(refuse(
            "resourceName",
            &resource,
            "appears twice in the report",
        ));
    }
    // A reading has a time of its own: a start of "now" lands outside every grid.
    let expander = IntervalExpander::at(wire::model::Timestamp::MIN);
    let readings = expander.expand_report(r, event).map_err(|e| expanded(&e))?;
    let seconds = i128::from(grid.isp().minutes()) * 60;
    let mut values: Vec<Option<Power>> = vec![None; grid.count() as usize];
    for reading in &readings {
        let found = only(&reading.payloads, USAGE, |t| {
            resolve_payload_type(t, descriptors.clone()).as_str()
        })?;
        let Some(payload) = found else {
            continue;
        };
        let wire = payload.value_type.as_str();
        measured_kwh(report, wire)?;
        let from = from_wire(reading.start);
        let Some(until) = reading.end.map(from_wire) else {
            return Err(refuse(
                "intervalPeriod",
                &from,
                "has no end; a reading is one ISP",
            ));
        };
        let isp = grid
            .isps(Window::new(from, until)?)
            .filter(|r| r.start() == r.end())
            .map(|r| *r.start())
            .filter(|&isp| {
                grid.interval(isp)
                    .is_some_and(|w| w.from() == from && w.until() == until)
            })
            .ok_or_else(|| {
                refuse(
                    "intervalPeriod",
                    &from,
                    "is not exactly one ISP of the grid",
                )
            })?;
        let (value, text) = decimal(USAGE, &payload.values)?;
        if value.0 < 0 {
            return Err(refuse(
                USAGE,
                &text,
                "is negative; USAGE is consumed energy",
            ));
        }
        let power = scaled(USAGE, value, 3_600_000, seconds, rounding)?;
        let slot = &mut values[(isp - grid.first()) as usize];
        if slot.replace(power).is_some() {
            return Err(refuse("intervalPeriod", &from, "is read twice"));
        }
    }
    let values = grid
        .numbers()
        .zip(values)
        .map(|(isp, v)| {
            v.ok_or_else(|| {
                let label = grid
                    .label(isp)
                    .map_or_else(|| isp.to_string(), |l| l.to_string());
                refuse("intervals", &label, "has no USAGE reading")
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    Series::new(grid.clone(), values)
}
