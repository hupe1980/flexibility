//! CLS.EEDI (KEO, FNN control box) power limits as limits and back, behind the `cls` feature.
//!
//! A grid backend sends a CLS.EEDI `control` to the local device behind a smart meter gateway:
//! a consumption or production limit in whole watts, active or not, lasting `duration` seconds
//! from receipt or until the next control, and failsafe values the device falls back to. This
//! is the § 14a EnWG path in Germany: apply the limits to an [`Envelope`](crate::Envelope) that
//! carries the § 14a [`Guarantee`](crate::Guarantee), and a cap below the minimum is refused.
//!
//! - A **consumption** limit of p W is a consumption cap of p; a **production** limit of p W is
//!   a feed-in cap of p. Both are magnitudes on the wire.
//! - The duration starts when the control arrives; this crate has no clock, so the caller passes
//!   the instant, and the horizon a limit without a duration lasts until.
//! - **Evidence.** [`in_force`] reads a device's delivery records as the caps its equipment held,
//!   for [`Limit::check`] against the measured power.
//! - An inactive limit sets nothing. An active limit of 0 W or a zero duration is what CLS.EEDI
//!   itself refuses, and is refused here too.
//!
//! ```
//! use flexibility::cls::{self, wire};
//! use flexibility::{Provenance, kw};
//! # use flexibility::jiff::Timestamp;
//! let received: Timestamp = "2026-12-01T16:00:00Z".parse()?;
//! let horizon: Timestamp = "2026-12-02T00:00:00Z".parse()?;
//! let control: wire::wire::Control = serde_json::from_str(
//!     r#"{"limits": {"power": {"active": {"consumption": {"value": 4200, "active": true, "duration": 7200}}}}}"#,
//! )?;
//! let dso = Provenance::new("dso.example", "cls-17", received);
//! let caps = cls::limits(&control, received, horizon, &dso)?;
//! assert_eq!(caps[0].bounds().max(), Some(kw!(4.2)));
//! assert_eq!(caps[0].window().until(), "2026-12-01T18:00:00Z".parse()?);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::collections::BTreeMap;

use jiff::{SignedDuration, Timestamp};

use crate::{Error, Limit, Power, Provenance, Window};

/// The `cls-eedi` crate this feature maps to.
pub use ::cls_eedi as wire;

use wire::engine::Evidence;
use wire::wire::{Control, Limit as WireLimit, Power as Directions};

const PROTOCOL: &str = "CLS.EEDI";

fn refuse(field: &'static str, value: &impl ToString, reason: &'static str) -> Error {
    Error::Unrepresentable {
        protocol: PROTOCOL,
        field,
        value: value.to_string(),
        reason,
    }
}

fn magnitude(field: &'static str, watts: i64) -> Result<Power, Error> {
    if watts < 0 {
        return Err(refuse(
            field,
            &watts,
            "is negative; a CLS.EEDI limit is a magnitude",
        ));
    }
    Ok(Power::from_watts(watts))
}

fn cap(
    field: &'static str,
    window: Window,
    p: Power,
    provenance: &Provenance,
) -> Result<Limit, Error> {
    if field.starts_with("consumption") {
        Ok(Limit::consumption_cap(window, p, provenance.clone()))
    } else {
        Limit::feed_in_cap(window, p, provenance.clone())
    }
}

/// The power of an active limit, as CLS.EEDI allows it: above 0 W, not for zero seconds.
fn active(field: &'static str, limit: &WireLimit) -> Result<Power, Error> {
    let p = magnitude(field, limit.value)?;
    if p == Power::ZERO {
        return Err(refuse(
            field,
            &p,
            "is active at 0 W, which CLS.EEDI refuses; deactivate it instead",
        ));
    }
    if limit.duration == Some(0) {
        return Err(refuse("duration", &0, "is zero, which CLS.EEDI refuses"));
    }
    Ok(p)
}

/// When a duration that started at `received` runs out.
fn expiry(received: Timestamp, seconds: u32) -> Result<Timestamp, Error> {
    received
        .checked_add(SignedDuration::from_secs(i64::from(seconds)))
        .map_err(|_| {
            refuse(
                "duration",
                &seconds,
                "ends outside the representable time range",
            )
        })
}

/// The limits a control sets, received at `received`: each active one from then until its
/// duration runs out, or until `horizon` without one. Inactive limits set nothing.
///
/// # Errors
/// [`Error::Unrepresentable`] for a negative value, an active limit of 0 W or a zero duration;
/// [`Error::EmptyWindow`] for a horizon not after `received`.
pub fn limits(
    control: &Control,
    received: Timestamp,
    horizon: Timestamp,
    provenance: &Provenance,
) -> Result<Vec<Limit>, Error> {
    let Some(limits) = &control.limits else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (field, limit) in [
        ("consumption limit", limits.consumption.as_ref()),
        ("production limit", limits.production.as_ref()),
    ] {
        let Some(limit) = limit else { continue };
        if !limit.active {
            continue;
        }
        let p = active(field, limit)?;
        let until = limit
            .duration
            .map_or(Ok(horizon), |s| expiry(received, s))?;
        out.push(cap(field, Window::new(received, until)?, p, provenance)?);
    }
    Ok(out)
}

/// The caps a device's equipment held until `until`, from its delivery evidence in any order
/// (`LocalDevice::evidence`, or the JSON a control box or gateway exported).
///
/// Records are not limits of their own: in an [`Envelope`](crate::Envelope) the strictest would
/// win over a cap the operator had since loosened. A control holds from the instant the equipment
/// accepted it until its duration, counted from receipt, runs out or the next accepted control of
/// the same direction replaces it. A replaced cap never comes back, and a refused control changes
/// nothing. A control received at or after `until` is left out.
///
/// A device numbers its records without gaps (`sequence`). That order counts, also within one
/// second, and a number missing between two records is refused. What came before the first record
/// or after the last does not show. Records are unsigned, and a failsafe setting in them does not
/// say when the equipment fell back to it.
///
/// Each cap's provenance is `issuer`, the request id and the instant of receipt. Caps are
/// ordered by start, consumption first.
///
/// ```
/// use flexibility::cls;
/// use flexibility::{Window, kw};
/// use cls::wire::engine::Evidence;
/// # use flexibility::jiff::Timestamp;
/// // 4.2 kW for an hour; half an hour later 8 kW, until further notice.
/// let records: Vec<Evidence> = serde_json::from_str(r#"[
///   {"path": "gateway", "route": "site-7", "sequence": 1, "requestId": "a",
///    "receivedAt": 1796140800, "completedAt": 1796140800, "errorNumber": 0,
///    "limits": {"consumption": {"value": 4200, "active": true, "duration": 3600}}},
///   {"path": "gateway", "route": "site-7", "sequence": 2, "requestId": "b",
///    "receivedAt": 1796142600, "completedAt": 1796142600, "errorNumber": 0,
///    "limits": {"consumption": {"value": 8000, "active": true}}}]"#)?;
/// let t = |s: &str| s.parse::<Timestamp>();
/// let caps = cls::in_force(&records, t("2026-12-01T18:00:00Z")?, "dso.example")?;
/// assert_eq!(caps[0].window(), Window::new(t("2026-12-01T16:00:00Z")?, t("2026-12-01T16:30:00Z")?)?);
/// assert_eq!(caps[1].window(), Window::new(t("2026-12-01T16:30:00Z")?, t("2026-12-01T18:00:00Z")?)?);
/// assert_eq!(caps[1].bounds().max(), Some(kw!(8)));
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
/// [`Error::Unrepresentable`] naming the field: `sequence` for a missing number or one with two
/// contents (an identical record counts once); `errorNumber` or `completedAt` for a limit whose
/// outcome is not known yet; `completedAt` or `dispatchedAt` for times out of order; `route` for
/// records of two devices; and what [`limits`] refuses.
pub fn in_force<'a>(
    records: impl IntoIterator<Item = &'a Evidence>,
    until: Timestamp,
    issuer: &str,
) -> Result<Vec<Limit>, Error> {
    let mut numbered: BTreeMap<u64, &Evidence> = BTreeMap::new();
    let mut route: Option<&str> = None;
    for record in records {
        if *route.get_or_insert(&record.route) != record.route {
            return Err(refuse(
                "route",
                &record.route,
                "is a second device; read one device at a time",
            ));
        }
        if *numbered.entry(record.sequence).or_insert(record) != record {
            return Err(refuse(
                "sequence",
                &record.sequence,
                "numbers two different records",
            ));
        }
    }
    let mut accepted = Vec::with_capacity(numbered.len());
    let mut missing = None;
    for (sequence, record) in numbered {
        if let Some(missing) = missing.filter(|&m| m != sequence) {
            return Err(refuse(
                "sequence",
                &missing,
                "is missing: that record may hold an accepted control",
            ));
        }
        // Cannot have held before `until`, whatever the equipment answers.
        if instant("receivedAt", record.received_at)? >= until {
            missing = None;
            continue;
        }
        missing = sequence.checked_add(1);
        // A failsafe setting alone limits nothing until the device falls back to it.
        let Some(limits) = &record.limits else {
            continue;
        };
        let (completed, code) = outcome(record)?;
        if code == 0 {
            accepted.push((completed, record, limits));
        }
    }

    let mut caps = Vec::new();
    for (field, of) in [
        (
            "consumption limit",
            (|l| l.consumption.as_ref()) as fn(&Directions<WireLimit>) -> Option<&WireLimit>,
        ),
        ("production limit", |l| l.production.as_ref()),
    ] {
        let mut controls = accepted
            .iter()
            .filter_map(|&(completed, record, limits)| Some((completed, record, of(limits)?)))
            .peekable();
        while let Some((completed, record, limit)) = controls.next() {
            let next = controls.peek().map(|&(completed, ..)| completed);
            if next.is_some_and(|next| next < completed) {
                return Err(refuse(
                    "completedAt",
                    &record.request_id,
                    "is after that of the control that replaced it",
                ));
            }
            if !limit.active {
                continue;
            }
            let p = active(field, limit)?;
            let received = instant("receivedAt", record.received_at)?;
            let from = instant("completedAt", completed)?;
            let mut end = until;
            if let Some(seconds) = limit.duration {
                end = end.min(expiry(received, seconds)?);
            }
            if let Some(replaced) = next {
                end = end.min(instant("completedAt", replaced)?);
            }
            // Expired before the equipment accepted it, replaced at once, or after `until`.
            if let Ok(window) = Window::new(from, end) {
                let provenance = Provenance::new(issuer, &*record.request_id, received);
                caps.push(cap(field, window, p, &provenance)?);
            }
        }
    }
    // Stable: consumption stays before production.
    caps.sort_by_key(|c| c.window().from());
    Ok(caps)
}

/// When the equipment answered, and what; refused while unknown or if the times contradict.
fn outcome(record: &Evidence) -> Result<(i64, u64), Error> {
    let unknown = |field| {
        refuse(
            field,
            &record.request_id,
            "is absent: the outcome of this control is not known yet",
        )
    };
    let code = record.error_number.ok_or_else(|| unknown("errorNumber"))?;
    let completed = record.completed_at.ok_or_else(|| unknown("completedAt"))?;
    if completed < record.received_at {
        return Err(refuse(
            "completedAt",
            &record.request_id,
            "is before receivedAt",
        ));
    }
    if record
        .dispatched_at
        .is_some_and(|d| d < record.received_at || completed < d)
    {
        return Err(refuse(
            "dispatchedAt",
            &record.request_id,
            "is not between receivedAt and completedAt",
        ));
    }
    Ok((completed, code))
}

fn instant(field: &'static str, seconds: i64) -> Result<Timestamp, Error> {
    Timestamp::from_second(seconds)
        .map_err(|_| refuse(field, &seconds, "is outside the representable time range"))
}

/// The failsafe caps a control sets, over `window`: the time the caller expects the device to
/// fall back to them (after the gateway connection is lost).
///
/// # Errors
/// [`Error::Unrepresentable`] for a negative value.
pub fn failsafe(
    control: &Control,
    window: Window,
    provenance: &Provenance,
) -> Result<Vec<Limit>, Error> {
    let Some(f) = &control.failsafes else {
        return Ok(Vec::new());
    };
    [
        ("consumption failsafe", f.consumption),
        ("production failsafe", f.production),
    ]
    .into_iter()
    .filter_map(|(field, w)| w.map(|w| (field, w)))
    .map(|(field, w)| cap(field, window, magnitude(field, w)?, provenance))
    .collect()
}

/// The control that carries `limit` at instant `at`: an active consumption or production limit
/// in whole watts, with the seconds left until the limit's window ends. Reading it back at `at`
/// gives the limit from `at` on.
///
/// # Errors
/// [`Error::Unrepresentable`] for a band (both bounds), a consumption cap below zero or a
/// feed-in cap above zero, a cap of 0 W (CLS.EEDI has no active 0 W limit), a window not in
/// force at `at`, or one whose time left at `at` is not whole seconds.
pub fn control(limit: &Limit, at: Timestamp) -> Result<Control, Error> {
    let w = limit.window();
    if !(w.from() <= at && at < w.until()) {
        return Err(refuse(
            "duration",
            &w,
            "is not in force at the instant given",
        ));
    }
    let left = at.duration_until(w.until());
    if left.subsec_nanos() != 0 {
        return Err(refuse(
            "duration",
            &w,
            "is not a whole number of seconds from the instant given; CLS.EEDI counts whole seconds",
        ));
    }
    let seconds = u32::try_from(left.as_secs())
        .map_err(|_| refuse("duration", &w, "is longer than CLS.EEDI's duration holds"))?;
    let b = limit.bounds();
    let limits = match (b.min(), b.max()) {
        (None, Some(max)) if max > Power::ZERO => {
            Directions::consumption(WireLimit::active(max.watts()).lasting(seconds))
        }
        (Some(min), None) if min < Power::ZERO => {
            Directions::production(WireLimit::active(min.checked_neg()?.watts()).lasting(seconds))
        }
        _ => {
            return Err(refuse(
                "limits",
                &b,
                "is not one consumption or feed-in cap above 0 W, which is all CLS.EEDI carries",
            ));
        }
    };
    Ok(Control::limits(limits))
}
