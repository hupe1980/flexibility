//! Power, deviation and energy: whole watts and watt-seconds, exact, in one sign convention.

use flexibility::{Direction, IspDuration, Rounding};
use pyo3::IntoPyObjectExt;
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::PyString;

use crate::{OrRefuse, number_text, refuse, type_name, whole};

/// Power in whole watts: positive for consumption, negative for feed-in.
#[pyclass(frozen, eq, ord, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Power(pub(crate) flexibility::Power);

/// A deviation from a baseline in whole watts: positive is more consumption.
#[pyclass(frozen, eq, ord, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Deviation(pub(crate) flexibility::Deviation);

/// Energy in whole watt-seconds: positive for consumption, negative for feed-in.
#[pyclass(frozen, eq, ord, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Energy(pub(crate) flexibility::Energy);

pub(crate) fn direction(d: Direction) -> &'static str {
    match d {
        Direction::Consumption => "consumption",
        Direction::FeedIn => "feed_in",
        _ => "zero",
    }
}

/// A magnitude in watts from anything `power` reads; a negative amount is refused.
fn magnitude(obj: &Bound<'_, PyAny>) -> PyResult<u64> {
    let p = power(obj, "amount")?;
    u64::try_from(p.watts())
        .map_err(|_| crate::refused(flexibility::Error::NegativeAmount { power: p }))
}

pub(crate) fn rounding(name: &str) -> PyResult<Rounding> {
    Ok(match name {
        "exact" => Rounding::Exact,
        "half_away_from_zero" => Rounding::HalfAwayFromZero,
        "toward_zero" => Rounding::TowardZero,
        _ => {
            return Err(refuse(
                "rounding",
                format!("rounding {name:?}: one of exact, half_away_from_zero, toward_zero"),
            ));
        }
    })
}

pub(crate) fn isp_duration(minutes: u16) -> PyResult<IspDuration> {
    IspDuration::from_minutes(minutes).or_refuse()
}

/// A power from a `Power`, whole watts (`int`) or text such as `"4.2 kW"`.
pub(crate) fn power(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<flexibility::Power> {
    if let Ok(p) = obj.cast::<Power>() {
        return Ok(p.get().0);
    }
    if let Ok(s) = obj.cast::<PyString>() {
        return s.to_str()?.trim().parse().or_refuse();
    }
    if let Some(w) = whole(obj, what)? {
        return Ok(flexibility::Power::from_watts(w));
    }
    Err(PyTypeError::new_err(format!(
        "{what}: a Power, whole watts (int) or text such as '4.2 kW', got {}{}",
        type_name(obj),
        if obj.cast::<Deviation>().is_ok() {
            " (a deviation is relative to a baseline: use baseline + deviation)"
        } else {
            " (for a decimal number of kW write kw(4.2): it reads the number as written)"
        }
    )))
}

/// A deviation from a `Deviation`, whole watts (`int`) or text such as `"-3 kW"`.
pub(crate) fn deviation(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<flexibility::Deviation> {
    if let Ok(d) = obj.cast::<Deviation>() {
        return Ok(d.get().0);
    }
    if let Ok(s) = obj.cast::<PyString>() {
        return s.to_str()?.trim().parse().or_refuse();
    }
    if let Some(w) = whole(obj, what)? {
        return Ok(flexibility::Deviation::from_watts(w));
    }
    Err(PyTypeError::new_err(format!(
        "{what}: a Deviation, whole watts (int) or text such as '-3 kW', got {}",
        type_name(obj)
    )))
}

/// An energy from an `Energy` or text such as `"30 kWh"`, `"500 Wh"` or `"1800 Ws"`.
pub(crate) fn energy(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<flexibility::Energy> {
    if let Ok(e) = obj.cast::<Energy>() {
        return Ok(e.get().0);
    }
    if let Ok(s) = obj.cast::<PyString>() {
        return parse_energy(s.to_str()?.trim());
    }
    Err(PyTypeError::new_err(format!(
        "{what}: an Energy or text such as '30 kWh', got {} (an int is ambiguous: write \
         wh(500) or Energy(watt_seconds))",
        type_name(obj)
    )))
}

fn parse_energy(text: &str) -> PyResult<flexibility::Energy> {
    let units: [(&str, Option<u32>); 4] = [
        ("MWh", Some(6)),
        ("kWh", Some(3)),
        ("Wh", Some(0)),
        ("Ws", None),
    ];
    for (unit, scale) in units {
        if let Some(number) = text.strip_suffix(unit) {
            let number = number.trim_end();
            return match scale {
                Some(scale) => scaled_energy(number, scale, unit),
                None => number
                    .parse::<i64>()
                    .map(flexibility::Energy::from_watt_seconds)
                    .map_err(|_| parse_energy_error(text, "not a whole number of watt-seconds")),
            };
        }
    }
    Err(parse_energy_error(
        text,
        "write a number and a unit: 1800 Ws, 500 Wh, 30 kWh, 1.2 MWh",
    ))
}

fn scaled_energy(number: &str, scale: u32, unit: &str) -> PyResult<flexibility::Energy> {
    if number.contains('_') || number.contains(' ') || number.starts_with('+') {
        return Err(parse_energy_error(
            number,
            "write the number plainly, such as 1.5",
        ));
    }
    flexibility::__energy_literal(number, scale).ok_or_else(|| {
        parse_energy_error(
            &format!("{number} {unit}"),
            "not an exact number of whole watt-hours",
        )
    })
}

fn parse_energy_error(text: &str, reason: &str) -> PyErr {
    refuse(
        "parse_energy",
        format!("energy {}: {reason}", crate::grid::shown(text)),
    )
}

fn scaled_power(value: &Bound<'_, PyAny>, unit: &str) -> PyResult<flexibility::Power> {
    let text = number_text(value, unit)?;
    format!("{text} {unit}").parse().or_refuse()
}

fn scaled_energy_of(
    value: &Bound<'_, PyAny>,
    scale: u32,
    unit: &str,
) -> PyResult<flexibility::Energy> {
    let text = number_text(value, unit)?;
    scaled_energy(&text, scale, unit)
}

/// Whole watts, exactly: `w(500)`.
#[pyfunction]
fn w(value: &Bound<'_, PyAny>) -> PyResult<Power> {
    scaled_power(value, "W").map(Power)
}

/// Kilowatts, exactly, as written: `kw(4.2)` is 4 200 W; `kw(4.0001)` is refused.
#[pyfunction]
fn kw(value: &Bound<'_, PyAny>) -> PyResult<Power> {
    scaled_power(value, "kW").map(Power)
}

/// Megawatts, exactly, as written: `mw(1.5)` is 1 500 000 W.
#[pyfunction]
fn mw(value: &Bound<'_, PyAny>) -> PyResult<Power> {
    scaled_power(value, "MW").map(Power)
}

/// Whole watt-hours, exactly: `wh(500)`.
#[pyfunction]
fn wh(value: &Bound<'_, PyAny>) -> PyResult<Energy> {
    scaled_energy_of(value, 0, "Wh").map(Energy)
}

/// Kilowatt-hours, exactly, as written: `kwh(1.5)` is 1 500 Wh.
#[pyfunction]
fn kwh(value: &Bound<'_, PyAny>) -> PyResult<Energy> {
    scaled_energy_of(value, 3, "kWh").map(Energy)
}

/// Megawatt-hours, exactly, as written: `mwh(1.2)` is 1 200 kWh.
#[pyfunction]
fn mwh(value: &Bound<'_, PyAny>) -> PyResult<Energy> {
    scaled_energy_of(value, 6, "MWh").map(Energy)
}

fn not_implemented(py: Python<'_>) -> Bound<'_, PyAny> {
    py.NotImplemented().into_bound(py)
}

#[pymethods]
impl Power {
    #[new]
    fn new(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        power(value, "Power").map(Self)
    }

    /// 0 W.
    #[classattr]
    const ZERO: Power = Power(flexibility::Power::ZERO);

    /// Consumption of `amount`, a magnitude such as `'4.2 kW'` or whole watts: positive power.
    #[staticmethod]
    fn consumption(amount: &Bound<'_, PyAny>) -> PyResult<Self> {
        flexibility::Power::consumption(magnitude(amount)?)
            .map(Self)
            .or_refuse()
    }

    /// Feed-in of `amount`, a magnitude such as `'4.2 kW'` or whole watts: negative power.
    #[staticmethod]
    fn feed_in(amount: &Bound<'_, PyAny>) -> PyResult<Self> {
        flexibility::Power::feed_in(magnitude(amount)?)
            .map(Self)
            .or_refuse()
    }

    /// The average power of `energy` over one ISP of `isp_minutes`, rounded as named.
    #[staticmethod]
    #[pyo3(signature = (energy, *, isp_minutes, rounding))]
    fn average(energy: &Bound<'_, PyAny>, isp_minutes: u16, rounding: &str) -> PyResult<Self> {
        flexibility::Power::average(
            self::energy(energy, "energy")?,
            isp_duration(isp_minutes)?,
            self::rounding(rounding)?,
        )
        .map(Self)
        .or_refuse()
    }

    /// Whole watts.
    #[getter]
    fn watts(&self) -> i64 {
        self.0.watts()
    }

    /// `consumption`, `feed_in` or `zero`.
    #[getter]
    fn direction(&self) -> &'static str {
        direction(self.0.direction())
    }

    /// The magnitude in watts, never negative.
    #[getter]
    fn magnitude(&self) -> u64 {
        self.0.magnitude()
    }

    /// The deviation of this power from `baseline`: `self − baseline`.
    fn deviation_from(&self, baseline: &Bound<'_, PyAny>) -> PyResult<Deviation> {
        self.0
            .deviation_from(power(baseline, "baseline")?)
            .map(Deviation)
            .or_refuse()
    }

    /// The energy of this power held for one ISP of `isp_minutes`.
    #[pyo3(signature = (*, isp_minutes))]
    fn energy(&self, isp_minutes: u16) -> PyResult<Energy> {
        self.0
            .energy(isp_duration(isp_minutes)?)
            .map(Energy)
            .or_refuse()
    }

    fn __add__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = other.py();
        if let Ok(p) = other.cast::<Power>() {
            return Power(self.0.checked_add(p.get().0).or_refuse()?).into_bound_py_any(py);
        }
        if let Ok(d) = other.cast::<Deviation>() {
            return Power(self.0.checked_add_deviation(d.get().0).or_refuse()?)
                .into_bound_py_any(py);
        }
        Ok(not_implemented(py))
    }

    fn __radd__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        self.__add__(other)
    }

    fn __sub__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = other.py();
        if let Ok(p) = other.cast::<Power>() {
            return Power(self.0.checked_sub(p.get().0).or_refuse()?).into_bound_py_any(py);
        }
        if let Ok(d) = other.cast::<Deviation>() {
            let negated = d.get().0.checked_neg().or_refuse()?;
            return Power(self.0.checked_add_deviation(negated).or_refuse()?).into_bound_py_any(py);
        }
        Ok(not_implemented(py))
    }

    fn __neg__(&self) -> PyResult<Self> {
        self.0.checked_neg().map(Self).or_refuse()
    }

    fn __abs__(&self) -> PyResult<Self> {
        let m = i64::try_from(self.0.magnitude())
            .map_err(|_| refuse("overflow", format!("power overflow: |{}|", self.0)))?;
        Ok(Self(flexibility::Power::from_watts(m)))
    }

    fn __bool__(&self) -> bool {
        self.0 != flexibility::Power::ZERO
    }

    fn __int__(&self) -> i64 {
        self.0.watts()
    }

    fn __getnewargs__(&self) -> (i64,) {
        (self.0.watts(),)
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("Power('{}')", self.0)
    }

    fn __format__(&self, spec: &str) -> PyResult<String> {
        match spec {
            "" => Ok(self.0.to_string()),
            "#" => Ok(format!("{:#}", self.0)),
            _ => Err(PyTypeError::new_err(format!(
                "Power format {spec:?}: '' (4.2 kW) or '#' (4200 W)"
            ))),
        }
    }
}

#[pymethods]
impl Deviation {
    #[new]
    fn new(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        deviation(value, "Deviation").map(Self)
    }

    /// +0 W.
    #[classattr]
    const ZERO: Deviation = Deviation(flexibility::Deviation::ZERO);

    /// Whole watts.
    #[getter]
    fn watts(&self) -> i64 {
        self.0.watts()
    }

    /// `consumption` (up), `feed_in` (down) or `zero`.
    #[getter]
    fn direction(&self) -> &'static str {
        direction(self.0.direction())
    }

    /// The magnitude in watts, never negative.
    #[getter]
    fn magnitude(&self) -> u64 {
        self.0.magnitude()
    }

    fn __add__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = other.py();
        if let Ok(d) = other.cast::<Deviation>() {
            return Deviation(self.0.checked_add(d.get().0).or_refuse()?).into_bound_py_any(py);
        }
        Ok(not_implemented(py))
    }

    fn __radd__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = other.py();
        if let Ok(p) = other.cast::<Power>() {
            return Power(p.get().0.checked_add_deviation(self.0).or_refuse()?)
                .into_bound_py_any(py);
        }
        self.__add__(other)
    }

    fn __sub__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = other.py();
        if let Ok(d) = other.cast::<Deviation>() {
            return Deviation(self.0.checked_sub(d.get().0).or_refuse()?).into_bound_py_any(py);
        }
        Ok(not_implemented(py))
    }

    fn __neg__(&self) -> PyResult<Self> {
        self.0.checked_neg().map(Self).or_refuse()
    }

    fn __abs__(&self) -> PyResult<Self> {
        let m = i64::try_from(self.0.magnitude())
            .map_err(|_| refuse("overflow", format!("deviation overflow: |{}|", self.0)))?;
        Ok(Self(flexibility::Deviation::from_watts(m)))
    }

    fn __bool__(&self) -> bool {
        self.0 != flexibility::Deviation::ZERO
    }

    fn __int__(&self) -> i64 {
        self.0.watts()
    }

    fn __getnewargs__(&self) -> (i64,) {
        (self.0.watts(),)
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("Deviation('{}')", self.0)
    }
}

#[pymethods]
impl Energy {
    /// `Energy(1_800_000)` is 1 800 000 watt-seconds (500 Wh); `Energy("30 kWh")` reads text.
    #[new]
    fn new(value: &Bound<'_, PyAny>) -> PyResult<Self> {
        if let Some(ws) = whole(value, "Energy")? {
            return Ok(Self(flexibility::Energy::from_watt_seconds(ws)));
        }
        energy(value, "Energy").map(Self)
    }

    /// 0 Wh.
    #[classattr]
    const ZERO: Energy = Energy(flexibility::Energy::ZERO);

    /// Whole watt-seconds.
    #[getter]
    fn watt_seconds(&self) -> i64 {
        self.0.watt_seconds()
    }

    fn __add__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = other.py();
        if let Ok(e) = other.cast::<Energy>() {
            return Energy(self.0.checked_add(e.get().0).or_refuse()?).into_bound_py_any(py);
        }
        Ok(not_implemented(py))
    }

    fn __sub__<'py>(&self, other: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let py = other.py();
        if let Ok(e) = other.cast::<Energy>() {
            return Energy(self.0.checked_sub(e.get().0).or_refuse()?).into_bound_py_any(py);
        }
        Ok(not_implemented(py))
    }

    fn __neg__(&self) -> PyResult<Self> {
        flexibility::Energy::ZERO
            .checked_sub(self.0)
            .map(Self)
            .or_refuse()
    }

    fn __bool__(&self) -> bool {
        self.0 != flexibility::Energy::ZERO
    }

    fn __int__(&self) -> i64 {
        self.0.watt_seconds()
    }

    fn __getnewargs__(&self) -> (i64,) {
        (self.0.watt_seconds(),)
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("Energy('{}')", self.0)
    }
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Power>()?;
    m.add_class::<Deviation>()?;
    m.add_class::<Energy>()?;
    m.add_function(wrap_pyfunction!(w, m)?)?;
    m.add_function(wrap_pyfunction!(kw, m)?)?;
    m.add_function(wrap_pyfunction!(mw, m)?)?;
    m.add_function(wrap_pyfunction!(wh, m)?)?;
    m.add_function(wrap_pyfunction!(kwh, m)?)?;
    m.add_function(wrap_pyfunction!(mwh, m)?)?;
    Ok(())
}
