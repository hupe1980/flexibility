//! Stored energy (levels, energy envelopes) and pools of devices.

use flexibility::LevelBroken;
use flexibility::jiff::tz::TimeZone;
use pyo3::IntoPyObjectExt;
use pyo3::exceptions::{PyNotImplementedError, PyTypeError};
use pyo3::prelude::*;

use crate::grid::{Grid, IspLabel, Window, timestamp};
use crate::shape::{Envelope, Headroom, Provenance, Schedule, Violation};
use crate::values::{Energy, Power, energy};
use crate::{OrRefuse, type_name};

fn optional_energy(
    obj: Option<&Bound<'_, PyAny>>,
    what: &str,
) -> PyResult<Option<flexibility::Energy>> {
    obj.filter(|o| !o.is_none())
        .map(|o| energy(o, what))
        .transpose()
}

/// A minimum and a maximum stored energy, either open.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Level(pub(crate) flexibility::Level);

#[pymethods]
impl Level {
    #[new]
    #[pyo3(signature = (min = None, max = None))]
    fn new(min: Option<&Bound<'_, PyAny>>, max: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        flexibility::Level::new(optional_energy(min, "min")?, optional_energy(max, "max")?)
            .map(Self)
            .or_refuse()
    }

    /// At least `min`: a departure energy.
    #[staticmethod]
    fn at_least(min: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(flexibility::Level::at_least(energy(min, "min")?)))
    }

    /// At most `max`: a capacity.
    #[staticmethod]
    fn at_most(max: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(flexibility::Level::at_most(energy(max, "max")?)))
    }

    /// From `min` to `max`: a state-of-charge window.
    #[staticmethod]
    fn between(min: &Bound<'_, PyAny>, max: &Bound<'_, PyAny>) -> PyResult<Self> {
        flexibility::Level::between(energy(min, "min")?, energy(max, "max")?)
            .map(Self)
            .or_refuse()
    }

    /// The minimum; `None` if open.
    #[getter]
    fn min(&self) -> Option<Energy> {
        self.0.min().map(Energy)
    }

    /// The maximum; `None` if open.
    #[getter]
    fn max(&self) -> Option<Energy> {
        self.0.max().map(Energy)
    }

    fn __contains__(&self, value: &Bound<'_, PyAny>) -> PyResult<bool> {
        Ok(self.0.contains(energy(value, "level")?))
    }

    fn __getnewargs__(&self) -> (Option<Energy>, Option<Energy>) {
        (self.min(), self.max())
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Level {}>", self.0)
    }
}

/// A power envelope with storage behind it: an initial level and level bounds between ISPs.
#[pyclass(frozen, eq, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq)]
pub(crate) struct EnergyEnvelope(pub(crate) flexibility::EnergyEnvelope);

#[pymethods]
impl EnergyEnvelope {
    /// Storage behind `power`, holding `initial` at the start of the grid, no level bound yet.
    #[new]
    fn new(power: &Envelope, initial: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(flexibility::EnergyEnvelope::new(
            power.0.clone(),
            energy(initial, "initial")?,
        )))
    }

    /// The power envelope.
    #[getter]
    fn power(&self) -> Envelope {
        Envelope(self.0.power().clone())
    }

    /// The grid.
    #[getter]
    fn grid(&self) -> Grid {
        Grid(self.0.grid().clone())
    }

    /// The level at the start of the grid.
    #[getter]
    fn initial(&self) -> Energy {
        Energy(self.0.initial())
    }

    /// Whether any level bound is set.
    #[getter]
    fn has_levels(&self) -> bool {
        self.0.has_levels()
    }

    /// The level bound after ISP `isp`; `None` outside the grid.
    fn level_after(&self, isp: u32) -> Option<Level> {
        self.0.level_after(isp).map(Level)
    }

    /// Who set the level bound after ISP `isp`: `(minimum, maximum)`; `None` outside the grid.
    fn level_sources(&self, isp: u32) -> Option<(Option<Provenance>, Option<Provenance>)> {
        self.0
            .level_sources(isp)
            .map(|(min, max)| (min.cloned().map(Provenance), max.cloned().map(Provenance)))
    }

    /// This envelope with `level` in force at instant `at`, the end of an ISP.
    fn level_at(
        &self,
        at: &Bound<'_, PyAny>,
        level: Level,
        provenance: Provenance,
    ) -> PyResult<Self> {
        self.0
            .level_at(timestamp(at, "at")?, level.0, provenance.0)
            .map(Self)
            .or_refuse()
    }

    /// This envelope with `level` in force after every ISP.
    fn level_always(&self, level: Level, provenance: Provenance) -> PyResult<Self> {
        self.0
            .level_always(level.0, provenance.0)
            .map(Self)
            .or_refuse()
    }

    /// The lowest and highest constant deviation over `window` that keeps `plan` inside this
    /// envelope; `None` if the plan does not fit.
    fn steady_headroom(
        &self,
        py: Python<'_>,
        plan: &Schedule,
        window: Window,
    ) -> PyResult<Option<Headroom>> {
        py.detach(|| self.0.steady_headroom(&plan.0, window.0))
            .map(|h| h.map(Headroom))
            .or_refuse()
    }

    /// Every power and level violation of `plan`.
    fn check(&self, py: Python<'_>, plan: &Schedule) -> PyResult<Report> {
        let report = py.detach(|| self.0.check(&plan.0)).or_refuse()?;
        Ok(Report::new(report, self.0.grid().zone()))
    }

    fn __repr__(&self) -> String {
        format!(
            "<EnergyEnvelope {}, initial {}>",
            self.0.grid(),
            self.0.initial()
        )
    }
}

/// Everything wrong with one plan against an energy envelope.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Report {
    inner: flexibility::Report,
    zone: TimeZone,
}

impl Report {
    fn new(inner: flexibility::Report, zone: &TimeZone) -> Self {
        Self {
            inner,
            zone: zone.clone(),
        }
    }
}

#[pymethods]
impl Report {
    /// Every ISP whose power leaves the power envelope.
    #[getter]
    fn power(&self) -> Vec<Violation> {
        self.inner
            .power
            .iter()
            .cloned()
            .map(|v| Violation::new(v, &self.zone))
            .collect()
    }

    /// Every boundary whose level leaves its bounds.
    #[getter]
    fn level(&self) -> Vec<LevelViolation> {
        self.inner
            .level
            .iter()
            .cloned()
            .map(|v| LevelViolation {
                inner: v,
                zone: self.zone.clone(),
            })
            .collect()
    }

    /// Whether the plan fits.
    #[getter]
    fn fits(&self) -> bool {
        self.inner.fits()
    }

    fn __bool__(&self) -> bool {
        self.inner.fits()
    }

    fn __str__(&self) -> String {
        if self.inner.fits() {
            return "fits".to_owned();
        }
        let power = self.inner.power.iter().map(ToString::to_string);
        let level = self.inner.level.iter().map(ToString::to_string);
        power.chain(level).collect::<Vec<_>>().join("\n")
    }

    fn __repr__(&self) -> String {
        format!(
            "<Report {} power, {} level violations>",
            self.inner.power.len(),
            self.inner.level.len()
        )
    }
}

/// One ISP boundary at which a plan's level leaves its bounds.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct LevelViolation {
    inner: flexibility::LevelViolation,
    zone: TimeZone,
}

#[pymethods]
impl LevelViolation {
    /// The ISP the boundary ends.
    #[getter]
    fn after(&self) -> IspLabel {
        IspLabel::new(self.inner.after, &self.zone)
    }

    /// The level the plan reaches there.
    #[getter]
    fn level(&self) -> Energy {
        Energy(self.inner.level)
    }

    /// `below_min` or `above_max`.
    #[getter]
    fn broken(&self) -> &'static str {
        match self.inner.broken {
            LevelBroken::Below(_) => "below_min",
            _ => "above_max",
        }
    }

    /// The bound broken.
    #[getter]
    fn bound(&self) -> Energy {
        match self.inner.broken {
            LevelBroken::Below(e) | LevelBroken::Above(e) => Energy(e),
            _ => Energy(flexibility::Energy::ZERO),
        }
    }

    /// Who set that bound.
    #[getter]
    fn source(&self) -> Provenance {
        Provenance(self.inner.source.clone())
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<LevelViolation {}>", self.inner)
    }
}

/// The envelope of a pool, and whether it is exact.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Aggregate(flexibility::pool::Aggregate);

#[pymethods]
impl Aggregate {
    /// The pool's envelope.
    #[getter]
    fn envelope(&self) -> EnergyEnvelope {
        EnergyEnvelope(self.0.envelope().clone())
    }

    /// Whether every pool plan inside it has a split the devices can follow. If not, decide
    /// a plan with `pool.find_split` before offering it.
    #[getter]
    fn is_exact(&self) -> bool {
        self.0.is_exact()
    }

    fn __repr__(&self) -> String {
        format!(
            "<Aggregate {} {}>",
            if self.0.is_exact() { "exact" } else { "outer" },
            self.0.envelope().grid()
        )
    }
}

fn energy_envelope<'py>(
    obj: &Bound<'py, PyAny>,
    what: &str,
) -> PyResult<Bound<'py, EnergyEnvelope>> {
    obj.cast::<EnergyEnvelope>().cloned().map_err(|_| {
        PyTypeError::new_err(format!("{what}: an EnergyEnvelope, got {}", type_name(obj)))
    })
}

/// The envelope of a pool of `devices` on one grid, set by `provenance`.
#[pyfunction]
fn aggregate(
    py: Python<'_>,
    devices: &Bound<'_, PyAny>,
    provenance: Provenance,
) -> PyResult<Aggregate> {
    let devices = devices
        .try_iter()?
        .map(|d| energy_envelope(&d?, "devices").map(|d| d.get().0.clone()))
        .collect::<PyResult<Vec<_>>>()?;
    py.detach(|| flexibility::pool::aggregate(&devices, provenance.0))
        .map(Aggregate)
        .or_refuse()
}

/// Everything wrong with a split.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct SplitReport {
    inner: flexibility::pool::SplitReport,
    zone: TimeZone,
}

#[pymethods]
impl SplitReport {
    /// Every ISP whose device plans do not sum to the pool plan.
    #[getter]
    fn sums(&self) -> Vec<SumMismatch> {
        self.inner
            .sums
            .iter()
            .map(|s| SumMismatch {
                inner: *s,
                zone: self.zone.clone(),
            })
            .collect()
    }

    /// `(index, report)` of every device whose plan misfits.
    #[getter]
    fn devices(&self) -> Vec<(usize, Report)> {
        self.inner
            .devices
            .iter()
            .map(|(i, r)| (*i, Report::new(r.clone(), &self.zone)))
            .collect()
    }

    /// Whether the split works.
    #[getter]
    fn fits(&self) -> bool {
        self.inner.fits()
    }

    fn __bool__(&self) -> bool {
        self.inner.fits()
    }

    fn __repr__(&self) -> String {
        format!(
            "<SplitReport {} sums, {} devices>",
            self.inner.sums.len(),
            self.inner.devices.len()
        )
    }
}

/// One ISP in which the device plans do not add up to the pool plan.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct SumMismatch {
    inner: flexibility::pool::SumMismatch,
    zone: TimeZone,
}

#[pymethods]
impl SumMismatch {
    /// The ISP.
    #[getter]
    fn label(&self) -> IspLabel {
        IspLabel::new(self.inner.label, &self.zone)
    }

    /// The pool plan's power.
    #[getter]
    fn pool(&self) -> Power {
        Power(self.inner.pool)
    }

    /// The sum of the device plans.
    #[getter]
    fn devices(&self) -> Power {
        Power(self.inner.devices)
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<SumMismatch {}>", self.inner)
    }
}

/// Checks a split of the `pool` plan across `devices`, each `(envelope, plan)`.
#[pyfunction]
fn check_split(
    py: Python<'_>,
    pool: &Schedule,
    devices: &Bound<'_, PyAny>,
) -> PyResult<SplitReport> {
    let pairs = devices
        .try_iter()?
        .map(|pair| {
            let pair = pair?;
            let (e, s): (Bound<'_, PyAny>, Bound<'_, PyAny>) = pair.extract().map_err(|_| {
                PyTypeError::new_err(format!(
                    "devices: (EnergyEnvelope, Schedule) pairs, got {}",
                    type_name(&pair)
                ))
            })?;
            let e = energy_envelope(&e, "devices")?.get().0.clone();
            let s = s
                .cast::<Schedule>()
                .map_err(|_| {
                    PyTypeError::new_err(format!(
                        "devices: (EnergyEnvelope, Schedule) pairs, got {}",
                        type_name(&s)
                    ))
                })?
                .get()
                .0
                .clone();
            Ok((e, s))
        })
        .collect::<PyResult<Vec<_>>>()?;
    let zone = pool.0.series().grid().zone().clone();
    let refs: Vec<_> = pairs.iter().map(|(e, s)| (e, s)).collect();
    let report = py
        .detach(|| flexibility::pool::check_split(&pool.0, &refs))
        .or_refuse()?;
    Ok(SplitReport {
        inner: report,
        zone,
    })
}

/// Why no split of a pool plan exists.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Obstacle {
    inner: flexibility::pool::Obstacle,
    zone: TimeZone,
}

/// The fields of the two obstacles that name ISPs.
type Bound3<'a> = (
    &'a [std::ops::RangeInclusive<u32>],
    flexibility::Energy,
    flexibility::Energy,
);

impl Obstacle {
    fn energies(&self) -> Option<Bound3<'_>> {
        use flexibility::pool::Obstacle as O;
        match &self.inner {
            O::TooMuch {
                isps,
                planned,
                most: bound,
            }
            | O::TooLittle {
                isps,
                planned,
                least: bound,
            } => Some((isps, *planned, *bound)),
            _ => None,
        }
    }
}

#[pymethods]
impl Obstacle {
    /// `device`, `too_much` or `too_little`.
    #[getter]
    fn kind(&self) -> PyResult<&'static str> {
        use flexibility::pool::Obstacle as O;
        match &self.inner {
            O::Device { .. } => Ok("device"),
            O::TooMuch { .. } => Ok("too_much"),
            O::TooLittle { .. } => Ok("too_little"),
            other => Err(PyNotImplementedError::new_err(other.to_string())),
        }
    }

    /// For `device`: the index of the device that has no plan of its own.
    #[getter]
    fn device(&self) -> Option<usize> {
        match &self.inner {
            flexibility::pool::Obstacle::Device { index, .. } => Some(*index),
            _ => None,
        }
    }

    /// For `device`: the first ISP after which no level it can reach is allowed.
    #[getter]
    fn after(&self) -> Option<IspLabel> {
        match &self.inner {
            flexibility::pool::Obstacle::Device { after, .. } => {
                Some(IspLabel::new(*after, &self.zone))
            }
            _ => None,
        }
    }

    /// The numbers of the ISPs that rule every split out together; empty for `device`.
    #[getter]
    fn isps(&self) -> Vec<u32> {
        self.energies()
            .map(|(isps, ..)| isps.iter().cloned().flatten().collect())
            .unwrap_or_default()
    }

    /// The energy the plan takes in those ISPs.
    #[getter]
    fn planned(&self) -> Option<Energy> {
        self.energies().map(|(_, planned, _)| Energy(planned))
    }

    /// The most (`too_much`) or the least (`too_little`) the devices can take there together.
    #[getter]
    fn possible(&self) -> Option<Energy> {
        self.energies().map(|(.., bound)| Energy(bound))
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Obstacle {}>", self.inner)
    }
}

/// One plan per device that sums to the `pool` plan and fits every device, or the `Obstacle`
/// that rules every split out.
#[pyfunction]
fn find_split<'py>(
    py: Python<'py>,
    pool: &Schedule,
    devices: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    let devices = devices
        .try_iter()?
        .map(|d| energy_envelope(&d?, "devices").map(|d| d.get().0.clone()))
        .collect::<PyResult<Vec<_>>>()?;
    let refs: Vec<_> = devices.iter().collect();
    match py
        .detach(|| flexibility::pool::find_split(&pool.0, &refs))
        .or_refuse()?
    {
        flexibility::pool::Split::Found(plans) => plans
            .into_iter()
            .map(Schedule)
            .collect::<Vec<_>>()
            .into_bound_py_any(py),
        flexibility::pool::Split::Impossible(inner) => Obstacle {
            inner,
            zone: pool.0.series().grid().zone().clone(),
        }
        .into_bound_py_any(py),
    }
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Level>()?;
    m.add_class::<EnergyEnvelope>()?;
    m.add_class::<Report>()?;
    m.add_class::<LevelViolation>()?;
    m.add_class::<Aggregate>()?;
    m.add_class::<SplitReport>()?;
    m.add_class::<SumMismatch>()?;
    m.add_class::<Obstacle>()?;
    m.add_function(wrap_pyfunction!(aggregate, m)?)?;
    m.add_function(wrap_pyfunction!(check_split, m)?)?;
    m.add_function(wrap_pyfunction!(find_split, m)?)?;
    Ok(())
}
