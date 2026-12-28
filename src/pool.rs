//! Pools of devices: what a pool can offer, and whether a given split of a pool plan works.
//!
//! [`aggregate`] sums the devices' envelopes. For devices with power bounds only that sum is
//! exact; for storage it is an outer approximation: a pool plan inside it may have no split the
//! devices can follow. [`Aggregate`] says which.
//!
//! [`find_split`] decides one plan exactly: it returns a split, or the ISPs that rule every split
//! out. It does not choose the best one. Weighing devices by price, wear or fairness is the
//! caller's, and [`check_split`] verifies any split.
//!
//! For storage, [`EnergyEnvelope::steady_headroom`] gives each device's range for one constant
//! deviation over a window, power and stored energy both. Any pool deviation up to their sum,
//! split in proportion to them, keeps every device inside its envelope.
//!
//! ```
//! use flexibility::jiff::{Timestamp, tz::TimeZone};
//! use flexibility::pool::{self, Aggregate};
//! use flexibility::*;
//! let grid = Grid::new(Timestamp::UNIX_EPOCH, IspDuration::FIFTEEN_MINUTES, 4, TimeZone::UTC)?;
//! let all = Window::new(grid.start(), grid.end())?;
//! let who = Provenance::new("agr.example", "pool-1", grid.start());
//! let charger = Envelope::unbounded(grid.clone()).apply(&Limit::band(all, kw!(0), kw!(11), who.clone())?)?;
//! let car = EnergyEnvelope::new(charger.clone(), kwh!(0)).level_at(grid.end(), Level::at_least(kwh!(5)), who.clone())?;
//! let heater = EnergyEnvelope::new(charger, kwh!(0));
//!
//! match pool::aggregate(&[car, heater], who)? {
//!     Aggregate::Outer(env) => assert_eq!(env.power().bounds(1).and_then(|b| b.max()), Some(kw!(22))),
//!     Aggregate::Exact(_) => unreachable!("the car has a level bound"),
//! }
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use std::fmt;
use std::ops::RangeInclusive;

use crate::flow::Network;
use crate::storage::{LevelSlot, overflow};
use crate::{
    Bounds, Energy, EnergyEnvelope, Envelope, Error, IspLabel, Power, Provenance, Report, Schedule,
    Series,
};

/// The envelope of a pool, and whether it is exact.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Aggregate {
    /// Every pool plan inside it has a split the devices can follow, for the envelopes as given:
    /// no device has a level bound, and per-ISP sums of boxes are exact. One such split moves
    /// every device by the same fraction of its power headroom.
    ///
    /// Stored energy is checked only as level bounds. A battery given without them aggregates
    /// as `Exact`, and a split can still run it empty; give its limits with
    /// [`EnergyEnvelope::level_always`] and the aggregate is [`Aggregate::Outer`].
    Exact(EnergyEnvelope),
    /// An outer approximation: every plan the devices can follow together is inside it, but a
    /// plan inside it may have no valid split. Decide it with [`find_split`] before offering
    /// it.
    Outer(EnergyEnvelope),
}

impl Aggregate {
    /// The pool's envelope, exact or not.
    #[must_use]
    pub fn envelope(&self) -> &EnergyEnvelope {
        match self {
            Aggregate::Exact(e) | Aggregate::Outer(e) => e,
        }
    }

    /// Whether the envelope is exact.
    #[must_use]
    pub fn is_exact(&self) -> bool {
        matches!(self, Aggregate::Exact(_))
    }
}

fn sum_power(values: impl Iterator<Item = Option<Power>>) -> Result<Option<Power>, Error> {
    let mut total = Power::ZERO;
    for v in values {
        let Some(v) = v else { return Ok(None) };
        total = total.checked_add(v)?;
    }
    Ok(Some(total))
}

fn sum_energy(values: impl Iterator<Item = Option<Energy>>) -> Result<Option<Energy>, Error> {
    let mut total = Energy::ZERO;
    for v in values {
        let Some(v) = v else { return Ok(None) };
        total = total.checked_add(v)?;
    }
    Ok(Some(total))
}

/// The envelope of a pool of `devices` on one grid, set by `provenance`: per ISP the sum of the
/// devices' power bounds, the sum of their initial levels, and per boundary the sum of their
/// level bounds. A side that any device leaves unbounded is unbounded for the pool. Guarantees
/// are not carried over: a sum of guarantees guarantees no device anything.
///
/// # Errors
/// [`Error::NoData`] for no devices; [`Error::GridMismatch`] for devices on different grids;
/// [`Error::Overflow`] at the edges of the range.
pub fn aggregate(devices: &[EnergyEnvelope], provenance: Provenance) -> Result<Aggregate, Error> {
    let first = devices.first().ok_or(Error::NoData {
        what: "a pool needs at least one device",
    })?;
    let grid = first.grid();
    for d in devices {
        if d.grid() != grid {
            return Err(Error::GridMismatch {
                left: grid.clone(),
                right: d.grid().clone(),
            });
        }
    }
    let bounds = grid
        .numbers()
        .map(|isp| {
            let side = |pick: fn(Bounds) -> Option<Power>| {
                sum_power(devices.iter().map(|d| d.power().bounds(isp).and_then(pick)))
            };
            Bounds::new(side(Bounds::min)?, side(Bounds::max)?)
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let initial = sum_energy(devices.iter().map(|d| Some(d.initial())))?.unwrap_or(Energy::ZERO);
    let levels = (0..grid.count() as usize)
        .map(|i| {
            let side = |pick: fn(&LevelSlot) -> Option<Energy>| {
                sum_energy(devices.iter().map(|d| d.slots().get(i).and_then(pick)))
                    .map(|e| e.map(|e| (e, 0)))
            };
            Ok(LevelSlot {
                min: side(|s| s.min.map(|(e, _)| e))?,
                max: side(|s| s.max.map(|(e, _)| e))?,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;
    let power = Envelope::from_bounds(grid.clone(), &bounds, provenance.clone())?;
    let exact = devices.iter().all(|d| !d.has_levels());
    let pool = EnergyEnvelope::from_parts(power, initial, levels, vec![provenance]);
    Ok(if exact {
        Aggregate::Exact(pool)
    } else {
        Aggregate::Outer(pool)
    })
}

/// One ISP in which the device plans do not add up to the pool plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct SumMismatch {
    /// The ISP.
    pub label: IspLabel,
    /// The pool plan's power.
    pub pool: Power,
    /// The sum of the device plans.
    pub devices: Power,
}

impl fmt::Display for SumMismatch {
    /// `ISP 3 (00:30–00:45 +00:00): pool plans 10 kW, devices sum to 9.999 kW`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: pool plans {}, devices sum to {}",
            self.label, self.pool, self.devices
        )
    }
}

/// Everything wrong with a split: ISPs that do not add up, and devices whose plans misfit.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct SplitReport {
    /// Every ISP whose device plans do not sum to the pool plan, in ISP order.
    pub sums: Vec<SumMismatch>,
    /// The report of every device whose plan misfits, by its index in the split.
    pub devices: Vec<(usize, Report)>,
}

impl SplitReport {
    /// Whether the split works: every ISP adds up and every device plan fits.
    #[must_use]
    pub fn fits(&self) -> bool {
        self.sums.is_empty() && self.devices.is_empty()
    }
}

/// Checks a given split of `pool` across `devices` (each an envelope and its plan): the device
/// plans must sum to the pool plan in every ISP, and each must fit its own envelope.
///
/// # Errors
/// [`Error::GridMismatch`] for a plan or envelope on another grid; [`Error::Overflow`] at the
/// edges of the range.
pub fn check_split(
    pool: &Schedule,
    devices: &[(&EnergyEnvelope, &Schedule)],
) -> Result<SplitReport, Error> {
    let grid = pool.series().grid();
    let mut report = SplitReport::default();
    for (i, (envelope, plan)) in devices.iter().enumerate() {
        if plan.series().grid() != grid {
            return Err(Error::GridMismatch {
                left: grid.clone(),
                right: plan.series().grid().clone(),
            });
        }
        let r = envelope.check(plan)?;
        if !r.fits() {
            report.devices.push((i, r));
        }
    }
    for (k, (isp, &planned)) in pool.series().iter().enumerate() {
        let sum: i128 = devices
            .iter()
            .filter_map(|(_, p)| p.series().values().get(k))
            .map(|p| i128::from(p.watts()))
            .sum();
        if sum != i128::from(planned.watts()) {
            report.sums.push(SumMismatch {
                label: grid.label_total(isp),
                pool: planned,
                devices: Power::from_watts(i64::try_from(sum).map_err(|_| overflow(sum))?),
            });
        }
    }
    Ok(report)
}

/// Whether devices can follow a pool plan together: [`find_split`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Split {
    /// They can: one plan per device, in the order given, on the pool plan's grid and with its
    /// provenance. One of possibly many.
    Found(Vec<Schedule>),
    /// No split exists, and why.
    Impossible(Obstacle),
}

/// Why no split of a pool plan exists.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Obstacle {
    /// One device has no plan at all: its own power and level bounds contradict each other.
    Device {
        /// Its index.
        index: usize,
        /// The first ISP after which no level it can reach is allowed.
        after: IspLabel,
    },
    /// Over these ISPs the plan takes more than the devices can.
    TooMuch {
        /// The ISPs, as runs in order.
        isps: Vec<RangeInclusive<u32>>,
        /// What the plan takes there.
        planned: Energy,
        /// The most the devices can take there together, whatever they do in the other ISPs.
        most: Energy,
    },
    /// Over these ISPs the plan takes less than the devices must, or feeds in more than they can.
    TooLittle {
        /// The ISPs, as runs in order.
        isps: Vec<RangeInclusive<u32>>,
        /// What the plan takes there.
        planned: Energy,
        /// The least the devices can take there together, whatever they do in the other ISPs.
        least: Energy,
    },
}

impl fmt::Display for Obstacle {
    /// `ISP 70: the plan takes 5 kWh, the devices at most 2.5 kWh` or `device 0 has no plan of
    /// its own: after ISP 70 (…) no level it can reach is allowed`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (isps, planned, side, bound) = match self {
            Obstacle::Device { index, after } => {
                return write!(
                    f,
                    "device {index} has no plan of its own: after {after} no level it can reach is allowed"
                );
            }
            Obstacle::TooMuch {
                isps,
                planned,
                most,
            } => (isps, planned, "at most", most),
            Obstacle::TooLittle {
                isps,
                planned,
                least,
            } => (isps, planned, "at least", least),
        };
        let one = matches!(isps.as_slice(), [r] if r.start() == r.end());
        f.write_str(if one { "ISP " } else { "ISPs " })?;
        for (k, r) in isps.iter().enumerate() {
            if k > 0 {
                f.write_str(", ")?;
            }
            write!(f, "{}", r.start())?;
            if r.end() > r.start() {
                write!(f, "–{}", r.end())?;
            }
        }
        write!(f, ": the plan takes {planned}, the devices {side} {bound}")
    }
}

/// One side per ISP of a device in whole watts; `None` where it is open.
type Side = Option<i128>;

/// A device's bounds in one ISP: its power, and the sum of its powers so far.
struct Step {
    power: (Side, Side),
    moved: (Side, Side),
}

/// `device`'s bounds per ISP. A level bound becomes one on the watts summed so far, rounded
/// inward: a sum of whole watts keeps the one exactly when it keeps the other.
fn steps(device: &EnergyEnvelope) -> Vec<Step> {
    let seconds = i128::from(device.grid().isp().minutes()) * 60;
    let initial = i128::from(device.initial().watt_seconds());
    device
        .grid()
        .numbers()
        .zip(device.slots())
        .map(|(isp, slot)| {
            let b = device.power().bounds(isp).unwrap_or_default();
            let level = slot.level();
            let gap = |e: Energy| i128::from(e.watt_seconds()) - initial;
            Step {
                power: (
                    b.min().map(|p| i128::from(p.watts())),
                    b.max().map(|p| i128::from(p.watts())),
                ),
                moved: (
                    level.min().map(|e| -(-gap(e)).div_euclid(seconds)),
                    level.max().map(|e| gap(e).div_euclid(seconds)),
                ),
            }
        })
        .collect()
}

/// The first position after which a device cannot be inside its bounds, whatever it did.
fn dead_end(steps: &[Step]) -> Option<usize> {
    let (mut low, mut high) = (Some(0), Some(0));
    steps.iter().position(|s| {
        let add = |a: Side, b: Side| Some(a? + b?);
        low = add(low, s.power.0).max(s.moved.0);
        high = match (add(high, s.power.1), s.moved.1) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        matches!((low, high), (Some(l), Some(h)) if l > h)
    })
}

/// A split of `pool` across `devices` in whole watts, if there is one; else what rules every
/// split out. Exact for power and level bounds together, where an [`Aggregate::Outer`] is not.
///
/// The split is the same for the same inputs. It is not the best one by any measure. A device
/// open on one side may be given any power there, so give each its real range.
///
/// ```
/// use flexibility::jiff::{Timestamp, tz::TimeZone};
/// use flexibility::pool::{self, Split};
/// use flexibility::*;
/// let grid = Grid::new(Timestamp::UNIX_EPOCH, IspDuration::FIFTEEN_MINUTES, 2, TimeZone::UTC)?;
/// let all = Window::new(grid.start(), grid.end())?;
/// let who = Provenance::new("agr.example", "pool-1", grid.start());
/// let charger = Envelope::unbounded(grid.clone()).apply(&Limit::band(all, kw!(0), kw!(10), who.clone())?)?;
/// // Both can draw 10 kW. The car's battery has room for 2.5 kWh only.
/// let car = EnergyEnvelope::new(charger.clone(), kwh!(0)).level_always(Level::between(kwh!(0), kwh!(2.5))?, who.clone())?;
/// let heater = EnergyEnvelope::new(charger, kwh!(0));
/// let plan = |watts: Vec<Power>| Ok::<_, Error>(Schedule::new(Series::new(grid.clone(), watts)?, who.clone()));
///
/// assert!(matches!(pool::find_split(&plan(vec![kw!(20), kw!(10)])?, &[&car, &heater])?, Split::Found(_)));
/// let Split::Impossible(why) = pool::find_split(&plan(vec![kw!(20), kw!(20)])?, &[&car, &heater])? else {
///     unreachable!("the car is full after the first ISP")
/// };
/// assert_eq!(why.to_string(), "ISPs 1–2: the plan takes 10 kWh, the devices at most 7.5 kWh");
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
///
/// # Errors
/// [`Error::NoData`] for no devices; [`Error::GridMismatch`] for a device on another grid;
/// [`Error::Overflow`] if an obstacle's energy leaves the range.
pub fn find_split(pool: &Schedule, devices: &[&EnergyEnvelope]) -> Result<Split, Error> {
    if devices.is_empty() {
        return Err(Error::NoData {
            what: "a pool needs at least one device",
        });
    }
    let grid = pool.series().grid();
    let mut bounds = Vec::with_capacity(devices.len());
    for (index, device) in devices.iter().enumerate() {
        pool.series().same_grid(device.grid())?;
        let steps = steps(device);
        if let Some(k) = dead_end(&steps) {
            return Ok(Split::Impossible(Obstacle::Device {
                index,
                after: grid.label_total(grid.numbers().nth(k).unwrap_or(grid.first())),
            }));
        }
        bounds.push(steps);
    }
    let planned: Vec<i128> = pool
        .series()
        .values()
        .iter()
        .map(|p| i128::from(p.watts()))
        .collect();

    // An open side is bounded by more than every finite number together, so no proof uses it.
    let sides = |s: &Step| [s.power.0, s.power.1, s.moved.0, s.moved.1];
    let finite = bounds.iter().flatten().flat_map(sides).flatten();
    let open: i128 = 1 + finite
        .chain(planned.iter().copied())
        .map(i128::abs)
        .sum::<i128>();

    // Node 0 is outside. Node 1 + t passes on the plan's power in ISP t. The node of a device
    // and an ISP gets the device's power and its sum so far, and passes the new sum on.
    let isps = planned.len();
    let node = |device: usize, t: usize| 1 + isps * (1 + device) + t;
    let mut network = Network::new(node(devices.len(), 0));
    for (t, &p) in planned.iter().enumerate() {
        network.arc(0, 1 + t, p, p);
    }
    let mut powers = Vec::with_capacity(devices.len());
    for (d, steps) in bounds.iter().enumerate() {
        let mut arcs = Vec::with_capacity(isps);
        for (t, s) in steps.iter().enumerate() {
            let range = |(low, high): (Side, Side)| (low.unwrap_or(-open), high.unwrap_or(open));
            let (low, high) = range(s.power);
            arcs.push(network.arc(1 + t, node(d, t), low, high));
            let (low, high) = range(s.moved);
            let after = if t + 1 < isps { node(d, t + 1) } else { 0 };
            network.arc(node(d, t), after, low, high);
        }
        powers.push(arcs);
    }

    match network.solve() {
        Ok(flow) => powers
            .into_iter()
            .map(|arcs| {
                let values = arcs
                    .into_iter()
                    .map(|a| i64::try_from(flow[a]).map(Power::from_watts))
                    .collect::<Result<_, _>>()
                    .map_err(|_| overflow(open))?;
                let series = Series::new(grid.clone(), values)?;
                Ok(Schedule::new(series, pool.provenance().clone()))
            })
            .collect::<Result<_, Error>>()
            .map(Split::Found),
        Err(cut) => {
            // More must enter the cut than can leave it. Without the outside node it holds the
            // ISPs that take too much; with it, the ISPs missing from it take too little.
            let too_much = !cut.inside[0];
            let mut named = Vec::new();
            let mut sum = 0;
            for (t, isp) in grid.numbers().enumerate() {
                if cut.inside[1 + t] == too_much {
                    sum += planned[t];
                    match named.last_mut() {
                        Some((_, last)) if *last + 1 == isp => *last = isp,
                        _ => named.push((isp, isp)),
                    }
                }
            }
            let isps = named.into_iter().map(|(a, b)| a..=b).collect();
            let seconds = i128::from(grid.isp().minutes()) * 60;
            let planned = Energy::from_sum(sum * seconds)?;
            Ok(Split::Impossible(if too_much {
                Obstacle::TooMuch {
                    isps,
                    planned,
                    most: Energy::from_sum((sum - cut.surplus) * seconds)?,
                }
            } else {
                Obstacle::TooLittle {
                    isps,
                    planned,
                    least: Energy::from_sum((sum + cut.surplus) * seconds)?,
                }
            }))
        }
    }
}
