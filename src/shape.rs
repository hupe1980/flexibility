//! Limits, envelopes, guarantees and schedules, who set them, and why a bound is what it is.

use std::fmt;
use std::ops::RangeInclusive;

use jiff::Timestamp;

use crate::error::Breach;
use crate::{Deviation, Error, Grid, IspLabel, Power, Series, Window};

/// Who set a limit, guarantee, envelope or schedule, under which reference, and when.
///
/// The values are opaque: this crate authenticates nobody. Who may issue a limit is the
/// integrator's decision.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Provenance {
    issuer: String,
    reference: String,
    issued_at: Timestamp,
}

impl Provenance {
    /// `issuer` set it under `reference` (an order, rule or contract id) at `issued_at`.
    #[must_use]
    pub fn new(
        issuer: impl Into<String>,
        reference: impl Into<String>,
        issued_at: Timestamp,
    ) -> Provenance {
        Provenance {
            issuer: issuer.into(),
            reference: reference.into(),
            issued_at,
        }
    }

    /// The issuing party.
    #[must_use]
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// The order, rule or contract it was issued under.
    #[must_use]
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// When it was issued.
    #[must_use]
    pub fn issued_at(&self) -> Timestamp {
        self.issued_at
    }
}

impl fmt::Display for Provenance {
    /// `dso.example order-42`. Control characters are escaped, as both parts may come from a
    /// received message; [`issuer`](Provenance::issuer) and [`reference`](Provenance::reference)
    /// give them as they are.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = [self.issuer.as_str(), " ", self.reference.as_str()];
        for c in text.into_iter().flat_map(str::chars) {
            if c.is_control()
                || matches!(c, '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            {
                write!(f, "{}", c.escape_unicode())?;
            } else {
                fmt::Write::write_char(f, c)?;
            }
        }
        Ok(())
    }
}

/// The allowed power range: an optional minimum and maximum, the minimum never above the
/// maximum. With consumption positive, a consumption cap is a maximum and a feed-in cap a
/// (negative) minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Bounds {
    min: Option<Power>,
    max: Option<Power>,
}

impl Bounds {
    /// No constraint.
    pub const UNBOUNDED: Bounds = Bounds {
        min: None,
        max: None,
    };

    /// Power between `min` and `max`, both inclusive and both optional.
    ///
    /// # Errors
    /// [`Error::InvertedBounds`] if `min` is above `max`.
    pub fn new(min: Option<Power>, max: Option<Power>) -> Result<Bounds, Error> {
        if let (Some(min), Some(max)) = (min, max)
            && min > max
        {
            return Err(Error::InvertedBounds { min, max });
        }
        Ok(Bounds { min, max })
    }

    /// Power at most `max`.
    #[must_use]
    pub const fn at_most(max: Power) -> Bounds {
        Bounds {
            min: None,
            max: Some(max),
        }
    }

    /// Power at least `min`.
    #[must_use]
    pub const fn at_least(min: Power) -> Bounds {
        Bounds {
            min: Some(min),
            max: None,
        }
    }

    /// The minimum, if any.
    #[must_use]
    pub const fn min(self) -> Option<Power> {
        self.min
    }

    /// The maximum, if any.
    #[must_use]
    pub const fn max(self) -> Option<Power> {
        self.max
    }

    /// Whether `power` lies within the bounds.
    #[must_use]
    pub fn contains(self, power: Power) -> bool {
        self.min.is_none_or(|m| power >= m) && self.max.is_none_or(|m| power <= m)
    }

    /// The bound `power` breaks, if any.
    fn broken_by(self, power: Power) -> Option<Broken> {
        match (self.min, self.max) {
            (_, Some(max)) if power > max => Some(Broken::AboveMax(max)),
            (Some(min), _) if power < min => Some(Broken::BelowMin(min)),
            _ => None,
        }
    }
}

impl fmt::Display for Bounds {
    /// `max 4.2 kW`, `min -3 kW`, `-3 kW to 4.2 kW` or `unbounded`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.min, self.max) {
            (None, None) => f.write_str("unbounded"),
            (None, Some(max)) => write!(f, "max {max}"),
            (Some(min), None) => write!(f, "min {min}"),
            (Some(min), Some(max)) => write!(f, "{min} to {max}"),
        }
    }
}

/// Bounds over a window, with provenance.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Limit {
    window: Window,
    bounds: Bounds,
    provenance: Provenance,
}

impl Limit {
    /// `bounds` over `window`.
    #[must_use]
    pub fn new(window: Window, bounds: Bounds, provenance: Provenance) -> Limit {
        Limit {
            window,
            bounds,
            provenance,
        }
    }

    /// Consumption of at most `max` over `window`. A negative `max` demands feed-in.
    #[must_use]
    pub fn consumption_cap(window: Window, max: Power, provenance: Provenance) -> Limit {
        Limit::new(window, Bounds::at_most(max), provenance)
    }

    /// Feed-in of at most `amount` over `window`: a minimum of `-amount`.
    ///
    /// # Errors
    /// [`Error::NegativeAmount`] if `amount` is negative.
    pub fn feed_in_cap(
        window: Window,
        amount: Power,
        provenance: Provenance,
    ) -> Result<Limit, Error> {
        let min = negated_amount(amount)?;
        Ok(Limit::new(window, Bounds::at_least(min), provenance))
    }

    /// Consumption of at least `min` over `window`: a must-run load (a heat pump kept running, a
    /// § 13k EnWG "use instead of curtail" order). A negative `min` allows feed-in down to it.
    #[must_use]
    pub fn consumption_floor(window: Window, min: Power, provenance: Provenance) -> Limit {
        Limit::new(window, Bounds::at_least(min), provenance)
    }

    /// Feed-in of at least `amount` over `window`: a maximum of `-amount` (a generator that must
    /// keep producing, a battery that must discharge).
    ///
    /// # Errors
    /// [`Error::NegativeAmount`] if `amount` is negative.
    pub fn feed_in_floor(
        window: Window,
        amount: Power,
        provenance: Provenance,
    ) -> Result<Limit, Error> {
        let max = negated_amount(amount)?;
        Ok(Limit::new(window, Bounds::at_most(max), provenance))
    }

    /// Power between `min` and `max` over `window`, both inclusive: a device's own range, or a
    /// corridor the operator keeps a site in.
    ///
    /// ```
    /// # use flexibility::{Limit, Provenance, Window, kw};
    /// # use flexibility::jiff::Timestamp;
    /// # let w = Window::new(Timestamp::UNIX_EPOCH, "1970-01-01T01:00:00Z".parse()?)?;
    /// let pv = Limit::band(w, kw!(-10), kw!(0), Provenance::new("site.example", "pv-10kWp", w.from()))?;
    /// assert_eq!(pv.bounds().to_string(), "-10 kW to 0 W");
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`Error::InvertedBounds`] if `min` is above `max`.
    pub fn band(
        window: Window,
        min: Power,
        max: Power,
        provenance: Provenance,
    ) -> Result<Limit, Error> {
        Ok(Limit::new(
            window,
            Bounds::new(Some(min), Some(max))?,
            provenance,
        ))
    }

    /// The window.
    #[must_use]
    pub fn window(&self) -> Window {
        self.window
    }

    /// The bounds.
    #[must_use]
    pub fn bounds(&self) -> Bounds {
        self.bounds
    }

    /// Who set it.
    #[must_use]
    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// The ISPs of `grid` this limit constrains: every ISP its window overlaps, even partly.
    /// `None` if it constrains none of them.
    #[must_use]
    pub fn isps(&self, grid: &Grid) -> Option<RangeInclusive<u32>> {
        grid.isps(self.window)
    }

    /// Whether `measured` average power kept this limit, judged on the ISPs wholly inside its
    /// window. An average over an ISP the limit covers only in part proves nothing about that
    /// part, so it is left out; [`Adherence::judged`] says which ISPs count. Measure in one-minute
    /// ISPs to leave out little.
    ///
    /// ```
    /// # use flexibility::jiff::{Timestamp, tz::TimeZone};
    /// # use flexibility::{Grid, IspDuration, Limit, Provenance, Series, Window, kw};
    /// # let t = |s: &str| s.parse::<Timestamp>();
    /// # let grid = Grid::new(t("2026-12-01T16:00:00Z")?, IspDuration::FIFTEEN_MINUTES, 4, TimeZone::UTC)?;
    /// // Capped from 16:05 to 16:50; measured in quarter hours.
    /// let window = Window::new(t("2026-12-01T16:05:00Z")?, t("2026-12-01T16:50:00Z")?)?;
    /// let cap = Limit::consumption_cap(window, kw!(4.2), Provenance::new("dso.example", "17", window.from()));
    /// let measured = Series::new(grid, vec![kw!(9), kw!(4.1), kw!(5), kw!(9)])?;
    /// let adherence = cap.check(&measured)?;
    /// assert_eq!(adherence.judged, 2..=3);
    /// assert_eq!(adherence.violations[0].power, kw!(5));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`Error::NoData`] if no ISP of `measured` lies wholly inside the window.
    pub fn check(&self, measured: &Series<Power>) -> Result<Adherence, Error> {
        let grid = measured.grid();
        let judged = grid.isps_within(self.window).ok_or(Error::NoData {
            what: "no ISP of the measurement lies wholly inside the limit's window",
        })?;
        let violations = judged
            .clone()
            .filter_map(|isp| {
                let power = *measured.get(isp)?;
                Some(Violation {
                    label: grid.label(isp)?,
                    power,
                    broken: self.bounds.broken_by(power)?,
                    source: self.provenance.clone(),
                })
            })
            .collect();
        Ok(Adherence { judged, violations })
    }
}

fn negated_amount(amount: Power) -> Result<Power, Error> {
    if amount < Power::ZERO {
        return Err(Error::NegativeAmount { power: amount });
    }
    // A non-negative i64 always negates.
    amount.checked_neg()
}

/// Power an envelope must keep allowing over a window: what a limit may not take away.
///
/// Under § 14a EnWG a grid operator may reduce a controllable consumer only down to a minimum
/// power; registered as a guarantee, any cap below it is refused instead of applied. A
/// guarantee adds no bound of its own.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Guarantee {
    window: Window,
    kind: Kind,
    provenance: Provenance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Kind {
    /// Every maximum must be at least this (non-negative) power.
    Consumption(Power),
    /// Every minimum must be at most this (non-positive) power.
    FeedIn(Power),
}

impl fmt::Display for Guarantee {
    /// `consumption of 8.001 kW stays allowed (bnetza.de BK6-22-300)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.kind {
            Kind::Consumption(p) => {
                write!(f, "consumption of {p} stays allowed ({})", self.provenance)
            }
            Kind::FeedIn(p) => write!(
                f,
                "feed-in of {} stays allowed ({})",
                Power::from_watts(-p.watts()),
                self.provenance
            ),
        }
    }
}

impl Guarantee {
    /// Consumption of `amount` stays allowed over `window`: no maximum below it.
    ///
    /// # Errors
    /// [`Error::NegativeAmount`] if `amount` is negative.
    pub fn consumption(
        window: Window,
        amount: Power,
        provenance: Provenance,
    ) -> Result<Guarantee, Error> {
        if amount < Power::ZERO {
            return Err(Error::NegativeAmount { power: amount });
        }
        Ok(Guarantee {
            window,
            kind: Kind::Consumption(amount),
            provenance,
        })
    }

    /// Feed-in of `amount` stays allowed over `window`: no minimum above `-amount`.
    ///
    /// # Errors
    /// [`Error::NegativeAmount`] if `amount` is negative.
    pub fn feed_in(
        window: Window,
        amount: Power,
        provenance: Provenance,
    ) -> Result<Guarantee, Error> {
        let min = negated_amount(amount)?;
        Ok(Guarantee {
            window,
            kind: Kind::FeedIn(min),
            provenance,
        })
    }

    /// The window.
    #[must_use]
    pub fn window(&self) -> Window {
        self.window
    }

    /// The signed power that must stay allowed: positive for consumption, negative for feed-in.
    #[must_use]
    pub fn power(&self) -> Power {
        match self.kind {
            Kind::Consumption(p) | Kind::FeedIn(p) => p,
        }
    }

    /// Who set it.
    #[must_use]
    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// The bound in `slot` that breaks this guarantee, with its source index.
    fn broken_by(&self, slot: Slot) -> Option<(Power, usize)> {
        match self.kind {
            Kind::Consumption(p) => slot.max.filter(|&(max, _)| max < p),
            Kind::FeedIn(p) => slot.min.filter(|&(min, _)| min > p),
        }
    }
}

/// One bound and the index of the provenance that set it.
type Sourced = Option<(Power, usize)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
struct Slot {
    min: Sourced,
    max: Sourced,
}

/// One applied limit, kept so that an explanation can list it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Layer {
    first: u32,
    last: u32,
    bounds: Bounds,
    source: usize,
}

/// The allowed power per ISP of a grid, for each bound who set it, every limit applied, and the
/// guarantees in force.
///
/// Envelopes only ever get stricter: [`Envelope::combine`] takes the lower maximum and the
/// higher minimum in every ISP and fails if an ISP is left with no allowed power, or a
/// guarantee of either input would be broken.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Envelope {
    slots: Series<Slot>,
    provenances: Vec<Provenance>,
    layers: Vec<Layer>,
    guarantees: Vec<Guarantee>,
}

impl Envelope {
    /// No constraint in any ISP of `grid`.
    #[must_use]
    pub fn unbounded(grid: Grid) -> Envelope {
        Envelope {
            slots: Series::filled(grid, Slot::default()),
            provenances: Vec::new(),
            layers: Vec::new(),
            guarantees: Vec::new(),
        }
    }

    /// An envelope with `bounds` per ISP of `grid`, all set by `provenance`; runs of equal
    /// bounds become one layer each, so `explain` reads as the source wrote it.
    pub(crate) fn from_bounds(
        grid: Grid,
        bounds: &[Bounds],
        provenance: Provenance,
    ) -> Result<Envelope, Error> {
        let slots = Series::new(
            grid,
            bounds
                .iter()
                .map(|b| Slot {
                    min: b.min.map(|p| (p, 0)),
                    max: b.max.map(|p| (p, 0)),
                })
                .collect(),
        )?;
        let mut layers: Vec<Layer> = Vec::new();
        for (isp, &b) in slots.grid().numbers().zip(bounds) {
            if b == Bounds::UNBOUNDED {
                continue;
            }
            match layers.last_mut() {
                Some(l) if l.bounds == b && l.last + 1 == isp => l.last = isp,
                _ => layers.push(Layer {
                    first: isp,
                    last: isp,
                    bounds: b,
                    source: 0,
                }),
            }
        }
        Ok(Envelope {
            slots,
            provenances: vec![provenance],
            layers,
            guarantees: Vec::new(),
        })
    }

    /// This envelope with `limit` applied to every ISP its window overlaps, even partly. A
    /// limit that overlaps no ISP of the grid leaves the envelope unchanged;
    /// [`Limit::isps`] tells the caller so.
    ///
    /// # Errors
    /// [`Error::EmptyRange`] if an ISP is left with no allowed power;
    /// [`Error::GuaranteeBreached`] if the limit cuts below a guarantee.
    pub fn apply(&self, limit: &Limit) -> Result<Envelope, Error> {
        let Some(range) = limit.isps(self.grid()) else {
            return Ok(self.clone());
        };
        let set = Slot {
            min: limit.bounds.min.map(|p| (p, 0)),
            max: limit.bounds.max.map(|p| (p, 0)),
        };
        let values = self
            .grid()
            .numbers()
            .map(|isp| {
                if range.contains(&isp) {
                    set
                } else {
                    Slot::default()
                }
            })
            .collect();
        let other = Envelope {
            slots: Series::new(self.grid().clone(), values)?,
            provenances: vec![limit.provenance.clone()],
            layers: vec![Layer {
                first: *range.start(),
                last: *range.end(),
                bounds: limit.bounds,
                source: 0,
            }],
            guarantees: Vec::new(),
        };
        self.combine(&other)
    }

    /// The stricter of both envelopes in every ISP, with the guarantees of both. On equal
    /// bounds the provenance of `self` is kept; every input provenance is kept once.
    ///
    /// # Errors
    /// [`Error::GridMismatch`] for different grids; [`Error::EmptyRange`] naming the first
    /// ISP whose combined minimum is above its combined maximum;
    /// [`Error::GuaranteeBreached`] if a guarantee of either input is broken.
    pub fn combine(&self, other: &Envelope) -> Result<Envelope, Error> {
        self.slots.same_grid(other.grid())?;
        let mut provenances = self.provenances.clone();
        let remap: Vec<usize> = other
            .provenances
            .iter()
            .map(|p| {
                provenances.iter().position(|q| q == p).unwrap_or_else(|| {
                    provenances.push(p.clone());
                    provenances.len() - 1
                })
            })
            .collect();
        let mut values = Vec::with_capacity(self.slots.values().len());
        for (isp, (a, b)) in self
            .grid()
            .numbers()
            .zip(self.slots.values().iter().zip(other.slots.values()))
        {
            let b_min = b.min.and_then(|(p, i)| Some((p, *remap.get(i)?)));
            let b_max = b.max.and_then(|(p, i)| Some((p, *remap.get(i)?)));
            let min = stricter(a.min, b_min, |left, right| right > left);
            let max = stricter(a.max, b_max, |left, right| right < left);
            if let (Some((min, _)), Some((max, _))) = (min, max)
                && min > max
            {
                return Err(Error::EmptyRange {
                    isp: self.label(isp),
                    min,
                    max,
                });
            }
            values.push(Slot { min, max });
        }
        let mut layers = self.layers.clone();
        layers.extend(other.layers.iter().filter_map(|l| {
            Some(Layer {
                source: *remap.get(l.source)?,
                ..*l
            })
        }));
        let mut guarantees = self.guarantees.clone();
        for g in &other.guarantees {
            if !guarantees.contains(g) {
                guarantees.push(g.clone());
            }
        }
        let combined = Envelope {
            slots: Series::new(self.grid().clone(), values)?,
            provenances,
            layers,
            guarantees,
        };
        for g in &combined.guarantees {
            combined.check_guarantee(g)?;
        }
        Ok(combined)
    }

    /// This envelope with `guarantee` in force: every later [`apply`](Envelope::apply) and
    /// [`combine`](Envelope::combine) refuses a bound that cuts below it.
    ///
    /// ```
    /// use flexibility::jiff::{civil::{date, time}, tz::TimeZone, Timestamp};
    /// use flexibility::*;
    /// let berlin = TimeZone::get("Europe/Berlin")?;
    /// let grid = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?;
    /// let day = Window::new(grid.start(), grid.end())?;
    /// let rule = Provenance::new("bnetza", "§ 14a minimum", Timestamp::UNIX_EPOCH);
    /// let dso = Provenance::new("dso.example", "order-42", Timestamp::UNIX_EPOCH);
    ///
    /// let envelope = Envelope::unbounded(grid.clone()).guarantee(&Guarantee::consumption(day, kw!(4.2), rule)?)?;
    /// let evening = grid.window(time(17, 0, 0, 0), time(19, 0, 0, 0))?;
    /// assert!(envelope.apply(&Limit::consumption_cap(evening, kw!(3), dso.clone())).is_err());
    /// assert!(envelope.apply(&Limit::consumption_cap(evening, kw!(4.2), dso)).is_ok());
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`Error::GuaranteeBreached`] if a bound already in the envelope breaks it.
    pub fn guarantee(&self, guarantee: &Guarantee) -> Result<Envelope, Error> {
        self.check_guarantee(guarantee)?;
        let mut next = self.clone();
        if !next.guarantees.contains(guarantee) {
            next.guarantees.push(guarantee.clone());
        }
        Ok(next)
    }

    /// The guarantees in force.
    #[must_use]
    pub fn guarantees(&self) -> &[Guarantee] {
        &self.guarantees
    }

    fn check_guarantee(&self, g: &Guarantee) -> Result<(), Error> {
        let Some(range) = self.grid().isps(g.window) else {
            return Ok(());
        };
        for isp in range {
            let Some(&slot) = self.slots.get(isp) else {
                continue;
            };
            if let Some((bound, source)) = g.broken_by(slot)
                && let Some(limit) = self.provenances.get(source)
            {
                return Err(Error::GuaranteeBreached(Box::new(Breach {
                    isp: self.label(isp),
                    bound,
                    guaranteed: g.power(),
                    limit: limit.clone(),
                    guarantee: g.provenance.clone(),
                })));
            }
        }
        Ok(())
    }

    /// The grid.
    #[must_use]
    pub fn grid(&self) -> &Grid {
        self.slots.grid()
    }

    /// The bounds of ISP `isp`, or `None` outside the grid.
    #[must_use]
    pub fn bounds(&self, isp: u32) -> Option<Bounds> {
        self.slots.get(isp).map(|s| Bounds {
            min: s.min.map(|(p, _)| p),
            max: s.max.map(|(p, _)| p),
        })
    }

    /// Who set the maximum of ISP `isp`; `None` if it has none.
    #[must_use]
    pub fn max_source(&self, isp: u32) -> Option<&Provenance> {
        let (_, i) = self.slots.get(isp)?.max?;
        self.provenances.get(i)
    }

    /// Who set the minimum of ISP `isp`; `None` if it has none.
    #[must_use]
    pub fn min_source(&self, isp: u32) -> Option<&Provenance> {
        let (_, i) = self.slots.get(isp)?.min?;
        self.provenances.get(i)
    }

    /// Every provenance that went into this envelope, each once.
    #[must_use]
    pub fn provenances(&self) -> &[Provenance] {
        &self.provenances
    }

    /// Why ISP `isp` allows what it allows: the bounds, who set each, and every other limit
    /// applied there (shadowed: in force, but looser). `None` outside the grid.
    #[must_use]
    pub fn explain(&self, isp: u32) -> Option<Explanation> {
        let slot = *self.slots.get(isp)?;
        let label = self.grid().label(isp)?;
        // The sides of a layer that are not the effective bound here: in force, but looser.
        let shadowed_part = |l: &Layer| Bounds {
            max: l
                .bounds
                .max
                .filter(|&p| !matches!(slot.max, Some((q, s)) if s == l.source && q == p)),
            min: l
                .bounds
                .min
                .filter(|&p| !matches!(slot.min, Some((q, s)) if s == l.source && q == p)),
        };
        let shadowed = self
            .layers
            .iter()
            .filter(|l| (l.first..=l.last).contains(&isp))
            .map(|l| (shadowed_part(l), l.source))
            .filter(|(b, _)| *b != Bounds::UNBOUNDED)
            .filter_map(|(b, i)| Some((b, self.provenances.get(i)?.clone())))
            .collect();
        Some(Explanation {
            label,
            bounds: self.bounds(isp)?,
            max_source: self.max_source(isp).cloned(),
            min_source: self.min_source(isp).cloned(),
            shadowed,
            guaranteed: self
                .guarantees
                .iter()
                .filter(|g| self.grid().isps(g.window).is_some_and(|r| r.contains(&isp)))
                .cloned()
                .collect(),
        })
    }

    /// How far `schedule` may still move in every ISP without leaving the envelope: up to the
    /// maximum and down to the minimum, as deviations from the plan. Where the plan already
    /// breaks a bound, that side is negative (up) or positive (down) by the excess.
    ///
    /// # Errors
    /// [`Error::GridMismatch`] if the schedule is on another grid; [`Error::Overflow`] at the
    /// edges of the range.
    pub fn headroom(&self, schedule: &Schedule) -> Result<Series<Headroom>, Error> {
        let series = schedule.series.zip_with(&self.slots, |planned, slot| {
            let up = slot
                .max
                .map(|(max, _)| max.deviation_from(*planned))
                .transpose()?;
            let down = slot
                .min
                .map(|(min, _)| min.deviation_from(*planned))
                .transpose()?;
            Ok::<_, Error>(Headroom { up, down })
        })?;
        series.try_map(Clone::clone)
    }

    fn label(&self, isp: u32) -> IspLabel {
        self.grid().label_total(isp)
    }
}

/// The stricter of two optional bounds; `right_wins(left, right)` says when `right` is
/// strictly stricter, so ties keep `left`.
fn stricter(left: Sourced, right: Sourced, right_wins: impl Fn(Power, Power) -> bool) -> Sourced {
    match (left, right) {
        (Some(l), Some(r)) => Some(if right_wins(l.0, r.0) { r } else { l }),
        (l, None) => l,
        (None, r) => r,
    }
}

/// Why one ISP allows what it allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Explanation {
    /// The ISP.
    pub label: IspLabel,
    /// The effective bounds.
    pub bounds: Bounds,
    /// Who set the maximum.
    pub max_source: Option<Provenance>,
    /// Who set the minimum.
    pub min_source: Option<Provenance>,
    /// Every other limit applied to this ISP, in the order applied.
    pub shadowed: Vec<(Bounds, Provenance)>,
    /// The guarantees in force in this ISP: no limit may cut below them.
    pub guaranteed: Vec<Guarantee>,
}

impl fmt::Display for Explanation {
    /// ```text
    /// ISP 69 (17:00–17:15 +01:00): max 4.2 kW (dso.example order-42)
    ///   shadowed: max 11 kW (grid.example connection-7)
    /// ```
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: ", self.label)?;
        match (
            self.bounds.min,
            &self.min_source,
            self.bounds.max,
            &self.max_source,
        ) {
            (None, _, None, _) => f.write_str("unbounded")?,
            (min, min_src, max, max_src) => {
                let mut first = true;
                if let (Some(min), Some(src)) = (min, min_src) {
                    write!(f, "min {min} ({src})")?;
                    first = false;
                }
                if let (Some(max), Some(src)) = (max, max_src) {
                    if !first {
                        f.write_str(", ")?;
                    }
                    write!(f, "max {max} ({src})")?;
                }
            }
        }
        for (bounds, src) in &self.shadowed {
            write!(f, "\n  shadowed: {bounds} ({src})")?;
        }
        for g in &self.guaranteed {
            write!(f, "\n  guaranteed: {g}")?;
        }
        Ok(())
    }
}

/// How far a schedule may move, in one ISP ([`Envelope::headroom`]) or steadily over a window
/// ([`EnergyEnvelope::steady_headroom`](crate::EnergyEnvelope::steady_headroom)): `None` where
/// the envelope has no bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Headroom {
    /// To the maximum: positive is room to consume more.
    pub up: Option<Deviation>,
    /// To the minimum: negative is room to consume less or feed in more.
    pub down: Option<Deviation>,
}

/// Planned power per ISP, with provenance.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Schedule {
    series: Series<Power>,
    provenance: Provenance,
}

/// Which bound a planned power breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Broken {
    /// Above this maximum.
    AboveMax(Power),
    /// Below this minimum.
    BelowMin(Power),
}

/// How measured power kept one limit: [`Limit::check`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Adherence {
    /// The ISPs judged: those wholly inside the limit's window.
    pub judged: RangeInclusive<u32>,
    /// Every judged ISP whose average broke the limit, in ISP order.
    pub violations: Vec<Violation>,
}

impl Adherence {
    /// No judged ISP broke the limit.
    #[must_use]
    pub fn kept(&self) -> bool {
        self.violations.is_empty()
    }
}

/// One ISP in which planned or measured power leaves its bounds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Violation {
    /// The ISP.
    pub label: IspLabel,
    /// The power, planned or measured.
    pub power: Power,
    /// The bound it breaks.
    pub broken: Broken,
    /// Who set that bound.
    pub source: Provenance,
}

impl fmt::Display for Violation {
    /// `ISP 69 (17:00–17:15 +01:00): 7.4 kW above max 4.2 kW set by dso.example order-42`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (side, bound) = match self.broken {
            Broken::AboveMax(p) => ("above max", p),
            Broken::BelowMin(p) => ("below min", p),
        };
        write!(
            f,
            "{}: {} {side} {bound} set by {}",
            self.label, self.power, self.source
        )
    }
}

impl Schedule {
    /// `series` planned by `provenance`.
    #[must_use]
    pub fn new(series: Series<Power>, provenance: Provenance) -> Schedule {
        Schedule { series, provenance }
    }

    /// The planned power per ISP.
    #[must_use]
    pub fn series(&self) -> &Series<Power> {
        &self.series
    }

    /// Who planned it.
    #[must_use]
    pub fn provenance(&self) -> &Provenance {
        &self.provenance
    }

    /// Every ISP in which the schedule leaves `envelope`, in ISP order; empty if it fits.
    ///
    /// # Errors
    /// [`Error::GridMismatch`] if the envelope is on another grid.
    pub fn check(&self, envelope: &Envelope) -> Result<Vec<Violation>, Error> {
        self.series.same_grid(envelope.grid())?;
        let mut violations = Vec::new();
        for ((isp, &planned), slot) in self.series.iter().zip(envelope.slots.values()) {
            let broken = match (slot.min, slot.max) {
                (_, Some((max, i))) if planned > max => Some((Broken::AboveMax(max), i)),
                (Some((min, i)), _) if planned < min => Some((Broken::BelowMin(min), i)),
                _ => None,
            };
            if let Some((broken, i)) = broken
                && let Some(source) = envelope.provenances.get(i)
            {
                violations.push(Violation {
                    label: envelope.label(isp),
                    power: planned,
                    broken,
                    source: source.clone(),
                });
            }
        }
        Ok(violations)
    }
}
