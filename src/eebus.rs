//! EEBUS LPC and LPP limits as [`Limit`]s and back, behind the `eebus` feature.
//!
//! Both use cases take a non-negative magnitude in watts; LPP's is negated on the wire
//! [LPC-001, LPP-001] (the `eebus` crate's sign table). So an LPC limit is a consumption
//! maximum and an LPP limit a feed-in minimum, in this crate's one sign: consumption positive.
//! An EEBUS duration starts when the write arrives [LPC/LPP-004]; this crate has no clock, so
//! the caller passes the instant. A write without a duration stands until it is released or
//! replaced; [`write_open`] sends one, and [`limit`] reads it until the caller's horizon.
//!
//! One Energy Guard serves LPC and LPP, built from [`FailsafeValues`]: a limit per direction
//! and one least time the device holds it, 2 to 24 hours [LPC/LPP-021, -022].
//! [`write_failsafe`] states a control box's planned caps as those values; [`failsafe`](fn@failsafe)
//! reads one direction's applied [`Failsafe`] back as the cap from the instant the device entered
//! failsafe.
//!
//! [`nominal_max`] reads the most a device can draw or feed in [LPC/LPP-041], or what an energy
//! manager's contract allows [LPC/LPP-042], as the connection's [`Bounds`].
//!
//! A device may acknowledge a fraction of a watt (4 200.5 W). The readers take a [`Rounding`]:
//! [`Rounding::Exact`] refuses it, [`Rounding::TowardZero`] takes the whole watts below the
//! magnitude, which is the stricter cap for LPC and LPP alike.
//!
//! ```
//! use flexibility::eebus::{self, Direction, LimitWrite};
//! use flexibility::{Provenance, Rounding, kw};
//! use std::time::Duration;
//! # use flexibility::jiff::Timestamp;
//! let received: Timestamp = "2026-12-01T16:00:00Z".parse()?;
//! let horizon: Timestamp = "2026-12-02T00:00:00Z".parse()?;
//! let box_ = Provenance::new("dso.example", "lpc", received);
//!
//! let write = LimitWrite::active_for(4_200, Duration::from_secs(7_200));
//! let cap = eebus::limit(Direction::Consumption, &write, received, horizon, Rounding::Exact, box_.clone())?
//!     .expect("active");
//! assert_eq!(cap.bounds().max(), Some(kw!(4.2)));
//! assert_eq!(cap.window().until(), "2026-12-01T18:00:00Z".parse()?);
//!
//! // Acknowledged as 4 200.5 W: toward zero, the device is held to 4 200 W.
//! let ack = LimitWrite::active(eebus::ScaledNumber::new(42_005, -1));
//! let cap = eebus::limit(Direction::Consumption, &ack, received, horizon, Rounding::TowardZero, box_)?
//!     .expect("active");
//! assert_eq!(cap.bounds().max(), Some(kw!(4.2)));
//! assert_eq!(cap.window().until(), horizon);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use crate::power::{DecimalFault, decimal_watts};
use crate::{Bounds, Error, Limit, Power, Provenance, Rounding, Window};

/// The `eebus` crate this feature maps to.
pub use ::eebus as wire;
pub use ::eebus::model::{IntoScaled, ScaledNumber};
use ::eebus::usecases::limitation::InvalidFailsafe;
pub use ::eebus::usecases::limitation::{
    Direction, Failsafe, FailsafeValues, LimitWrite, NominalMax,
};

const PROTOCOL: &str = "EEBUS";

fn refuse(field: &'static str, value: &impl ToString, reason: &'static str) -> Error {
    Error::Unrepresentable {
        protocol: PROTOCOL,
        field,
        value: value.to_string(),
        reason,
    }
}

/// The magnitude in whole watts, rounded as named; a negative or absent value is refused,
/// naming `field`.
fn watts(field: &'static str, value: ScaledNumber, rounding: Rounding) -> Result<Power, Error> {
    let Some(number) = value.number.map(|n| i128::from(n.get())) else {
        return Err(refuse(field, &value, "has no number"));
    };
    if number < 0 {
        return Err(refuse(field, &value, "is negative; it is a magnitude"));
    }
    let scale = value.scale.map_or(0, |s| i32::from(s.get()));
    decimal_watts(number, scale, rounding).map_err(|fault| match fault {
        DecimalFault::Fraction => refuse(field, &value, "is not a whole number of watts"),
        DecimalFault::Range => refuse(field, &value, "is outside the range of watts"),
    })
}

fn cap(
    direction: Direction,
    value: ScaledNumber,
    window: Window,
    rounding: Rounding,
    provenance: Provenance,
) -> Result<Limit, Error> {
    let p = watts("limit", value, rounding)?;
    match direction {
        Direction::Consumption => Ok(Limit::consumption_cap(window, p, provenance)),
        Direction::Production => Limit::feed_in_cap(window, p, provenance),
    }
}

/// The limit an LPC (`Consumption`) or LPP (`Production`) write sets, received at `received`:
/// from then until its duration runs out, or until `horizon` if it has none. `None` for a
/// deactivated write. The value is rounded as named; [`Rounding::TowardZero`] never loosens it.
///
/// # Errors
/// [`Error::Unrepresentable`] for a negative value, a fraction of a watt under
/// [`Rounding::Exact`], a value beyond the range of watts or a duration that ends outside the
/// time range; [`Error::EmptyWindow`] for a zero duration or a horizon not after `received`.
pub fn limit(
    direction: Direction,
    write: &LimitWrite,
    received: Timestamp,
    horizon: Timestamp,
    rounding: Rounding,
    provenance: Provenance,
) -> Result<Option<Limit>, Error> {
    if !write.is_active {
        return Ok(None);
    }
    let until = match write.duration {
        Some(d) => SignedDuration::try_from(d)
            .ok()
            .and_then(|d| received.checked_add(d).ok())
            .ok_or_else(|| {
                refuse(
                    "duration",
                    &format!("{d:?}"),
                    "ends outside the representable time range",
                )
            })?,
        None => horizon,
    };
    cap(
        direction,
        write.value,
        Window::new(received, until)?,
        rounding,
        provenance,
    )
    .map(Some)
}

/// The cap a device in failsafe is held to [LPC/LPP-021, -022]: from `since`, the instant it
/// entered failsafe, for the failsafe's least duration. The device may stay longer, until an
/// Energy Guard returns; past the least duration nothing is guaranteed, so the window ends
/// there. The limit is rounded as for [`limit`].
///
/// # Errors
/// [`Error::Unrepresentable`] for a least duration outside 2 to 24 hours, an end outside the
/// time range, and what [`limit`] refuses of a value.
pub fn failsafe(
    direction: Direction,
    failsafe: &Failsafe,
    since: Timestamp,
    rounding: Rounding,
    provenance: Provenance,
) -> Result<Limit, Error> {
    let one = FailsafeValues::new(failsafe.duration_minimum);
    checked(&match direction {
        Direction::Consumption => one.consumption(failsafe.limit),
        Direction::Production => one.production(failsafe.limit),
    })?;
    let least = failsafe.duration_minimum;
    let until = SignedDuration::try_from(least)
        .ok()
        .and_then(|d| since.checked_add(d).ok())
        .ok_or_else(|| {
            refuse(
                "failsafe duration minimum",
                &format!("{least:?}"),
                "ends outside the representable time range",
            )
        })?;
    cap(
        direction,
        failsafe.limit,
        Window::new(since, until)?,
        rounding,
        provenance,
    )
}

/// The failsafe values a control box states for its planned caps: at most one per direction,
/// all of one length. Build the `EnergyGuardActor` from them, or pass them to
/// `require_failsafe`. Each cap's magnitude is its direction's limit; the common window length
/// is the Failsafe Duration Minimum, which LPC and LPP share [LPP-TS-041]. Read back per
/// direction from a window's start with [`failsafe`](fn@failsafe), each is its cap again.
///
/// ```
/// # use flexibility::eebus::{self, Direction};
/// # use flexibility::{Limit, Provenance, Window, kw};
/// # use flexibility::jiff::Timestamp;
/// # let from: Timestamp = "2026-12-01T16:00:00Z".parse()?;
/// # let ems = Provenance::new("ems.local", "failsafe-1", from);
/// let two_hours = Window::new(from, "2026-12-01T18:00:00Z".parse()?)?;
/// let draw = Limit::consumption_cap(two_hours, kw!(4.2), ems.clone());
/// let feed = Limit::feed_in_cap(two_hours, kw!(0), ems)?;
///
/// let values = eebus::write_failsafe([&draw, &feed])?;
/// assert_eq!(values.to_string(), "consumption 4200 W, production 0 W, for at least 7200 s");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
/// [`Error::Unrepresentable`], never a clamp: no cap or two in one direction (`failsafe`), caps
/// of unequal length or a length outside 2 to 24 hours [LPC/LPP-022] (`failsafe duration
/// minimum`), and the bounds [`write`](fn@write) refuses.
pub fn write_failsafe<'a>(
    caps: impl IntoIterator<Item = &'a Limit>,
) -> Result<FailsafeValues, Error> {
    let mut least: Option<Duration> = None;
    let mut values: Option<FailsafeValues> = None;
    for limit in caps {
        let (direction, magnitude) = magnitude(limit)?;
        let window = limit.window();
        let length = Duration::try_from(window.until().duration_since(window.from()))
            .map_err(|_| refuse("failsafe duration minimum", &window, "is negative"))?;
        if least.is_some_and(|l| l != length) {
            return Err(refuse(
                "failsafe duration minimum",
                &window,
                "differs between the directions; LPC and LPP share one",
            ));
        }
        least = Some(length);
        let v = values.unwrap_or(FailsafeValues::new(length));
        if v.limit(direction).is_some() {
            return Err(refuse("failsafe", &direction, "names a direction twice"));
        }
        values = Some(match direction {
            Direction::Consumption => v.consumption(magnitude),
            Direction::Production => v.production(magnitude),
        });
    }
    let values = values.ok_or_else(|| refuse("failsafe", &"no cap", "states no direction"))?;
    checked(&values)?;
    Ok(values)
}

/// The library's own range check [LPC/LPP-021, -022], as this crate's error.
fn checked(values: &FailsafeValues) -> Result<(), Error> {
    values.check().map_err(|e| match e {
        InvalidFailsafe::DurationMinimum(d) => refuse(
            "failsafe duration minimum",
            &format!("{d:?}"),
            "lies outside 2 to 24 hours",
        ),
        InvalidFailsafe::Limit { value, .. } => refuse(
            "limit",
            &value,
            "is not a finite number of watts at or above zero",
        ),
        _ => refuse(
            "failsafe",
            values,
            "is not a set of failsafe values a device holds",
        ),
    })
}

/// The connection's bounds from a nominal maximum: an appliance's own [LPC/LPP-041] or an
/// energy manager's contractual one [LPC/LPP-042]; both read alike. LPC gives at most +W, LPP
/// at least −W; the other side stays open. Rounded as for [`limit`].
///
/// # Errors
/// [`Error::Unrepresentable`] naming the `nominal max`: a negative or absent value, a fraction
/// of a watt under [`Rounding::Exact`], a value beyond the range of watts.
pub fn nominal_max(
    direction: Direction,
    nominal: NominalMax,
    rounding: Rounding,
) -> Result<Bounds, Error> {
    let p = watts("nominal max", nominal.scaled(), rounding)?;
    match direction {
        Direction::Consumption => Ok(Bounds::at_most(p)),
        Direction::Production => p.checked_neg().map(Bounds::at_least),
    }
}

/// The LPC or LPP write that carries `limit` at instant `at`: active, its magnitude in watts,
/// and the duration left until the limit's window ends. Reading the write back at `at` gives
/// the limit from `at` on.
///
/// # Errors
/// [`Error::Unrepresentable`] for what EEBUS cannot carry: both bounds, a consumption maximum
/// below zero or a feed-in minimum above zero, or a window not in force at `at` (a duration
/// starts when the write arrives).
pub fn write(limit: &Limit, at: Timestamp) -> Result<(Direction, LimitWrite), Error> {
    let (direction, magnitude) = carried(limit, at)?;
    let until = limit.window().until();
    let left = Duration::try_from(until.duration_since(at))
        .map_err(|_| refuse("duration", &until, "is not after the instant given"))?;
    Ok((direction, LimitWrite::active_for(magnitude, left)))
}

/// As [`write`](fn@write), without a duration: the device holds the limit until it is released
/// (`LimitWrite::deactivated()`) or replaced [LPC/LPP-004]. The window's end is not sent;
/// reading the write back at `at` with a horizon gives the limit until that horizon.
///
/// # Errors
/// As [`write`](fn@write).
pub fn write_open(limit: &Limit, at: Timestamp) -> Result<(Direction, LimitWrite), Error> {
    let (direction, magnitude) = carried(limit, at)?;
    Ok((direction, LimitWrite::active(magnitude)))
}

/// The use case and magnitude that carry `limit` at `at`, or why EEBUS cannot.
fn carried(limit: &Limit, at: Timestamp) -> Result<(Direction, i64), Error> {
    let window = limit.window();
    if at < window.from() || at >= window.until() {
        return Err(refuse(
            "duration",
            &format!("{} to {}", window.from(), window.until()),
            "is not in force at the instant given; an EEBUS duration starts when it is written",
        ));
    }
    magnitude(limit)
}

/// The use case and magnitude of `limit`'s one cap, or why EEBUS cannot carry it.
fn magnitude(limit: &Limit) -> Result<(Direction, i64), Error> {
    let bounds = limit.bounds();
    match (bounds.min(), bounds.max()) {
        (None, Some(max)) if max >= Power::ZERO => Ok((Direction::Consumption, max.watts())),
        (Some(min), None) if min <= Power::ZERO => min
            .watts()
            .checked_neg()
            .map(|m| (Direction::Production, m))
            .ok_or_else(|| refuse("limit", &min, "is outside the range of a magnitude")),
        _ => Err(refuse(
            "limit",
            &bounds,
            "EEBUS carries one cap: a consumption maximum of at least 0 W (LPC) or a \
             feed-in minimum of at most 0 W (LPP)",
        )),
    }
}
