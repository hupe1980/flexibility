//! CSIP-AUS dynamic operating envelopes (IEEE 2030.5), behind the `csip` feature.
//!
//! A CSIP-AUS utility server sends a connection point's import and export limits
//! (`opModImpLimW`, `opModExpLimW`) as DER controls: each with an interval, a program primacy
//! and a creation time, superseding or superseded by others. [`envelope`] reads them onto a
//! [`Grid`] as an [`Envelope`], naming the control that set each bound.
//!
//! - **Which control is in force** is the `ieee2030-5` crate's call
//!   ([`Timeline`]): the program of lower primacy number wins, then the
//!   newer control, then the greater mRID. Not the tightest: a later, looser envelope replaces an
//!   earlier one.
//! - **After an overlap**, the displaced control never runs again (IEEE 2030.5-2018) or resumes
//!   when the one above it ends (IEEE 2030.5-2023). CSIP-AUS prefers the second and accepts
//!   either, so [`envelope`] takes an [`Overlap`] and assumes none: pass what the device does.
//! - **Within an ISP** the control in force may change; the envelope takes the strictest value
//!   any instant of the ISP sees, so a plan inside it keeps every control. When import and
//!   export controls each hold for part of an ISP and together leave no constant power (import
//!   at most 1 kW, then an export limit of −2 kW that demands 2 kW of import), the envelope is
//!   refused with [`Error::EmptyRange`]: no plan constant over the ISP keeps both.
//! - **Sign.** An import limit of p W is a consumption maximum of p; an export limit of p W is
//!   a minimum of −p (feed-in of at most p). A negative limit keeps its meaning: an export limit
//!   of −2 kW demands an import of at least 2 kW.
//! - **Exact.** A limit is `value × 10^multiplier` W; a fraction of a watt is refused.
//! - `opModGenLimW` and `opModLoadLimW` bound a DER's gross generation and load, not the
//!   connection point, and `opModStorageTargetW` sets a battery's power. None is part of the
//!   envelope.
//!
//! ```
//! use flexibility::csip::{self, wire};
//! use flexibility::{Grid, IspDuration, Provenance, kw};
//! use wire::csip_aus::{ActivePower, Mode};
//! use wire::schedule::{Event, Offset, Overlap, Window};
//! # use flexibility::jiff::{Timestamp, tz::TimeZone};
//! # let noon: Timestamp = "2026-12-01T02:00:00Z".parse()?;
//! # let grid = Grid::new(noon, IspDuration::FIFTEEN_MINUTES, 4, TimeZone::get("Australia/Sydney")?)?;
//! let half_hour = Window::new(noon.as_second(), 1_800, Offset::default(), Offset::default()).unwrap();
//! // Export at most 1.5 kW for half an hour (150 × 10^1 W); 5 kW otherwise (the default).
//! let events = [Event { id: 0xA1, mode: Mode::Export, value: ActivePower { value: 150, multiplier: 1 },
//!     primacy: 1, created: noon.as_second() - 600, received: noon.as_second() - 600,
//!     window: half_hour, terminated: None }];
//! let defaults = [(Mode::Export, ActivePower { value: 5, multiplier: 3 })];
//!
//! let server = Provenance::new("utility.example", "csip", noon);
//! let envelope = csip::envelope(&events, Overlap::Resume, &defaults, &grid, &server)?;
//! assert_eq!(envelope.bounds(1).unwrap().min(), Some(kw!(-1.5)));
//! assert_eq!(envelope.bounds(3).unwrap().min(), Some(kw!(-5)));
//! assert_eq!(envelope.min_source(1).unwrap().reference(), "DERControl 000000000000000000000000000000A1 opModExpLimW");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use crate::{Bounds, Envelope, Error, Grid, Limit, Power, Provenance};

/// The `ieee2030-5` crate this feature maps to.
pub use ::ieee2030_5 as wire;

use wire::csip_aus::{ActivePower, Mode, PowerError};
use wire::schedule::{self, Event, Overlap, Timeline};

const PROTOCOL: &str = "CSIP-AUS";

/// The most controls read at once: more is refused, not truncated.
pub const MAX_CONTROLS: usize = 10_000;

fn refuse(field: &'static str, value: &impl ToString, reason: &'static str) -> Error {
    Error::Unrepresentable {
        protocol: PROTOCOL,
        field,
        value: value.to_string(),
        reason,
    }
}

/// The element that carries `mode`.
fn local_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Export => "opModExpLimW",
        Mode::Import => "opModImpLimW",
        Mode::Generation => "opModGenLimW",
        Mode::Load => "opModLoadLimW",
        Mode::StorageTarget => "opModStorageTargetW",
    }
}

fn watts(mode: Mode, p: ActivePower) -> Result<Power, Error> {
    let text = format!("{} × 10^{} W", p.value, p.multiplier);
    match p.whole_watts() {
        Ok(w) => Ok(Power::from_watts(w)),
        Err(PowerError::Fractional) => Err(refuse(
            local_name(mode),
            &text,
            "is not a whole number of watts",
        )),
        Err(_) => Err(refuse(
            local_name(mode),
            &text,
            "is outside the range of watts",
        )),
    }
}

/// The limits of `mode` over time, as CSIP orders its controls.
fn timeline(
    events: &[Event<Mode, ActivePower>],
    mode: Mode,
    overlap: Overlap,
) -> Result<Timeline<'_, ActivePower>, Error> {
    Timeline::new(events, &mode, overlap).map_err(|e| match e {
        schedule::Error::DuplicateEvent(id) => {
            refuse("mRID", &format!("{id:032X}"), "names two controls")
        }
        e => refuse("DERControl", &e, "cannot be ordered by the CSIP rules"),
    })
}

/// A connection point's import and export limits from CSIP-AUS DER controls, on `grid`: per
/// ISP, the strictest value of the control in force at any instant of the ISP, or the default
/// for that mode when none is. Each bound names its control: `provenance`'s issuer and issue
/// time, and a reference `DERControl <mRID> opModImpLimW` (or `DefaultDERControl opModExpLimW`).
///
/// Pass the controls of every program of **one** site, one [`Event`] per mode; an event does not
/// name its site, so nothing here can tell two sites apart. Other modes are skipped. `defaults`
/// holds one value per mode, that of the program of lowest primacy number that has one; the
/// first of a mode counts.
///
/// # Errors
/// [`Error::Unrepresentable`] for a limit that is not whole watts, more than [`MAX_CONTROLS`]
/// controls, or an mRID that names two controls of one mode; [`Error::EmptyRange`] if an ISP's
/// import and export limits leave no constant power.
pub fn envelope(
    events: &[Event<Mode, ActivePower>],
    overlap: Overlap,
    defaults: &[(Mode, ActivePower)],
    grid: &Grid,
    provenance: &Provenance,
) -> Result<Envelope, Error> {
    if events.len() > MAX_CONTROLS {
        return Err(refuse(
            "DERControl",
            &events.len(),
            "is more controls than this crate reads",
        ));
    }
    let source =
        |reference: String| Provenance::new(provenance.issuer(), reference, provenance.issued_at());
    let mut envelope = Envelope::unbounded(grid.clone());
    for mode in [Mode::Import, Mode::Export] {
        let default = defaults.iter().find(|(m, _)| *m == mode).map(|(_, p)| *p);
        let timeline = timeline(events, mode, overlap)?;
        for isp in grid.numbers() {
            let window = grid.interval(isp).ok_or(Error::NoData {
                what: "an ISP of the grid",
            })?;
            // The strictest value seen in the ISP, and who set it.
            let mut strictest: Option<(Power, Option<u128>)> = None;
            for (_, _, control) in
                timeline.cover(window.from().as_second(), window.until().as_second())
            {
                let Some(value) = control.map(|c| *c.value).or(default) else {
                    continue;
                };
                let power = watts(mode, value)?;
                if strictest.is_none_or(|(p, _)| power < p) {
                    strictest = Some((power, control.map(|c| c.id)));
                }
            }
            let Some((power, id)) = strictest else {
                continue;
            };
            let bounds = match mode {
                Mode::Import => Bounds::at_most(power),
                _ => Bounds::at_least(power.checked_neg()?),
            };
            let control = id.map_or("DefaultDERControl".to_owned(), |id| {
                format!("DERControl {id:032X}")
            });
            let by = source(format!("{control} {}", local_name(mode)));
            envelope = envelope.apply(&Limit::new(window, bounds, by))?;
        }
    }
    Ok(envelope)
}
