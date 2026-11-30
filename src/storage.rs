//! Flexibility a power box cannot hold: storage, whose limits are on the **level** it reaches,
//! not only on the power per ISP. A car that must have 30 kWh by 07:00, a battery kept between
//! 1 and 9 kWh, a heat buffer between two temperatures: power bounds per ISP plus bounds on the
//! stored energy at ISP boundaries (the fill-level or virtual-battery model).
//!
//! The level is the initial level plus the exact integral of power, consumption (charging)
//! positive. Losses and self-discharge are not modelled. Power is constant within an ISP, so the
//! level's extremes are at the boundaries, and checking every boundary is exact.
//!
//! ```
//! use flexibility::jiff::{civil::{date, time}, tz::TimeZone};
//! use flexibility::*;
//! let berlin = TimeZone::get("Europe/Berlin")?;
//! let night = Grid::day(date(2026, 12, 1), &berlin, IspDuration::FIFTEEN_MINUTES)?.slice(1..=28)?;
//! let charger = Provenance::new("emob.example", "charger-11kW", night.start());
//! let car = Provenance::new("emob.example", "departure", night.start());
//!
//! let all = Window::new(night.start(), night.end())?;
//! let power = Envelope::unbounded(night.clone()).apply(&Limit::band(all, kw!(0), kw!(11), charger)?)?;
//! let ev = EnergyEnvelope::new(power, kwh!(0)).level_at(night.local(time(7, 0, 0, 0))?, Level::at_least(kwh!(30)), car)?;
//!
//! // 4 kW all night fits the charger, and misses the departure energy.
//! let plan = Schedule::new(Series::filled(night, kw!(4)), Provenance::new("emob.example", "plan-1", all.from()));
//! let report = ev.check(&plan)?;
//! assert!(report.power.is_empty());
//! assert_eq!(
//!     report.level[0].to_string(),
//!     "after ISP 28 (06:45–07:00 +01:00): level 28 kWh below min 30 kWh set by emob.example departure"
//! );
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::fmt;

use jiff::Timestamp;

use crate::{
    Deviation, Energy, Envelope, Error, Grid, Headroom, IspLabel, Provenance, Schedule, Violation,
    Window,
};

/// Bounds on a stored level: an optional minimum and maximum energy, the minimum never above the
/// maximum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Level {
    min: Option<Energy>,
    max: Option<Energy>,
}

impl Level {
    /// A level between `min` and `max`, both optional and inclusive.
    ///
    /// # Errors
    /// [`Error::InvertedLevel`] if `min` is above `max`.
    pub fn new(min: Option<Energy>, max: Option<Energy>) -> Result<Level, Error> {
        if let (Some(min), Some(max)) = (min, max)
            && min > max
        {
            return Err(Error::InvertedLevel { min, max });
        }
        Ok(Level { min, max })
    }

    /// At least `min`: a departure energy, a reserve.
    #[must_use]
    pub const fn at_least(min: Energy) -> Level {
        Level {
            min: Some(min),
            max: None,
        }
    }

    /// At most `max`: a capacity.
    #[must_use]
    pub const fn at_most(max: Energy) -> Level {
        Level {
            min: None,
            max: Some(max),
        }
    }

    /// Between `min` and `max`: a state-of-charge window.
    ///
    /// # Errors
    /// [`Error::InvertedLevel`] if `min` is above `max`.
    pub fn between(min: Energy, max: Energy) -> Result<Level, Error> {
        Level::new(Some(min), Some(max))
    }

    /// The lowest allowed level, if any.
    #[must_use]
    pub const fn min(self) -> Option<Energy> {
        self.min
    }

    /// The highest allowed level, if any.
    #[must_use]
    pub const fn max(self) -> Option<Energy> {
        self.max
    }

    /// Whether `level` lies within the bounds.
    #[must_use]
    pub fn contains(self, level: Energy) -> bool {
        self.min.is_none_or(|m| level >= m) && self.max.is_none_or(|m| level <= m)
    }
}

impl fmt::Display for Level {
    /// `min 30 kWh`, `max 9 kWh`, `1 kWh to 9 kWh` or `unbounded`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match (self.min, self.max) {
            (None, None) => f.write_str("unbounded"),
            (None, Some(max)) => write!(f, "max {max}"),
            (Some(min), None) => write!(f, "min {min}"),
            (Some(min), Some(max)) => write!(f, "{min} to {max}"),
        }
    }
}

/// One side of a boundary's level bound and the index of the provenance that set it.
type Sourced = Option<(Energy, usize)>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) struct LevelSlot {
    pub(crate) min: Sourced,
    pub(crate) max: Sourced,
}

impl LevelSlot {
    pub(crate) fn level(self) -> Level {
        Level {
            min: self.min.map(|(e, _)| e),
            max: self.max.map(|(e, _)| e),
        }
    }
}

/// Power bounds per ISP and bounds on the stored level after each ISP, from an initial level.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct EnergyEnvelope {
    power: Envelope,
    initial: Energy,
    /// Slot *k* bounds the level after the *k*-th ISP of the grid.
    levels: Vec<LevelSlot>,
    provenances: Vec<Provenance>,
}

/// Which level bound a plan breaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum LevelBroken {
    /// Below this minimum.
    Below(Energy),
    /// Above this maximum.
    Above(Energy),
}

/// One ISP boundary at which a plan's level leaves its bounds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LevelViolation {
    /// The ISP the boundary ends.
    pub after: IspLabel,
    /// The level the plan reaches there.
    pub level: Energy,
    /// The bound it breaks.
    pub broken: LevelBroken,
    /// Who set that bound.
    pub source: Provenance,
}

impl fmt::Display for LevelViolation {
    /// `after ISP 28 (06:45–07:00 +01:00): level 28 kWh below min 30 kWh set by emob.example
    /// departure`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (side, bound) = match self.broken {
            LevelBroken::Below(e) => ("below min", e),
            LevelBroken::Above(e) => ("above max", e),
        };
        write!(
            f,
            "after {}: level {} {side} {bound} set by {}",
            self.after, self.level, self.source
        )
    }
}

/// Everything wrong with one plan against an [`EnergyEnvelope`]: power and level.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Report {
    /// Every ISP whose power leaves the power envelope.
    pub power: Vec<Violation>,
    /// Every boundary whose level leaves its bounds.
    pub level: Vec<LevelViolation>,
}

impl Report {
    /// Whether the plan fits: no power and no level violation.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.power.is_empty() && self.level.is_empty()
    }
}

fn stricter(left: Sourced, right: Sourced, right_wins: impl Fn(Energy, Energy) -> bool) -> Sourced {
    match (left, right) {
        (Some(l), Some(r)) => Some(if right_wins(l.0, r.0) { r } else { l }),
        (l, None) => l,
        (None, r) => r,
    }
}

pub(crate) fn overflow(left: i128) -> Error {
    Error::Overflow {
        quantity: "energy",
        operation: "level",
        left,
        right: None,
    }
}

impl EnergyEnvelope {
    /// Storage behind `power`, holding `initial` at the start of the grid, with no level bound
    /// yet. A device without storage is one with no level bound ever set.
    #[must_use]
    pub fn new(power: Envelope, initial: Energy) -> EnergyEnvelope {
        let levels = vec![LevelSlot::default(); power.grid().count() as usize];
        EnergyEnvelope {
            power,
            initial,
            levels,
            provenances: Vec::new(),
        }
    }

    pub(crate) fn from_parts(
        power: Envelope,
        initial: Energy,
        levels: Vec<LevelSlot>,
        provenances: Vec<Provenance>,
    ) -> EnergyEnvelope {
        EnergyEnvelope {
            power,
            initial,
            levels,
            provenances,
        }
    }

    pub(crate) fn slots(&self) -> &[LevelSlot] {
        &self.levels
    }

    /// The power bounds per ISP.
    #[must_use]
    pub fn power(&self) -> &Envelope {
        &self.power
    }

    /// The grid.
    #[must_use]
    pub fn grid(&self) -> &Grid {
        self.power.grid()
    }

    /// The level at the start of the grid.
    #[must_use]
    pub fn initial(&self) -> Energy {
        self.initial
    }

    /// The level bound after ISP `isp`; `None` outside the grid.
    #[must_use]
    pub fn level_after(&self, isp: u32) -> Option<Level> {
        let i = self.grid().index(isp)? as usize;
        self.levels.get(i).map(|s| s.level())
    }

    /// Who set the level bound after ISP `isp` on each side: (minimum, maximum).
    #[must_use]
    pub fn level_sources(&self, isp: u32) -> Option<(Option<&Provenance>, Option<&Provenance>)> {
        let i = self.grid().index(isp)? as usize;
        let slot = self.levels.get(i)?;
        let source = |s: Sourced| s.and_then(|(_, k)| self.provenances.get(k));
        Some((source(slot.min), source(slot.max)))
    }

    fn add(
        &self,
        indices: impl Iterator<Item = usize>,
        level: Level,
        provenance: Provenance,
    ) -> Result<EnergyEnvelope, Error> {
        let mut next = self.clone();
        let k = next
            .provenances
            .iter()
            .position(|p| p == &provenance)
            .unwrap_or_else(|| {
                next.provenances.push(provenance);
                next.provenances.len() - 1
            });
        for i in indices {
            if let Some(slot) = next.levels.get_mut(i) {
                slot.min = stricter(slot.min, level.min.map(|e| (e, k)), |l, r| r > l);
                slot.max = stricter(slot.max, level.max.map(|e| (e, k)), |l, r| r < l);
                if let (Some((min, _)), Some((max, _))) = (slot.min, slot.max)
                    && min > max
                {
                    let grid = self.power.grid();
                    return Err(Error::EmptyLevel {
                        after: grid.label_total(grid.first() + u32::try_from(i).unwrap_or(0)),
                        min,
                        max,
                    });
                }
            }
        }
        Ok(next)
    }

    /// This envelope with `level` in force at instant `at`, which must end an ISP of the grid:
    /// a departure energy, a fill level at a deadline. On a side already bounded there, the
    /// stricter bound is kept with its source.
    ///
    /// # Errors
    /// [`Error::NotABoundary`] if `at` does not end an ISP of the grid; [`Error::EmptyLevel`]
    /// if, with the bounds already set there, no level is allowed.
    pub fn level_at(
        &self,
        at: Timestamp,
        level: Level,
        provenance: Provenance,
    ) -> Result<EnergyEnvelope, Error> {
        let grid = self.grid();
        let i = (0..grid.count())
            .find(|&i| {
                grid.interval(grid.first() + i)
                    .is_some_and(|w| w.until() == at)
            })
            .ok_or_else(|| Error::NotABoundary {
                at,
                grid: grid.clone(),
            })?;
        self.add(std::iter::once(i as usize), level, provenance)
    }

    /// This envelope with `level` in force after every ISP: a capacity, a state-of-charge window.
    /// The initial level must already be inside it.
    ///
    /// # Errors
    /// [`Error::InitialLevel`] if the initial level is outside `level`; [`Error::EmptyLevel`] if,
    /// with the bounds already set, a boundary allows no level.
    pub fn level_always(
        &self,
        level: Level,
        provenance: Provenance,
    ) -> Result<EnergyEnvelope, Error> {
        if !level.contains(self.initial) {
            return Err(Error::InitialLevel {
                initial: self.initial,
                level,
            });
        }
        self.add(0..self.levels.len(), level, provenance)
    }

    /// Whether any level bound is set.
    #[must_use]
    pub fn has_levels(&self) -> bool {
        self.levels
            .iter()
            .any(|s| s.min.is_some() || s.max.is_some())
    }

    /// How far `plan` can move by one constant deviation in every ISP of `window` and stay inside
    /// this envelope: the lowest and highest such deviation, `None` on a side nothing bounds.
    /// The power bounds of the window's ISPs limit it, and so does every level bound from the
    /// window's first ISP to the end of the grid, since the energy moved stays stored. Bounds
    /// before the window do not move with it and are not judged. Level bounds round inward, so
    /// every deviation in the range fits and none outside it does; the range is an interval, so
    /// any deviation between 0 W and either end fits too, if the plan does.
    ///
    /// Splitting a pool deviation across devices in proportion to their steady headroom keeps
    /// every device inside its envelope; [`pool::check_split`](crate::pool::check_split)
    /// confirms a split.
    ///
    /// ```
    /// use flexibility::jiff::{Timestamp, tz::TimeZone};
    /// use flexibility::*;
    /// let grid = Grid::new(Timestamp::UNIX_EPOCH, IspDuration::FIFTEEN_MINUTES, 8, TimeZone::UTC)?;
    /// let who = Provenance::new("agr.example", "battery-1", grid.start());
    /// let all = Window::new(grid.start(), grid.end())?;
    /// let power = Envelope::unbounded(grid.clone()).apply(&Limit::band(all, kw!(-5), kw!(5), who.clone())?)?;
    /// let battery = EnergyEnvelope::new(power, kwh!(5)).level_always(Level::between(kwh!(1), kwh!(9))?, who.clone())?;
    /// let idle = Schedule::new(Series::filled(grid.clone(), kw!(0)), who);
    ///
    /// let hour = Window::new(grid.start(), grid.interval(4).unwrap().until())?;
    /// let h = battery.steady_headroom(&idle, hour)?.unwrap();
    /// assert_eq!((h.down, h.up), (Some(Deviation::from_watts(-4_000)), Some(Deviation::from_watts(4_000))));
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    /// [`Error::GridMismatch`] if `plan` is on another grid; [`Error::NotABoundary`] if
    /// `window` does not start and end on ISP boundaries of the grid; [`Error::Overflow`] if an
    /// end leaves the deviation range.
    pub fn steady_headroom(
        &self,
        plan: &Schedule,
        window: Window,
    ) -> Result<Option<Headroom>, Error> {
        let grid = self.grid();
        if plan.series().grid() != grid {
            return Err(Error::GridMismatch {
                left: grid.clone(),
                right: plan.series().grid().clone(),
            });
        }
        let not_a_boundary = |at| Error::NotABoundary {
            at,
            grid: grid.clone(),
        };
        let isps = grid
            .isps(window)
            .ok_or_else(|| not_a_boundary(window.from()))?;
        if grid.interval(*isps.start()).map(Window::from) != Some(window.from()) {
            return Err(not_a_boundary(window.from()));
        }
        if grid.interval(*isps.end()).map(Window::until) != Some(window.until()) {
            return Err(not_a_boundary(window.until()));
        }
        let seconds = i128::from(grid.isp().minutes()) * 60;
        let (mut down, mut up): (Option<i128>, Option<i128>) = (None, None);
        let mut raise = |v: i128| down = Some(down.map_or(v, |d| d.max(v)));
        let mut lower = |v: i128| up = Some(up.map_or(v, |u| u.min(v)));
        let mut level = i128::from(self.initial.watt_seconds());
        let mut moved: i128 = 0;
        for ((isp, p), slot) in plan.series().iter().zip(&self.levels) {
            let p = i128::from(p.watts());
            level += p * seconds;
            if isps.contains(&isp) {
                moved += seconds;
                let bounds = self.power.bounds(isp).unwrap_or_default();
                if let Some(min) = bounds.min() {
                    raise(i128::from(min.watts()) - p);
                }
                if let Some(max) = bounds.max() {
                    lower(i128::from(max.watts()) - p);
                }
            }
            if moved > 0 {
                if let Some((min, _)) = slot.min {
                    let gap = i128::from(min.watt_seconds()) - level;
                    raise(-(-gap).div_euclid(moved));
                }
                if let Some((max, _)) = slot.max {
                    lower((i128::from(max.watt_seconds()) - level).div_euclid(moved));
                }
            }
        }
        if let (Some(d), Some(u)) = (down, up)
            && d > u
        {
            return Ok(None);
        }
        let watts = |w: Option<i128>| {
            w.map(|w| {
                i64::try_from(w)
                    .map(Deviation::from_watts)
                    .map_err(|_| Error::Overflow {
                        quantity: "deviation",
                        operation: "steady headroom",
                        left: w,
                        right: None,
                    })
            })
            .transpose()
        };
        Ok(Some(Headroom {
            down: watts(down)?,
            up: watts(up)?,
        }))
    }

    /// Every power violation of `plan` and every boundary whose level leaves its bounds, in ISP
    /// order. The level starts from [`initial`](EnergyEnvelope::initial).
    ///
    /// # Errors
    /// [`Error::GridMismatch`] if `plan` is on another grid; [`Error::Overflow`] if a level
    /// leaves the energy range.
    pub fn check(&self, plan: &Schedule) -> Result<Report, Error> {
        let power = plan.check(&self.power)?;
        let seconds = i128::from(self.grid().isp().minutes()) * 60;
        let mut level = i128::from(self.initial.watt_seconds());
        let mut violations = Vec::new();
        for ((isp, p), slot) in plan.series().iter().zip(&self.levels) {
            level += i128::from(p.watts()) * seconds;
            let e = Energy::from_watt_seconds(i64::try_from(level).map_err(|_| overflow(level))?);
            let broken = match (slot.min, slot.max) {
                (Some((min, k)), _) if e < min => Some((LevelBroken::Below(min), k)),
                (_, Some((max, k))) if e > max => Some((LevelBroken::Above(max), k)),
                _ => None,
            };
            if let Some((broken, k)) = broken
                && let Some(source) = self.provenances.get(k)
            {
                violations.push(LevelViolation {
                    after: self.grid().label_total(isp),
                    level: e,
                    broken,
                    source: source.clone(),
                });
            }
        }
        Ok(Report {
            power,
            level: violations,
        })
    }
}
