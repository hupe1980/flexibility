//! Provenance, bounds, limits, guarantees, envelopes, schedules, and the deviation bands of a
//! flexibility request.

use flexibility::{Broken, Disposition, MisfitKind};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyDict, PyList};

use crate::grid::{
    DeviationSeries, Grid, IspLabel, PowerSeries, Window, instant, range, starts, timestamp,
    zone_py,
};
use crate::values::{Deviation, Power, deviation, power};
use crate::{OrRefuse, refuse, type_name};

/// Who set a bound, under which reference, and when.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Provenance(pub(crate) flexibility::Provenance);

#[pymethods]
impl Provenance {
    /// `issuer` set it under `reference` (an order, rule or contract id) at `issued_at`.
    #[new]
    fn new(issuer: String, reference: String, issued_at: &Bound<'_, PyAny>) -> PyResult<Self> {
        for (what, text) in [("issuer", &issuer), ("reference", &reference)] {
            if text.is_empty() || text.chars().any(char::is_control) {
                return Err(refuse(
                    "provenance",
                    format!(
                        "{what} {}: one or more characters, none a control character",
                        crate::grid::shown(text)
                    ),
                ));
            }
        }
        Ok(Self(flexibility::Provenance::new(
            issuer,
            reference,
            timestamp(issued_at, "issued_at")?,
        )))
    }

    /// Who set it, such as `dso.example`.
    #[getter]
    fn issuer(&self) -> &str {
        self.0.issuer()
    }

    /// Under which order, rule or contract.
    #[getter]
    fn reference(&self) -> &str {
        self.0.reference()
    }

    /// When, UTC.
    #[getter]
    fn issued_at<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        instant(py, self.0.issued_at(), None)
    }

    fn __getnewargs__<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<(String, String, Bound<'py, PyAny>)> {
        Ok((
            self.0.issuer().to_owned(),
            self.0.reference().to_owned(),
            self.issued_at(py)?,
        ))
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!(
            "Provenance({:?}, {:?}, {})",
            self.0.issuer(),
            self.0.reference(),
            self.0.issued_at()
        )
    }
}

fn optional_power(
    obj: Option<&Bound<'_, PyAny>>,
    what: &str,
) -> PyResult<Option<flexibility::Power>> {
    obj.filter(|o| !o.is_none())
        .map(|o| power(o, what))
        .transpose()
}

/// A minimum and a maximum power, either open.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Bounds(pub(crate) flexibility::Bounds);

#[pymethods]
impl Bounds {
    #[new]
    #[pyo3(signature = (min = None, max = None))]
    fn new(min: Option<&Bound<'_, PyAny>>, max: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        flexibility::Bounds::new(optional_power(min, "min")?, optional_power(max, "max")?)
            .map(Self)
            .or_refuse()
    }

    /// No bound on either side.
    #[classattr]
    const UNBOUNDED: Bounds = Bounds(flexibility::Bounds::UNBOUNDED);

    /// At most `max`.
    #[staticmethod]
    fn at_most(max: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(flexibility::Bounds::at_most(power(max, "max")?)))
    }

    /// At least `min`.
    #[staticmethod]
    fn at_least(min: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(flexibility::Bounds::at_least(power(min, "min")?)))
    }

    /// The minimum; `None` if open.
    #[getter]
    fn min(&self) -> Option<Power> {
        self.0.min().map(Power)
    }

    /// The maximum; `None` if open.
    #[getter]
    fn max(&self) -> Option<Power> {
        self.0.max().map(Power)
    }

    fn __contains__(&self, value: &Bound<'_, PyAny>) -> PyResult<bool> {
        Ok(self.0.contains(power(value, "power")?))
    }

    fn __getnewargs__(&self) -> (Option<Power>, Option<Power>) {
        (self.min(), self.max())
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Bounds {}>", self.0)
    }
}

/// A bound on power over a window, with its provenance.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Limit(pub(crate) flexibility::Limit);

#[pymethods]
impl Limit {
    #[new]
    fn new(window: Window, bounds: Bounds, provenance: Provenance) -> Self {
        Self(flexibility::Limit::new(window.0, bounds.0, provenance.0))
    }

    /// Consumption of at most `max` over `window`.
    #[staticmethod]
    fn consumption_cap(
        window: Window,
        max: &Bound<'_, PyAny>,
        provenance: Provenance,
    ) -> PyResult<Self> {
        Ok(Self(flexibility::Limit::consumption_cap(
            window.0,
            power(max, "max")?,
            provenance.0,
        )))
    }

    /// Feed-in of at most `amount` (a magnitude) over `window`.
    #[staticmethod]
    fn feed_in_cap(
        window: Window,
        amount: &Bound<'_, PyAny>,
        provenance: Provenance,
    ) -> PyResult<Self> {
        flexibility::Limit::feed_in_cap(window.0, power(amount, "amount")?, provenance.0)
            .map(Self)
            .or_refuse()
    }

    /// Consumption of at least `min` over `window`.
    #[staticmethod]
    fn consumption_floor(
        window: Window,
        min: &Bound<'_, PyAny>,
        provenance: Provenance,
    ) -> PyResult<Self> {
        Ok(Self(flexibility::Limit::consumption_floor(
            window.0,
            power(min, "min")?,
            provenance.0,
        )))
    }

    /// Feed-in of at least `amount` (a magnitude) over `window`.
    #[staticmethod]
    fn feed_in_floor(
        window: Window,
        amount: &Bound<'_, PyAny>,
        provenance: Provenance,
    ) -> PyResult<Self> {
        flexibility::Limit::feed_in_floor(window.0, power(amount, "amount")?, provenance.0)
            .map(Self)
            .or_refuse()
    }

    /// Power between `min` and `max` over `window`.
    #[staticmethod]
    fn band(
        window: Window,
        min: &Bound<'_, PyAny>,
        max: &Bound<'_, PyAny>,
        provenance: Provenance,
    ) -> PyResult<Self> {
        flexibility::Limit::band(
            window.0,
            power(min, "min")?,
            power(max, "max")?,
            provenance.0,
        )
        .map(Self)
        .or_refuse()
    }

    /// The window.
    #[getter]
    fn window(&self) -> Window {
        Window(self.0.window())
    }

    /// The bounds.
    #[getter]
    fn bounds(&self) -> Bounds {
        Bounds(self.0.bounds())
    }

    /// Who set it.
    #[getter]
    fn provenance(&self) -> Provenance {
        Provenance(self.0.provenance().clone())
    }

    /// The ISP numbers of `grid` the limit touches; `None` if none.
    fn isps<'py>(&self, py: Python<'py>, grid: Grid) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0
            .isps(&grid.0)
            .map(|r| range(py, *r.start(), *r.end()))
            .transpose()
    }

    /// Whether `measured` average power kept the limit, judged on the ISPs wholly inside its
    /// window; refused if there are none.
    fn check(&self, measured: PowerSeries) -> PyResult<Adherence> {
        let inner = self.0.check(&measured.0).or_refuse()?;
        let zone = measured.0.grid().zone().clone();
        Ok(Adherence { inner, zone })
    }

    fn __getnewargs__(&self) -> (Window, Bounds, Provenance) {
        (self.window(), self.bounds(), self.provenance())
    }

    fn __repr__(&self) -> String {
        format!(
            "<Limit {} over {} set by {}>",
            self.0.bounds(),
            self.0.window(),
            self.0.provenance()
        )
    }
}

/// Power an envelope must keep allowing over a window: a cap below it is refused (§ 14a EnWG).
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Guarantee(pub(crate) flexibility::Guarantee);

#[pymethods]
impl Guarantee {
    /// Consumption of `amount` stays allowed over `window`: no maximum below it.
    #[staticmethod]
    fn consumption(
        window: Window,
        amount: &Bound<'_, PyAny>,
        provenance: Provenance,
    ) -> PyResult<Self> {
        flexibility::Guarantee::consumption(window.0, power(amount, "amount")?, provenance.0)
            .map(Self)
            .or_refuse()
    }

    /// Feed-in of `amount` stays allowed over `window`: no minimum above `-amount`.
    #[staticmethod]
    fn feed_in(
        window: Window,
        amount: &Bound<'_, PyAny>,
        provenance: Provenance,
    ) -> PyResult<Self> {
        flexibility::Guarantee::feed_in(window.0, power(amount, "amount")?, provenance.0)
            .map(Self)
            .or_refuse()
    }

    /// The window.
    #[getter]
    fn window(&self) -> Window {
        Window(self.0.window())
    }

    /// The guaranteed power: positive for consumption, negative for feed-in.
    #[getter]
    fn power(&self) -> Power {
        Power(self.0.power())
    }

    /// Who guarantees it.
    #[getter]
    fn provenance(&self) -> Provenance {
        Provenance(self.0.provenance().clone())
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Guarantee {}>", self.0)
    }
}

/// The strictest bound per ISP of a grid, each naming who set it.
#[pyclass(frozen, eq, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq)]
pub(crate) struct Envelope(pub(crate) flexibility::Envelope);

#[pymethods]
impl Envelope {
    /// No bound in any ISP of `grid`.
    #[staticmethod]
    fn unbounded(grid: Grid) -> Self {
        Self(flexibility::Envelope::unbounded(grid.0))
    }

    /// This envelope with `limit` applied: per ISP the stricter bound on each side. A bound
    /// that empties an ISP or cuts below a guarantee is refused.
    fn apply(&self, limit: &Limit) -> PyResult<Self> {
        self.0.apply(&limit.0).map(Self).or_refuse()
    }

    /// This envelope with every limit of `limits` applied, in order.
    fn apply_all(&self, limits: &Bound<'_, PyAny>) -> PyResult<Self> {
        let mut e = self.0.clone();
        for l in limits.try_iter()? {
            let l = l?;
            let l = l.cast::<Limit>().map_err(|_| {
                PyTypeError::new_err(format!("limits: Limit, got {}", type_name(&l)))
            })?;
            e = e.apply(&l.get().0).or_refuse()?;
        }
        Ok(Self(e))
    }

    /// Both envelopes at once: per ISP the stricter bound on each side.
    fn combine(&self, other: &Envelope) -> PyResult<Self> {
        self.0.combine(&other.0).map(Self).or_refuse()
    }

    /// This envelope with `guarantee` in force: refused if a bound already cuts below it.
    fn guarantee(&self, guarantee: &Guarantee) -> PyResult<Self> {
        self.0.guarantee(&guarantee.0).map(Self).or_refuse()
    }

    /// The guarantees in force.
    #[getter]
    fn guarantees(&self) -> Vec<Guarantee> {
        self.0.guarantees().iter().cloned().map(Guarantee).collect()
    }

    /// The grid.
    #[getter]
    fn grid(&self) -> Grid {
        Grid(self.0.grid().clone())
    }

    /// Every provenance of a limit applied, in order.
    #[getter]
    fn provenances(&self) -> Vec<Provenance> {
        self.0
            .provenances()
            .iter()
            .cloned()
            .map(Provenance)
            .collect()
    }

    /// The bounds of ISP `isp`; `None` outside the grid.
    fn bounds(&self, isp: u32) -> Option<Bounds> {
        self.0.bounds(isp).map(Bounds)
    }

    /// Who set the maximum of ISP `isp`.
    fn max_source(&self, isp: u32) -> Option<Provenance> {
        self.0.max_source(isp).cloned().map(Provenance)
    }

    /// Who set the minimum of ISP `isp`.
    fn min_source(&self, isp: u32) -> Option<Provenance> {
        self.0.min_source(isp).cloned().map(Provenance)
    }

    /// Why ISP `isp` allows what it allows; `None` outside the grid.
    fn explain(&self, isp: u32) -> Option<Explanation> {
        self.0
            .explain(isp)
            .map(|e| Explanation::new(e, self.0.grid().zone()))
    }

    /// How far `schedule` may move in each ISP: a `Headroom` by ISP number.
    fn headroom<'py>(&self, py: Python<'py>, schedule: &Schedule) -> PyResult<Bound<'py, PyDict>> {
        let h = self.0.headroom(&schedule.0).or_refuse()?;
        let d = PyDict::new(py);
        for (isp, room) in h.grid().numbers().zip(h.values()) {
            d.set_item(isp, Headroom(*room))?;
        }
        Ok(d)
    }

    /// One mapping per ISP: `isp`, `start`, `min_w`, `max_w`, `min_source`, `max_source`.
    fn records<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let grid = self.0.grid();
        let rows = grid
            .numbers()
            .map(|isp| {
                let d = PyDict::new(py);
                let b = self.0.bounds(isp).unwrap_or(flexibility::Bounds::UNBOUNDED);
                d.set_item("isp", isp)?;
                let start = grid
                    .interval(isp)
                    .map(|w| instant(py, w.from(), Some(grid.zone())))
                    .transpose()?;
                d.set_item("start", start)?;
                d.set_item("min_w", b.min().map(|p| p.watts()))?;
                d.set_item("max_w", b.max().map(|p| p.watts()))?;
                d.set_item(
                    "min_source",
                    self.0.min_source(isp).map(ToString::to_string),
                )?;
                d.set_item(
                    "max_source",
                    self.0.max_source(isp).map(ToString::to_string),
                )?;
                Ok(d)
            })
            .collect::<PyResult<Vec<_>>>()?;
        PyList::new(py, rows)
    }

    /// A pandas DataFrame indexed by ISP start: `isp`, `min_w`, `max_w` (nullable),
    /// `min_source`, `max_source`.
    fn to_pandas<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        frame(py, self.0.grid(), &self.columns(py)?, "pandas")
    }

    /// A Polars DataFrame: `start`, `isp`, `min_w`, `max_w`, `min_source`, `max_source`.
    fn to_polars<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        frame(py, self.0.grid(), &self.columns(py)?, "polars")
    }

    fn __repr__(&self) -> String {
        format!(
            "<Envelope {}, {} limits>",
            self.0.grid(),
            self.0.provenances().len()
        )
    }
}

impl Envelope {
    fn columns<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let grid = self.0.grid();
        let cols = PyDict::new(py);
        let bounds: Vec<_> = grid
            .numbers()
            .map(|n| self.0.bounds(n).unwrap_or(flexibility::Bounds::UNBOUNDED))
            .collect();
        cols.set_item("isp", grid.numbers().collect::<Vec<_>>())?;
        cols.set_item(
            "min_w",
            bounds
                .iter()
                .map(|b| b.min().map(|p| p.watts()))
                .collect::<Vec<_>>(),
        )?;
        cols.set_item(
            "max_w",
            bounds
                .iter()
                .map(|b| b.max().map(|p| p.watts()))
                .collect::<Vec<_>>(),
        )?;
        cols.set_item(
            "min_source",
            grid.numbers()
                .map(|n| self.0.min_source(n).map(ToString::to_string))
                .collect::<Vec<_>>(),
        )?;
        cols.set_item(
            "max_source",
            grid.numbers()
                .map(|n| self.0.max_source(n).map(ToString::to_string))
                .collect::<Vec<_>>(),
        )?;
        Ok(cols)
    }
}

/// A pandas DataFrame of `columns` indexed by the ISP starts of `grid`.
pub(crate) fn frame<'py>(
    py: Python<'py>,
    grid: &flexibility::Grid,
    columns: &Bound<'py, PyDict>,
    flavor: &str,
) -> PyResult<Bound<'py, PyAny>> {
    py.import("flexibility._frames")?.getattr("frame")?.call1((
        starts(grid),
        zone_py(py, grid.zone())?,
        columns,
        flavor,
    ))
}

/// Why one ISP allows what it allows.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Explanation {
    inner: flexibility::Explanation,
    zone: flexibility::jiff::tz::TimeZone,
}

impl Explanation {
    fn new(inner: flexibility::Explanation, zone: &flexibility::jiff::tz::TimeZone) -> Self {
        Self {
            inner,
            zone: zone.clone(),
        }
    }
}

#[pymethods]
impl Explanation {
    /// The ISP.
    #[getter]
    fn label(&self) -> IspLabel {
        IspLabel::new(self.inner.label, &self.zone)
    }

    /// The effective bounds.
    #[getter]
    fn bounds(&self) -> Bounds {
        Bounds(self.inner.bounds)
    }

    /// Who set the maximum.
    #[getter]
    fn max_source(&self) -> Option<Provenance> {
        self.inner.max_source.clone().map(Provenance)
    }

    /// Who set the minimum.
    #[getter]
    fn min_source(&self) -> Option<Provenance> {
        self.inner.min_source.clone().map(Provenance)
    }

    /// Every other limit applied to this ISP, in the order applied.
    #[getter]
    fn shadowed(&self) -> Vec<(Bounds, Provenance)> {
        self.inner
            .shadowed
            .iter()
            .map(|(b, p)| (Bounds(*b), Provenance(p.clone())))
            .collect()
    }

    /// The guarantees in force in this ISP.
    #[getter]
    fn guaranteed(&self) -> Vec<Guarantee> {
        self.inner
            .guaranteed
            .iter()
            .cloned()
            .map(Guarantee)
            .collect()
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Explanation {}>", self.inner.label)
    }
}

/// How far a schedule may move: `None` on a side nothing bounds.
#[pyclass(frozen, eq, hash, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Headroom(pub(crate) flexibility::Headroom);

#[pymethods]
impl Headroom {
    /// To the maximum: positive is room to consume more.
    #[getter]
    fn up(&self) -> Option<Deviation> {
        self.0.up.map(Deviation)
    }

    /// To the minimum: negative is room to consume less or feed in more.
    #[getter]
    fn down(&self) -> Option<Deviation> {
        self.0.down.map(Deviation)
    }

    fn __repr__(&self) -> String {
        let side = |d: Option<flexibility::Deviation>| {
            d.map_or_else(|| "unbounded".to_owned(), |d| d.to_string())
        };
        format!(
            "<Headroom down {}, up {}>",
            side(self.0.down),
            side(self.0.up)
        )
    }
}

/// Planned power per ISP, with provenance.
#[pyclass(frozen, eq, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq)]
pub(crate) struct Schedule(pub(crate) flexibility::Schedule);

#[pymethods]
impl Schedule {
    #[new]
    fn new(series: PowerSeries, provenance: Provenance) -> Self {
        Self(flexibility::Schedule::new(series.0, provenance.0))
    }

    /// The planned power.
    #[getter]
    fn series(&self) -> PowerSeries {
        PowerSeries(self.0.series().clone())
    }

    /// Who planned it.
    #[getter]
    fn provenance(&self) -> Provenance {
        Provenance(self.0.provenance().clone())
    }

    /// The grid.
    #[getter]
    fn grid(&self) -> Grid {
        Grid(self.0.series().grid().clone())
    }

    /// Every ISP in which the plan leaves `envelope`; empty if it fits.
    fn check(&self, envelope: &Envelope) -> PyResult<Vec<Violation>> {
        let zone = envelope.0.grid().zone().clone();
        Ok(self
            .0
            .check(&envelope.0)
            .or_refuse()?
            .into_iter()
            .map(|v| Violation::new(v, &zone))
            .collect())
    }

    fn __getnewargs__(&self) -> (PowerSeries, Provenance) {
        (self.series(), self.provenance())
    }

    fn __repr__(&self) -> String {
        format!(
            "<Schedule {} by {}>",
            self.0.series().grid(),
            self.0.provenance()
        )
    }
}

/// How measured power kept one limit, judged on the ISPs wholly inside its window.
#[pyclass(frozen, eq, hash, module = "flexibility")]
#[derive(Clone)]
pub(crate) struct Adherence {
    inner: flexibility::Adherence,
    zone: flexibility::jiff::tz::TimeZone,
}

impl PartialEq for Adherence {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl Eq for Adherence {}

impl std::hash::Hash for Adherence {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.inner.hash(state);
    }
}

#[pymethods]
impl Adherence {
    /// The ISP numbers judged: those wholly inside the limit's window.
    #[getter]
    fn judged<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        range(py, *self.inner.judged.start(), *self.inner.judged.end())
    }

    /// Every judged ISP whose average broke the limit.
    #[getter]
    fn violations(&self) -> Vec<Violation> {
        self.inner
            .violations
            .iter()
            .map(|v| Violation::new(v.clone(), &self.zone))
            .collect()
    }

    /// Whether no judged ISP broke the limit.
    #[getter]
    fn kept(&self) -> bool {
        self.inner.kept()
    }

    fn __repr__(&self) -> String {
        format!(
            "<Adherence ISPs {} to {}: {} broken>",
            self.inner.judged.start(),
            self.inner.judged.end(),
            self.inner.violations.len()
        )
    }
}

/// One ISP in which planned or measured power leaves its bounds.
#[pyclass(frozen, eq, hash, module = "flexibility")]
#[derive(Clone)]
pub(crate) struct Violation {
    inner: flexibility::Violation,
    zone: flexibility::jiff::tz::TimeZone,
}

impl PartialEq for Violation {
    fn eq(&self, other: &Self) -> bool {
        self.inner == other.inner
    }
}

impl Eq for Violation {}

impl std::hash::Hash for Violation {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.inner.hash(state);
    }
}

impl Violation {
    pub(crate) fn new(
        inner: flexibility::Violation,
        zone: &flexibility::jiff::tz::TimeZone,
    ) -> Self {
        Self {
            inner,
            zone: zone.clone(),
        }
    }
}

#[pymethods]
impl Violation {
    /// The ISP.
    #[getter]
    fn label(&self) -> IspLabel {
        IspLabel::new(self.inner.label, &self.zone)
    }

    /// The ISP number.
    #[getter]
    fn isp(&self) -> u32 {
        self.inner.label.isp()
    }

    /// The power, planned or measured.
    #[getter]
    fn power(&self) -> Power {
        Power(self.inner.power)
    }

    /// `above_max` or `below_min`.
    #[getter]
    fn broken(&self) -> &'static str {
        match self.inner.broken {
            Broken::AboveMax(_) => "above_max",
            _ => "below_min",
        }
    }

    /// The bound broken.
    #[getter]
    fn bound(&self) -> Power {
        match self.inner.broken {
            Broken::AboveMax(p) | Broken::BelowMin(p) => Power(p),
            _ => Power(flexibility::Power::ZERO),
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
        format!("<Violation {}>", self.inner)
    }
}

fn disposition(name: &str) -> PyResult<Disposition> {
    Ok(match name {
        "requested" => Disposition::Requested,
        "available" => Disposition::Available,
        "unstated" => Disposition::Unstated,
        _ => {
            return Err(refuse(
                "disposition",
                format!("disposition {name:?}: one of requested, available, unstated"),
            ));
        }
    })
}

fn disposition_name(d: Disposition) -> &'static str {
    match d {
        Disposition::Requested => "requested",
        Disposition::Available => "available",
        _ => "unstated",
    }
}

/// A band on the deviation from a baseline in one ISP, `requested` or `available`.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Band(pub(crate) flexibility::Band);

#[pymethods]
impl Band {
    #[new]
    #[pyo3(signature = (min, max, *, disposition))]
    fn new(min: &Bound<'_, PyAny>, max: &Bound<'_, PyAny>, disposition: &str) -> PyResult<Self> {
        flexibility::Band::new(
            deviation(min, "min")?,
            deviation(max, "max")?,
            self::disposition(disposition)?,
        )
        .map(Self)
        .or_refuse()
    }

    /// The lowest deviation.
    #[getter]
    fn min(&self) -> Deviation {
        Deviation(self.0.min)
    }

    /// The highest deviation.
    #[getter]
    fn max(&self) -> Deviation {
        Deviation(self.0.max)
    }

    /// `requested`, `available` or `unstated`.
    #[getter]
    fn disposition(&self) -> &'static str {
        disposition_name(self.0.disposition)
    }

    fn __contains__(&self, value: &Bound<'_, PyAny>) -> PyResult<bool> {
        Ok(self.0.contains(deviation(value, "deviation")?))
    }

    fn __getnewargs_ex__<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<((Deviation, Deviation), Bound<'py, PyDict>)> {
        let kwargs = PyDict::new(py);
        kwargs.set_item("disposition", self.disposition())?;
        Ok(((self.min(), self.max()), kwargs))
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Band {}>", self.0)
    }
}

/// What a flexibility request asks for: a band on the deviation per ISP, or none.
#[pyclass(frozen, eq, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq)]
pub(crate) struct DeviationEnvelope(pub(crate) flexibility::DeviationEnvelope);

fn optional_deviations(
    grid: &flexibility::Grid,
    values: &Bound<'_, PyAny>,
) -> PyResult<flexibility::Series<Option<flexibility::Deviation>>> {
    let v = values
        .try_iter()?
        .map(|v| {
            let v = v?;
            if v.is_none() {
                Ok(None)
            } else {
                deviation(&v, "offer").map(Some)
            }
        })
        .collect::<PyResult<Vec<_>>>()?;
    flexibility::Series::new(grid.clone(), v).or_refuse()
}

#[pymethods]
impl DeviationEnvelope {
    /// One `Band` or `None` per ISP of `grid`, set by `provenance`.
    #[new]
    fn new(grid: Grid, bands: &Bound<'_, PyAny>, provenance: Provenance) -> PyResult<Self> {
        let b = bands
            .try_iter()?
            .map(|b| {
                let b = b?;
                if b.is_none() {
                    return Ok(None);
                }
                b.cast::<Band>().map(|b| Some(b.get().0)).map_err(|_| {
                    PyTypeError::new_err(format!("bands: Band or None, got {}", type_name(&b)))
                })
            })
            .collect::<PyResult<Vec<_>>>()?;
        let series = flexibility::Series::new(grid.0, b).or_refuse()?;
        Ok(Self(flexibility::DeviationEnvelope::new(
            series,
            provenance.0,
        )))
    }

    /// The grid.
    #[getter]
    fn grid(&self) -> Grid {
        Grid(self.0.grid().clone())
    }

    /// The bands, `None` where the request names none.
    #[getter]
    fn bands(&self) -> Vec<Option<Band>> {
        self.0
            .bands()
            .values()
            .iter()
            .map(|b| b.map(Band))
            .collect()
    }

    /// Who requested it.
    #[getter]
    fn provenance(&self) -> Provenance {
        Provenance(self.0.provenance().clone())
    }

    /// The band of ISP `isp`; `None` where there is none.
    fn band(&self, isp: u32) -> Option<Band> {
        self.0.band(isp).map(Band)
    }

    /// Every ISP in which `offer` misfits. `offer` is a `DeviationSeries` on the request's grid
    /// or a slice of it; deviations and `None` (not offered) per ISP of `grid`; or a
    /// `(grid, deviations)` pair as `uftp.offer` gives it.
    #[pyo3(signature = (offer, *, grid = None))]
    fn check(&self, offer: &Bound<'_, PyAny>, grid: Option<Grid>) -> PyResult<Vec<Misfit>> {
        if grid.is_none()
            && let Ok(pair) = offer.cast::<pyo3::types::PyTuple>()
            && pair.len() == 2
            && let Ok(g) = pair.get_item(0)?.extract::<Grid>()
        {
            return self.check(&pair.get_item(1)?, Some(g));
        }
        let zone = self.0.grid().zone().clone();
        let misfits = if let Ok(s) = offer.cast::<DeviationSeries>() {
            if grid.is_some() {
                return Err(PyTypeError::new_err(
                    "grid: only for a sequence of deviations; a DeviationSeries has its own",
                ));
            }
            self.0.check(&s.get().0)
        } else {
            let g = grid.map_or_else(|| self.0.grid().clone(), |g| g.0);
            self.0.check(&optional_deviations(&g, offer)?)
        }
        .or_refuse()?;
        Ok(misfits
            .into_iter()
            .map(|m| Misfit {
                inner: m,
                zone: zone.clone(),
            })
            .collect())
    }

    /// The absolute envelope the request means once `baseline` is agreed.
    fn resolve(&self, baseline: &PowerSeries) -> PyResult<Envelope> {
        self.0.resolve(&baseline.0).map(Envelope).or_refuse()
    }

    fn __repr__(&self) -> String {
        format!(
            "<DeviationEnvelope {} by {}>",
            self.0.grid(),
            self.0.provenance()
        )
    }
}

/// One ISP in which an offer or order misfits a request.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Misfit {
    inner: flexibility::Misfit,
    zone: flexibility::jiff::tz::TimeZone,
}

#[pymethods]
impl Misfit {
    /// The ISP.
    #[getter]
    fn label(&self) -> IspLabel {
        IspLabel::new(self.inner.label, &self.zone)
    }

    /// The ISP number.
    #[getter]
    fn isp(&self) -> u32 {
        self.inner.label.isp()
    }

    /// `outside` (offered outside the band), `unrequested` (offered where nothing was
    /// requested) or `not_offered` (nothing offered where the band excludes 0 W).
    #[getter]
    fn kind(&self) -> &'static str {
        match self.inner.kind {
            MisfitKind::Outside { .. } => "outside",
            MisfitKind::Unrequested { .. } => "unrequested",
            _ => "not_offered",
        }
    }

    /// The offered deviation; `None` if nothing was offered.
    #[getter]
    fn offered(&self) -> Option<Deviation> {
        match self.inner.kind {
            MisfitKind::Outside { offered, .. } | MisfitKind::Unrequested { offered } => {
                Some(Deviation(offered))
            }
            _ => None,
        }
    }

    /// The band left; `None` where nothing was requested.
    #[getter]
    fn band(&self) -> Option<Band> {
        match self.inner.kind {
            MisfitKind::Outside { band, .. } | MisfitKind::NotOffered { band } => Some(Band(band)),
            _ => None,
        }
    }

    /// Who set the request.
    #[getter]
    fn source(&self) -> Provenance {
        Provenance(self.inner.source.clone())
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Misfit {}>", self.inner)
    }
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Provenance>()?;
    m.add_class::<Bounds>()?;
    m.add_class::<Limit>()?;
    m.add_class::<Guarantee>()?;
    m.add_class::<Envelope>()?;
    m.add_class::<Explanation>()?;
    m.add_class::<Headroom>()?;
    m.add_class::<Schedule>()?;
    m.add_class::<Adherence>()?;
    m.add_class::<Violation>()?;
    m.add_class::<Band>()?;
    m.add_class::<DeviationEnvelope>()?;
    m.add_class::<Misfit>()?;
    Ok(())
}
