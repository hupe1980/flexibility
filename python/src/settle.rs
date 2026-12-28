//! Settlement, receipts, digests, rebound and accuracy.

use flexibility::jiff::tz::TimeZone;
use pyo3::IntoPyObjectExt;
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyList, PyString, PyTuple};

use crate::baseline::Baseline;
use crate::grid::{DeviationSeries, Grid, IspLabel, PowerSeries, instant, zone, zone_py};
use crate::shape::frame;
use crate::values::{Deviation, Energy, Power};
use crate::{OrRefuse, refuse, type_name};

/// A `sha256:` digest of a canonical text.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Digest(pub(crate) flexibility::Digest);

#[pymethods]
impl Digest {
    /// `sha256:` and 64 hex digits.
    #[new]
    fn new(text: &str) -> PyResult<Self> {
        text.parse().map(Self).or_refuse()
    }

    /// The SHA-256 of `data`.
    #[staticmethod]
    fn of(data: &[u8]) -> Self {
        Self(flexibility::Digest::of(data))
    }

    /// The 64 hex digits.
    #[getter]
    fn hex(&self) -> String {
        self.0
            .as_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// The 32 bytes.
    #[getter]
    fn bytes<'py>(&self, py: Python<'py>) -> Bound<'py, PyBytes> {
        PyBytes::new(py, self.0.as_bytes())
    }

    fn __getnewargs__(&self) -> (String,) {
        (self.0.to_string(),)
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("Digest('{}')", self.0)
    }
}

/// Where the actual power was measured: `MeasurementPoint.CONNECTION_POINT` or a device.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct MeasurementPoint(pub(crate) flexibility::MeasurementPoint);

#[pymethods]
impl MeasurementPoint {
    /// The grid connection point.
    #[classattr]
    #[allow(non_snake_case)]
    fn CONNECTION_POINT() -> Self {
        Self(flexibility::MeasurementPoint::ConnectionPoint)
    }

    /// A device's own meter: `id` is 1–64 characters without control characters.
    #[staticmethod]
    fn device(id: &str) -> PyResult<Self> {
        flexibility::MeasurementPoint::device(id)
            .map(Self)
            .or_refuse()
    }

    /// The device id; `None` at the connection point.
    #[getter]
    fn device_id(&self) -> Option<&str> {
        match &self.0 {
            flexibility::MeasurementPoint::Device(id) => Some(id.as_str()),
            _ => None,
        }
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        let cls = py.get_type::<Self>();
        match slf.get().device_id() {
            Some(id) => (cls.getattr("device")?, (id.to_owned(),)).into_pyobject(py),
            None => (
                py.import("builtins")?.getattr("getattr")?,
                (cls, "CONNECTION_POINT"),
            )
                .into_pyobject(py),
        }
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        match self.device_id() {
            Some(id) => format!("MeasurementPoint.device({id:?})"),
            None => "MeasurementPoint.CONNECTION_POINT".to_owned(),
        }
    }
}

/// Settles `actual` against `baseline` for `ordered`, ISP by ISP, as UFTP 3.1 § 2.6 computes it.
#[pyfunction]
#[pyo3(signature = (baseline, actual, ordered, *, measured_at))]
fn settle(
    py: Python<'_>,
    baseline: &Baseline,
    actual: &PowerSeries,
    ordered: &DeviationSeries,
    measured_at: MeasurementPoint,
) -> PyResult<Settlement> {
    py.detach(|| flexibility::settle(&baseline.0, &actual.0, &ordered.0, measured_at.0))
        .map(Settlement)
        .or_refuse()
}

/// A settlement: every line, the totals, and what it was computed from.
#[pyclass(frozen, eq, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq)]
pub(crate) struct Settlement(pub(crate) flexibility::Settlement);

impl Settlement {
    fn zone(&self) -> &TimeZone {
        self.0.grid().zone()
    }
}

/// The text of a receipt exactly as received: `str`, or `bytes` that must be UTF-8.
fn received<'a>(text: &'a Bound<'_, PyAny>) -> PyResult<&'a str> {
    if let Ok(s) = text.cast::<PyString>() {
        return s.to_str();
    }
    if let Ok(b) = text.cast::<PyBytes>() {
        let bytes = b.as_bytes();
        if bytes.len() > flexibility::MAX_RECEIPT_BYTES {
            return Err(refuse("receipt", "receipt exceeds the 96 MiB input limit"));
        }
        return std::str::from_utf8(bytes).map_err(|e| {
            refuse(
                "receipt",
                format!(
                    "receipt: not UTF-8 at byte {}; pass the bytes exactly as received",
                    e.valid_up_to()
                ),
            )
        });
    }
    Err(PyTypeError::new_err(format!(
        "text: str or bytes as received, got {}",
        type_name(text)
    )))
}

#[pymethods]
impl Settlement {
    /// Reads a settlement back from its canonical text (`str` or UTF-8 `bytes`, exactly as
    /// received), with `zone` for its labels. Anything not byte for byte canonical, or a line
    /// that breaks the settlement rule, is refused with `Error.path`.
    #[staticmethod]
    fn from_canonical(
        py: Python<'_>,
        text: &Bound<'_, PyAny>,
        zone: &Bound<'_, PyAny>,
    ) -> PyResult<Self> {
        let text = received(text)?;
        let zone = self::zone(zone)?;
        py.detach(|| flexibility::Settlement::from_canonical(text, zone))
            .map(Self)
            .or_refuse()
    }

    /// The method id.
    #[getter]
    fn method(&self) -> &'static str {
        self.0.method().as_str()
    }

    /// Where the actual power was measured.
    #[getter]
    fn measured_at(&self) -> MeasurementPoint {
        MeasurementPoint(self.0.measured_at().clone())
    }

    /// The event's grid.
    #[getter]
    fn grid(&self) -> Grid {
        Grid(self.0.grid().clone())
    }

    /// Every settled ISP.
    #[getter]
    fn lines(&self) -> Vec<Line> {
        self.0
            .lines()
            .iter()
            .map(|l| Line {
                inner: *l,
                zone: self.zone().clone(),
            })
            .collect()
    }

    /// The delivered flexibility, in the orders' directions; orders in both cancel in it.
    #[getter]
    fn delivered(&self) -> Energy {
        Energy(self.0.delivered())
    }

    /// Energy delivered on orders for more consumption (or less feed-in); never negative.
    #[getter]
    fn delivered_up(&self) -> Energy {
        Energy(self.0.delivered_up())
    }

    /// Energy delivered on orders for less consumption (or more feed-in); never positive.
    #[getter]
    fn delivered_down(&self) -> Energy {
        Energy(self.0.delivered_down())
    }

    /// The ordered flexibility not delivered.
    #[getter]
    fn deficiency(&self) -> Energy {
        Energy(self.0.deficiency())
    }

    /// The digest of the baseline.
    #[getter]
    fn baseline(&self) -> Digest {
        Digest(self.0.baseline())
    }

    /// The digest of each input, by name: `baseline`, `actual`, `ordered`.
    #[getter]
    fn inputs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        d.set_item("baseline", Digest(self.0.baseline()))?;
        for (name, digest) in self.0.inputs() {
            d.set_item(*name, Digest(*digest))?;
        }
        Ok(d)
    }

    /// The `canon@1` text: what the other party receives.
    fn canonical(&self) -> String {
        self.0.canonical()
    }

    /// The SHA-256 of the canonical text.
    fn digest(&self) -> Digest {
        Digest(self.0.digest())
    }

    /// Recompute actual and ordered commitments. Absent baseline or digest evidence gives None.
    #[pyo3(signature = (*, baseline=None, expected=None))]
    fn check_inputs<'py>(
        &self,
        py: Python<'py>,
        baseline: Option<&Baseline>,
        expected: Option<Digest>,
    ) -> PyResult<Bound<'py, PyDict>> {
        let checks = py
            .detach(|| {
                self.0
                    .check_inputs(baseline.map(|b| &b.0), expected.map(|d| d.0))
            })
            .or_refuse()?;
        let d = PyDict::new(py);
        d.set_item("actual", checks.actual)?;
        d.set_item("ordered", checks.ordered)?;
        d.set_item("baseline", checks.baseline)?;
        d.set_item("receipt", checks.receipt)?;
        Ok(d)
    }

    /// The first thing this settlement and `theirs` disagree on; `None` if they agree.
    fn diff(&self, theirs: &Settlement) -> Option<Difference> {
        self.0.diff(&theirs.0).map(|d| Difference {
            inner: d,
            zone: self.zone().clone(),
        })
    }

    /// The rebound in the window right after this settlement (the ISPs of `actual`), against
    /// `baseline` computed over the order and the window together.
    #[pyo3(signature = (baseline, actual, *, measured_at))]
    fn rebound(
        &self,
        py: Python<'_>,
        baseline: &Baseline,
        actual: &PowerSeries,
        measured_at: MeasurementPoint,
    ) -> PyResult<Rebound> {
        let r = py
            .detach(|| self.0.rebound(&baseline.0, &actual.0, measured_at.0))
            .or_refuse()?;
        Ok(Rebound {
            inner: r,
            zone: actual.0.grid().zone().clone(),
        })
    }

    /// One mapping per ISP: `isp`, `start` and each value in whole watts (`baseline_w`, …).
    fn records<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let zone = self.zone();
        let rows = self
            .0
            .lines()
            .iter()
            .map(|l| {
                let d = PyDict::new(py);
                d.set_item("isp", l.isp.isp())?;
                d.set_item("start", instant(py, l.isp.window().from(), Some(zone))?)?;
                for (k, v) in line_columns(l) {
                    d.set_item(k, v)?;
                }
                Ok(d)
            })
            .collect::<PyResult<Vec<_>>>()?;
        PyList::new(py, rows)
    }

    /// A pandas DataFrame indexed by ISP start: `isp` and each value in whole watts.
    fn to_pandas<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        frame(py, self.0.grid(), &self.columns(py)?, "pandas")
    }

    /// A Polars DataFrame: `start`, `isp` and each value in whole watts.
    fn to_polars<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        frame(py, self.0.grid(), &self.columns(py)?, "polars")
    }

    fn __reduce__<'py>(slf: &Bound<'py, Self>) -> PyResult<Bound<'py, PyTuple>> {
        let py = slf.py();
        let s = slf.get();
        let read = py.get_type::<Self>().getattr("from_canonical")?;
        (read, (s.0.canonical(), zone_py(py, s.zone())?)).into_pyobject(py)
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!(
            "<Settlement {} {}, delivered {}, deficiency {}>",
            self.0.method(),
            self.0.grid(),
            self.0.delivered(),
            self.0.deficiency()
        )
    }
}

fn line_columns(l: &flexibility::Line) -> [(&'static str, i64); 6] {
    [
        ("baseline_w", l.baseline.watts()),
        ("actual_w", l.actual.watts()),
        ("ordered_w", l.ordered.watts()),
        ("deviation_w", l.deviation.watts()),
        ("delivered_w", l.delivered.watts()),
        ("deficiency_w", l.deficiency.watts()),
    ]
}

impl Settlement {
    fn columns<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let cols = PyDict::new(py);
        cols.set_item(
            "isp",
            self.0
                .lines()
                .iter()
                .map(|l| l.isp.isp())
                .collect::<Vec<_>>(),
        )?;
        for (i, name) in [
            "baseline_w",
            "actual_w",
            "ordered_w",
            "deviation_w",
            "delivered_w",
            "deficiency_w",
        ]
        .into_iter()
        .enumerate()
        {
            let values: Vec<i64> = self
                .0
                .lines()
                .iter()
                .filter_map(|l| line_columns(l).get(i).map(|c| c.1))
                .collect();
            cols.set_item(name, values)?;
        }
        Ok(cols)
    }
}

/// One settled ISP.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Line {
    inner: flexibility::Line,
    zone: TimeZone,
}

#[pymethods]
impl Line {
    /// The ISP.
    #[getter]
    fn label(&self) -> IspLabel {
        IspLabel::new(self.inner.isp, &self.zone)
    }

    /// The ISP number.
    #[getter]
    fn isp(&self) -> u32 {
        self.inner.isp.isp()
    }

    /// The baseline.
    #[getter]
    fn baseline(&self) -> Power {
        Power(self.inner.baseline)
    }

    /// The measured power.
    #[getter]
    fn actual(&self) -> Power {
        Power(self.inner.actual)
    }

    /// The ordered deviation.
    #[getter]
    fn ordered(&self) -> Deviation {
        Deviation(self.inner.ordered)
    }

    /// `actual − baseline`.
    #[getter]
    fn deviation(&self) -> Deviation {
        Deviation(self.inner.deviation)
    }

    /// The flexibility delivered, in the order's direction, never more than ordered.
    #[getter]
    fn delivered(&self) -> Deviation {
        Deviation(self.inner.delivered)
    }

    /// The ordered flexibility not delivered; never negative.
    #[getter]
    fn deficiency(&self) -> Power {
        Power(self.inner.deficiency)
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Line {}>", self.inner)
    }
}

/// The first thing two settlements disagree on.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Difference {
    inner: flexibility::Difference,
    zone: TimeZone,
}

#[pymethods]
impl Difference {
    /// `method`, `measurement_point`, `grid`, `input` or `line`.
    #[getter]
    fn kind(&self) -> &'static str {
        match &self.inner {
            flexibility::Difference::Method { .. } => "method",
            flexibility::Difference::MeasurementPoint { .. } => "measurement_point",
            flexibility::Difference::Grid => "grid",
            flexibility::Difference::Input { .. } => "input",
            _ => "line",
        }
    }

    /// The input's name (`input`) or the line's field (`line`): `baseline`, `actual`,
    /// `ordered`, `delivered` or `deficiency`.
    #[getter]
    fn field(&self) -> Option<&'static str> {
        match &self.inner {
            flexibility::Difference::Input { name, .. } => Some(name),
            flexibility::Difference::Line { field, .. } => Some(field),
            _ => None,
        }
    }

    /// The ISP (`line`).
    #[getter]
    fn label(&self) -> Option<IspLabel> {
        match &self.inner {
            flexibility::Difference::Line { isp, .. } => Some(IspLabel::new(*isp, &self.zone)),
            _ => None,
        }
    }

    /// Ours: a method id, a `MeasurementPoint`, a `Digest` or a `Power`; `None` for `grid`.
    #[getter]
    fn ours<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.side(py, true)
    }

    /// Theirs, of the same kind as `ours`.
    #[getter]
    fn theirs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        self.side(py, false)
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Difference {}>", self.inner)
    }
}

impl Difference {
    fn side<'py>(&self, py: Python<'py>, ours_side: bool) -> PyResult<Bound<'py, PyAny>> {
        use flexibility::Difference as D;
        match &self.inner {
            D::Method { ours, theirs } => (if ours_side { ours } else { theirs })
                .as_str()
                .into_bound_py_any(py),
            D::MeasurementPoint { ours, theirs } => {
                MeasurementPoint((if ours_side { ours } else { theirs }).clone())
                    .into_bound_py_any(py)
            }
            D::Input { ours, theirs, .. } => {
                Digest(*(if ours_side { ours } else { theirs })).into_bound_py_any(py)
            }
            D::Line { ours, theirs, .. } => Power(flexibility::Power::from_watts(
                *(if ours_side { ours } else { theirs }),
            ))
            .into_bound_py_any(py),
            _ => Ok(py.None().into_bound(py)),
        }
    }
}

/// The rebound after a settlement: per ISP of the window that follows it, and in total.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct Rebound {
    inner: flexibility::Rebound,
    zone: TimeZone,
}

#[pymethods]
impl Rebound {
    /// Every ISP of the window.
    #[getter]
    fn lines(&self) -> Vec<ReboundLine> {
        self.inner
            .lines()
            .iter()
            .map(|l| ReboundLine {
                inner: *l,
                zone: self.zone.clone(),
            })
            .collect()
    }

    /// The total rebound energy.
    #[getter]
    fn total(&self) -> Energy {
        Energy(self.inner.total())
    }

    /// The digest of the settlement it follows.
    #[getter]
    fn settlement(&self) -> Digest {
        Digest(self.inner.settlement())
    }

    /// The `canon@1` text.
    fn canonical(&self) -> String {
        self.inner.canonical()
    }

    /// The SHA-256 of the canonical text.
    fn digest(&self) -> Digest {
        Digest(self.inner.digest())
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!(
            "<Rebound {} ISPs, total {}>",
            self.inner.lines().len(),
            self.inner.total()
        )
    }
}

/// One ISP of a rebound.
#[pyclass(frozen, module = "flexibility")]
pub(crate) struct ReboundLine {
    inner: flexibility::ReboundLine,
    zone: TimeZone,
}

#[pymethods]
impl ReboundLine {
    /// The ISP.
    #[getter]
    fn label(&self) -> IspLabel {
        IspLabel::new(self.inner.isp, &self.zone)
    }

    /// The ISP number.
    #[getter]
    fn isp(&self) -> u32 {
        self.inner.isp.isp()
    }

    /// The baseline.
    #[getter]
    fn baseline(&self) -> Power {
        Power(self.inner.baseline)
    }

    /// The measured power.
    #[getter]
    fn actual(&self) -> Power {
        Power(self.inner.actual)
    }

    /// The deviation opposite to the order, never negative.
    #[getter]
    fn rebound(&self) -> Power {
        Power(self.inner.rebound)
    }

    fn __str__(&self) -> String {
        self.inner.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<ReboundLine {}>", self.inner)
    }
}

/// The accuracy of a set of baselines against their actuals.
#[pyclass(frozen, eq, hash, module = "flexibility.accuracy")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Accuracy(flexibility::accuracy::Accuracy);

#[pymethods]
impl Accuracy {
    /// The ISPs scored.
    #[getter]
    fn count(&self) -> u64 {
        self.0.count
    }

    /// The mean error, baseline − actual: positive means the method over-estimates.
    #[getter]
    fn bias(&self) -> Deviation {
        Deviation(self.0.bias)
    }

    /// The root mean square error, floored to the watt.
    #[getter]
    fn rmse(&self) -> Power {
        Power(self.0.rmse)
    }

    /// RMSE relative to the mean actual, in basis points; `None` if the mean actual is not
    /// positive.
    #[getter]
    fn rrmse_basis_points(&self) -> Option<u64> {
        self.0.rrmse_basis_points
    }

    fn __repr__(&self) -> String {
        format!(
            "<Accuracy {} ISPs, bias {}, RMSE {}, rRMSE {}>",
            self.0.count,
            self.0.bias,
            self.0.rmse,
            self.0
                .rrmse_basis_points
                .map_or_else(|| "n/a".to_owned(), |bp| format!("{bp} bp"))
        )
    }
}

/// Scores `(baseline, actual)` pairs of power series, each pair on one grid.
#[pyfunction]
fn score(py: Python<'_>, pairs: &Bound<'_, PyAny>) -> PyResult<Accuracy> {
    let pairs = pairs
        .try_iter()?
        .map(|pair| {
            let pair = pair?;
            let wrong = || {
                PyTypeError::new_err(format!(
                    "pairs: (PowerSeries, PowerSeries), got {}",
                    type_name(&pair)
                ))
            };
            let (b, a): (Bound<'_, PyAny>, Bound<'_, PyAny>) =
                pair.extract().map_err(|_| wrong())?;
            let b = b
                .cast::<PowerSeries>()
                .map_err(|_| wrong())?
                .get()
                .0
                .clone();
            let a = a
                .cast::<PowerSeries>()
                .map_err(|_| wrong())?
                .get()
                .0
                .clone();
            Ok((b, a))
        })
        .collect::<PyResult<Vec<_>>>()?;
    py.detach(|| flexibility::accuracy::score(pairs.iter().map(|(b, a)| (b, a))))
        .map(Accuracy)
        .or_refuse()
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Digest>()?;
    m.add_class::<MeasurementPoint>()?;
    m.add_class::<Settlement>()?;
    m.add_class::<Line>()?;
    m.add_class::<Difference>()?;
    m.add_class::<Rebound>()?;
    m.add_class::<ReboundLine>()?;
    m.add_class::<Accuracy>()?;
    m.add_function(wrap_pyfunction!(settle, m)?)?;
    m.add_function(wrap_pyfunction!(score, m)?)?;
    Ok(())
}
