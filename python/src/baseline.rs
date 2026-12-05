//! Baselines: `dprognosis@1`, `schedule@1`, `mbma@1`, `xofy@1`, with every parameter named, and
//! the method cards.

use flexibility::baseline::{self, Applied, Derivation as D, MethodId};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::PyDict;

use crate::grid::{Grid, PowerSeries, Window, date_py};
use crate::settle::Digest;
use crate::shape::{Provenance, Schedule};
use crate::values::{Deviation, power};
use crate::{OrRefuse, type_name};

pub(crate) fn method_id(name: &str) -> PyResult<MethodId> {
    name.parse().or_refuse()
}

/// A baseline over the event's ISPs, with what it was computed from.
#[pyclass(frozen, eq, from_py_object, module = "flexibility.baseline")]
#[derive(Clone, PartialEq)]
pub(crate) struct Baseline(pub(crate) flexibility::Baseline);

#[pymethods]
impl Baseline {
    /// The method id, such as `mbma@1`.
    #[getter]
    fn method(&self) -> &'static str {
        self.0.method().as_str()
    }

    /// The baseline per ISP of the event.
    #[getter]
    fn series(&self) -> PowerSeries {
        PowerSeries(self.0.series().clone())
    }

    /// The event's grid.
    #[getter]
    fn grid(&self) -> Grid {
        Grid(self.0.series().grid().clone())
    }

    /// What it was computed from.
    #[getter]
    fn derivation(&self) -> Derivation {
        Derivation(self.0.derivation().clone())
    }

    /// The digest of each input, by name.
    #[getter]
    fn inputs<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (name, digest) in self.0.inputs() {
            d.set_item(*name, Digest(*digest))?;
        }
        Ok(d)
    }

    /// The `canon@1` text.
    fn canonical(&self) -> String {
        self.0.canonical()
    }

    /// The SHA-256 of the canonical text.
    fn digest(&self) -> Digest {
        Digest(self.0.digest())
    }

    fn __repr__(&self) -> String {
        format!("<Baseline {} {}>", self.0.method(), self.0.series().grid())
    }
}

/// What a baseline was computed from.
#[pyclass(frozen, module = "flexibility.baseline")]
pub(crate) struct Derivation(D);

#[pymethods]
impl Derivation {
    /// `declared` (dprognosis@1, schedule@1), `mbma` or `xofy`.
    #[getter]
    fn kind(&self) -> &'static str {
        match &self.0 {
            D::Declared { .. } => "declared",
            D::Mbma { .. } => "mbma",
            _ => "xofy",
        }
    }

    /// Who declared the schedule (`declared`).
    #[getter]
    fn provenance(&self) -> Option<Provenance> {
        match &self.0 {
            D::Declared { provenance } => Some(Provenance(provenance.clone())),
            _ => None,
        }
    }

    /// The ISP numbers averaged (`mbma`).
    #[getter]
    fn isps<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        match &self.0 {
            D::Mbma { isps } => py
                .import("builtins")?
                .getattr("range")?
                .call1((*isps.start(), u64::from(*isps.end()) + 1))
                .map(Some),
            _ => Ok(None),
        }
    }

    /// The days averaged, highest first (`xofy`).
    #[getter]
    fn days<'py>(&self, py: Python<'py>) -> PyResult<Vec<Bound<'py, PyAny>>> {
        match &self.0 {
            D::XofY { days, .. } => days.iter().map(|d| date_py(py, *d)).collect(),
            _ => Ok(Vec::new()),
        }
    }

    /// The additive shift applied (`xofy` with an additive adjustment).
    #[getter]
    fn shift(&self) -> Option<Deviation> {
        match &self.0 {
            D::XofY {
                adjustment: Some(Applied::Additive(d)),
                ..
            } => Some(Deviation(*d)),
            _ => None,
        }
    }

    /// The factor applied, exact (`xofy` with a ratio adjustment).
    #[getter]
    fn ratio<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyAny>>> {
        match &self.0 {
            D::XofY {
                adjustment:
                    Some(Applied::Ratio {
                        numerator,
                        denominator,
                    }),
                ..
            } => py
                .import("fractions")?
                .getattr("Fraction")?
                .call1((*numerator, *denominator))
                .map(Some),
            _ => Ok(None),
        }
    }

    fn __repr__(&self) -> String {
        format!("<Derivation {}>", self.kind())
    }
}

/// The same-day adjustment of `xofy@1`: `none()` is a choice, not a default.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility.baseline")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Adjustment(baseline::Adjustment);

#[pymethods]
impl Adjustment {
    /// No adjustment.
    #[staticmethod]
    fn none() -> Self {
        Self(baseline::Adjustment::None)
    }

    /// Shift by the mean difference over `window` ISPs ending `gap` ISPs before the event,
    /// within ±`cap` (`None` for no cap).
    #[staticmethod]
    #[pyo3(signature = (*, window, gap, cap))]
    fn additive(window: u32, gap: u32, cap: Option<&Bound<'_, PyAny>>) -> PyResult<Self> {
        let cap = cap
            .filter(|c| !c.is_none())
            .map(|c| power(c, "cap"))
            .transpose()?;
        Ok(Self(baseline::Adjustment::Additive { window, gap, cap }))
    }

    /// Scale by Σ actual / Σ baseline over `window` ISPs ending `gap` ISPs before the event,
    /// within 1 ± `cap_percent` %.
    #[staticmethod]
    #[pyo3(signature = (*, window, gap, cap_percent))]
    fn ratio(window: u32, gap: u32, cap_percent: u32) -> Self {
        Self(baseline::Adjustment::Ratio {
            window,
            gap,
            cap_percent,
        })
    }

    fn __repr__(&self) -> String {
        match self.0 {
            baseline::Adjustment::Additive { window, gap, cap } => format!(
                "Adjustment.additive(window={window}, gap={gap}, cap={})",
                cap.map_or_else(|| "None".to_owned(), |c| format!("'{c}'"))
            ),
            baseline::Adjustment::Ratio {
                window,
                gap,
                cap_percent,
            } => {
                format!("Adjustment.ratio(window={window}, gap={gap}, cap_percent={cap_percent})")
            }
            _ => "Adjustment.none()".to_owned(),
        }
    }
}

/// What a method does, in words.
#[pyclass(frozen, module = "flexibility.baseline")]
pub(crate) struct MethodCard(&'static baseline::MethodCard);

#[pymethods]
impl MethodCard {
    /// The id, such as `mbma@1`.
    #[getter]
    fn id(&self) -> &'static str {
        self.0.id.as_str()
    }

    /// One sentence.
    #[getter]
    fn summary(&self) -> &'static str {
        self.0.summary
    }

    /// The computation.
    #[getter]
    fn formula(&self) -> &'static str {
        self.0.formula
    }

    /// Each parameter and its meaning; none has a default.
    #[getter]
    fn parameters<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (k, v) in self.0.parameters {
            d.set_item(*k, *v)?;
        }
        Ok(d)
    }

    /// Where it divides and how it rounds.
    #[getter]
    fn rounding(&self) -> &'static str {
        self.0.rounding
    }

    /// What it suits, and what it does not.
    #[getter]
    fn fits(&self) -> &'static str {
        self.0.fits
    }

    /// Known ways to inflate it, and what closes each.
    #[getter]
    fn gaming<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyDict>> {
        let d = PyDict::new(py);
        for (k, v) in self.0.gaming {
            d.set_item(*k, *v)?;
        }
        Ok(d)
    }

    fn __str__(&self) -> String {
        let mut out = format!(
            "{}: {}\n  formula: {}\n",
            self.id(),
            self.0.summary,
            self.0.formula
        );
        for (k, v) in self.0.parameters {
            out.push_str(&format!("  {k}: {v}\n"));
        }
        out.push_str(&format!(
            "  rounding: {}\n  fits: {}",
            self.0.rounding, self.0.fits
        ));
        out
    }

    fn __repr__(&self) -> String {
        format!("<MethodCard {}>", self.id())
    }
}

/// Every method's card.
#[pyfunction]
fn cards() -> Vec<MethodCard> {
    baseline::cards().iter().map(MethodCard).collect()
}

/// The card of `method`, such as `mbma@1`.
#[pyfunction]
fn card(method: &str) -> PyResult<MethodCard> {
    Ok(MethodCard(method_id(method)?.card()))
}

/// `dprognosis@1`: the aggregator's D-Prognosis is the baseline, as sent.
#[pyfunction]
fn dprognosis(prognosis: &Schedule, event: Window) -> PyResult<Baseline> {
    baseline::dprognosis(&prognosis.0, event.0)
        .map(Baseline)
        .or_refuse()
}

/// `schedule@1`: a declared schedule is the baseline.
#[pyfunction]
fn schedule(declared: &Schedule, event: Window) -> PyResult<Baseline> {
    baseline::schedule(&declared.0, event.0)
        .map(Baseline)
        .or_refuse()
}

/// `mbma@1`: the mean of the `n` ISPs that end `gap` ISPs before the event.
#[pyfunction]
#[pyo3(signature = (measured, event, *, n, gap))]
fn mbma(
    py: Python<'_>,
    measured: &PowerSeries,
    event: Window,
    n: u32,
    gap: u32,
) -> PyResult<Baseline> {
    py.detach(|| baseline::mbma(&measured.0, event.0, baseline::Mbma { n, gap }))
        .map(Baseline)
        .or_refuse()
}

/// `xofy@1`: the mean of the `x` highest of `y` comparable days, adjusted as named.
#[pyfunction]
#[pyo3(signature = (day, event, history, same_day, *, x, y, adjustment))]
#[allow(clippy::too_many_arguments)]
fn xofy(
    py: Python<'_>,
    day: Grid,
    event: Window,
    history: &Bound<'_, PyAny>,
    same_day: Option<PowerSeries>,
    x: u32,
    y: u32,
    adjustment: Adjustment,
) -> PyResult<Baseline> {
    let history = history
        .try_iter()?
        .map(|h| {
            let h = h?;
            h.cast::<PowerSeries>()
                .map(|s| s.get().0.clone())
                .map_err(|_| {
                    PyTypeError::new_err(format!("history: PowerSeries, got {}", type_name(&h)))
                })
        })
        .collect::<PyResult<Vec<_>>>()?;
    let params = baseline::XofY {
        x,
        y,
        adjustment: adjustment.0,
    };
    py.detach(|| {
        baseline::xofy(
            &day.0,
            event.0,
            &history,
            same_day.as_ref().map(|s| &s.0),
            params,
        )
    })
    .map(Baseline)
    .or_refuse()
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Baseline>()?;
    m.add_class::<Derivation>()?;
    m.add_class::<Adjustment>()?;
    m.add_class::<MethodCard>()?;
    m.add(
        "METHODS",
        MethodId::ALL.iter().map(|m| m.as_str()).collect::<Vec<_>>(),
    )?;
    m.add_function(wrap_pyfunction!(cards, m)?)?;
    m.add_function(wrap_pyfunction!(card, m)?)?;
    m.add_function(wrap_pyfunction!(dprognosis, m)?)?;
    m.add_function(wrap_pyfunction!(schedule, m)?)?;
    m.add_function(wrap_pyfunction!(mbma, m)?)?;
    m.add_function(wrap_pyfunction!(xofy, m)?)?;
    Ok(())
}
