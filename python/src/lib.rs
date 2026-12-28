//! The Python package `flexibility`: the crate's limits, envelopes, baselines, settlements and
//! receipts as typed Python objects. Power, deviation and energy are exact integers of watts and
//! watt-seconds; instants are aware `datetime`s; every refusal is `flexibility.Error`, a
//! `ValueError` with the crate's message, a `kind` and the crate's `hint`. The typed package
//! around this module is `python/flexibility`.

use pyo3::create_exception;
use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyBool, PyFloat, PyString, PyType};

mod baseline;
mod convert;
mod grid;
mod settle;
mod shape;
mod storage;
mod uftp;
mod values;

create_exception!(
    flexibility,
    Error,
    PyValueError,
    "A refusal: the message names the values involved; `kind` names the rule and `hint` the \
     remedy, where the crate knows one."
);

/// The snake-case name of an error's variant: what `Error.kind` holds.
fn kind(e: &flexibility::Error) -> &'static str {
    use flexibility::Error as E;
    match e {
        E::Overflow { .. } => "overflow",
        E::PowerOutOfRange { .. } => "power_out_of_range",
        E::NegativeAmount { .. } => "negative_amount",
        E::ParsePower { .. } => "parse_power",
        E::Inexact { .. } => "inexact",
        E::IspDuration { .. } => "isp_duration",
        E::GridSize { .. } => "grid_size",
        E::TimeRange { .. } => "time_range",
        E::Day { .. } => "day",
        E::LocalTime { .. } => "local_time",
        E::GridMismatch { .. } => "grid_mismatch",
        E::SeriesLength { .. } => "series_length",
        E::InvertedBounds { .. } => "inverted_bounds",
        E::DeviceId { .. } => "device_id",
        E::Receipt { .. } => "receipt",
        E::InvertedLevel { .. } => "inverted_level",
        E::EmptyLevel { .. } => "empty_level",
        E::InitialLevel { .. } => "initial_level",
        E::NotABoundary { .. } => "not_a_boundary",
        E::InvertedBand { .. } => "inverted_band",
        E::Mismatch { .. } => "mismatch",
        E::Unrepresentable { .. } => "unrepresentable",
        E::EmptyWindow { .. } => "empty_window",
        E::EmptyRange { .. } => "empty_range",
        E::GuaranteeBreached(_) => "guarantee_breached",
        E::Method { .. } => "method",
        E::NoData { .. } => "no_data",
        E::ParseDigest { .. } => "parse_digest",
        E::ParseMethod { .. } => "parse_method",
        E::IspRange { .. } => "isp_range",
        _ => "other",
    }
}

/// The crate's error as `flexibility.Error`, with `kind`, `hint` and, for a receipt, `path`.
pub(crate) fn refused(e: flexibility::Error) -> PyErr {
    Python::attach(|py| {
        let err = Error::new_err(e.to_string());
        let annotate = || -> PyResult<()> {
            let v = err.value(py);
            v.setattr("kind", kind(&e))?;
            v.setattr("hint", e.hint())?;
            if let flexibility::Error::Receipt { path, .. } = &e {
                v.setattr("path", path.as_str())?;
            }
            Ok(())
        };
        match annotate() {
            Ok(()) => err,
            Err(other) => other,
        }
    })
}

/// The remedy for a refusal of the bindings' own, by kind.
fn hint(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "day" => "write the date as YYYY-MM-DD, or pass a datetime.date",
        "local_time" => "write the time as HH:MM[:SS], or pass a datetime.time without tzinfo",
        "time_range" => "keep instants between the years -9999 and 9999",
        "zone" => "name an IANA zone such as Europe/Berlin, or pass a ZoneInfo or a fixed timezone",
        "rounding" => "name one: exact, half_away_from_zero or toward_zero",
        "disposition" => "name one: requested, available or unstated",
        "sign" => "name the contract's reading: magnitude or as_ordered",
        "quantity" => "use an S2 CommodityQuantity name such as ELECTRIC.POWER.L1",
        "json" => {
            "pass the document as JSON text, UTF-8 bytes or a mapping, as the protocol defines it"
        }
        "uftp" => {
            "pass one UFTP 3.1 message's XML as received; open a SignedMessage with the uftp crate first"
        }
        "provenance" => "give a non-empty issuer and reference without control characters",
        "parse_energy" => "write a number and a unit: 500 Wh, 30 kWh, 1.5 MWh",
        "overflow" => "keep values within ±9.2 EW (i64 watts)",
        "receipt" => {
            "pass the text exactly as received; a re-encoded or edited copy has another digest"
        }
        _ => return None,
    })
}

/// A refusal of the bindings' own: a value the crate never sees.
pub(crate) fn refuse(kind: &'static str, message: impl Into<String>) -> PyErr {
    let message = message.into();
    Python::attach(|py| {
        let err = Error::new_err(message);
        let annotate = || -> PyResult<()> {
            let v = err.value(py);
            v.setattr("kind", kind)?;
            v.setattr("hint", hint(kind))?;
            Ok(())
        };
        match annotate() {
            Ok(()) => err,
            Err(other) => other,
        }
    })
}

/// `crate::Result` into `PyResult`.
pub(crate) trait OrRefuse<T> {
    fn or_refuse(self) -> PyResult<T>;
}

impl<T> OrRefuse<T> for Result<T, flexibility::Error> {
    fn or_refuse(self) -> PyResult<T> {
        self.map_err(refused)
    }
}

/// Received text for a message: control characters escaped, the rest as it came.
pub(crate) fn plain(text: &str) -> String {
    text.chars()
        .flat_map(|c| {
            let escaped: Vec<char> = if c.is_control() {
                c.escape_default().collect()
            } else {
                vec![c]
            };
            escaped
        })
        .collect()
}

static DECIMAL: PyOnceLock<Py<PyType>> = PyOnceLock::new();

/// The name of `obj`'s type, for a message.
pub(crate) fn type_name(obj: &Bound<'_, PyAny>) -> String {
    obj.get_type()
        .name()
        .map_or_else(|_| "?".into(), |n| n.to_string())
}

pub(crate) fn is_decimal(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    obj.is_instance(DECIMAL.import(obj.py(), "decimal", "Decimal")?)
}

/// A whole number from a Python `int` (or anything with `__index__`, such as a numpy integer);
/// never a `bool`, a `float` or a `Decimal`.
pub(crate) fn whole(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Option<i64>> {
    if obj.is_instance_of::<PyBool>()
        || obj.is_instance_of::<PyFloat>()
        || obj.is_instance_of::<PyString>()
        || is_decimal(obj)?
    {
        return Ok(None);
    }
    if obj.hasattr("__index__")? {
        return obj.extract::<i64>().map(Some).map_err(|_| {
            refuse(
                "overflow",
                format!(
                    "{what}: {} is outside the range of i64",
                    obj.str().map_or_else(|_| "?".into(), |s| s.to_string())
                ),
            )
        });
    }
    Ok(None)
}

/// The text of a number as written: an `int`, a `Decimal` in positional notation, a `float`
/// through its shortest representation (what `repr` prints, so `4.2` is 4.2), or a string.
pub(crate) fn number_text(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<String> {
    if obj.is_instance_of::<PyBool>() {
        return Err(PyTypeError::new_err(format!("{what}: a number, got bool")));
    }
    if let Ok(s) = obj.cast::<PyString>() {
        return Ok(s.to_str()?.trim().to_owned());
    }
    if obj.is_instance_of::<PyFloat>() {
        // The shortest text that reads back as this float: what was written. `nan` and `inf`
        // are refused by the parser like any other text that is not a number.
        return Ok(obj.repr()?.to_str()?.to_owned());
    }
    if is_decimal(obj)? {
        // Positional notation writes every zero of the exponent: 1e999999999 is a gigabyte.
        // No quantity here has 64 digits. A NaN or an infinity has no number as its exponent.
        let exponent = obj.call_method0("as_tuple")?.getattr("exponent")?;
        if exponent
            .extract::<i64>()
            .is_ok_and(|e| !(-64..=64).contains(&e))
        {
            return Err(refuse(
                "overflow",
                format!("{what}: a Decimal with exponent {exponent} is out of range"),
            ));
        }
        return obj.call_method1("__format__", ("f",))?.extract();
    }
    if let Some(n) = whole(obj, what)? {
        return Ok(n.to_string());
    }
    Err(PyTypeError::new_err(format!(
        "{what}: a number (int, Decimal, float or str), got {}",
        type_name(obj)
    )))
}

/// Grid flexibility as exact, replayable arithmetic.
#[pymodule(gil_used = false)]
#[pyo3(name = "_native")]
fn python_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    let error = py.get_type::<Error>();
    error.setattr("kind", "other")?;
    error.setattr("hint", py.None())?;
    error.setattr("path", py.None())?;
    m.add("Error", error)?;
    values::register(m)?;
    grid::register(m)?;
    shape::register(m)?;
    storage::register(m)?;
    baseline::register(m)?;
    settle::register(m)?;
    convert::register(m)?;
    uftp::register(m)?;
    Ok(())
}
