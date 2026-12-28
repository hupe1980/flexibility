//! UFTP 3.1 messages as plain XML, read by `uftp`'s own decoder with its limits, schema and
//! rules, and no signature: the caller vouches for the source (an archive, a verified
//! upstream). A FlexRequest as a deviation envelope, a FlexOffer option as an offer, a FlexOrder
//! as the ordered deviation, and the check and comparison of a FlexSettlement's items.

use flexibility::uftp::{self as fu, FlexSign, Kind, wire};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict, PyString};

use crate::grid::{DeviationSeries, Grid};
use crate::settle::Settlement;
use crate::shape::DeviationEnvelope;
use crate::values::{Deviation, Power, rounding};
use crate::{OrRefuse, plain, refuse, type_name};

/// The bytes of `obj`: XML as `str` (encoded UTF-8) or `bytes` as received.
fn xml(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Vec<u8>> {
    if let Ok(s) = obj.cast::<PyString>() {
        return Ok(s.to_str()?.as_bytes().to_vec());
    }
    if let Ok(b) = obj.cast::<PyBytes>() {
        return Ok(b.as_bytes().to_vec());
    }
    Err(PyTypeError::new_err(format!(
        "{what}: UFTP XML as str or bytes, got {}",
        type_name(obj)
    )))
}

/// The message of type `T` in `obj`, decoded without the GIL. A FlexSettlement without a
/// ContractSettlement is read (UFTP spec note SS-02): only its order items are used here.
fn message<T>(py: Python<'_>, obj: &Bound<'_, PyAny>, what: &str) -> PyResult<T>
where
    T: TryFrom<wire::Message, Error = wire::UnexpectedMessage> + Send,
{
    let bytes = xml(obj, what)?;
    let mut options = wire::DecodeOptions::default();
    options.allow_empty_contract_settlement = true;
    py.detach(|| {
        wire::Message::decode_unverified(&bytes, options)
            .map_err(|e| plain(&e.to_string()))
            .and_then(|m| T::try_from(m).map_err(|e| plain(&e.to_string())))
    })
    .map_err(|reason| refuse("uftp", format!("{what}: {reason}")))
}

fn twice(what: &str, name: Option<&str>) -> PyErr {
    let name = name.map_or_else(|| "without a reference".into(), crate::grid::shown);
    refuse("uftp", format!("two {what} {name}"))
}

/// The one of `items` named `name`, `None` if there is none. Two are refused: reading either
/// would hide the other.
fn only<'a, T>(
    items: &'a [T],
    what: &str,
    name: Option<&str>,
    named: impl Fn(&T) -> Option<&str>,
) -> PyResult<Option<&'a T>> {
    let mut found = items.iter().filter(|i| named(i) == name);
    let first = found.next();
    if found.next().is_some() {
        return Err(twice(what, name));
    }
    Ok(first)
}

fn sign(name: &str) -> PyResult<FlexSign> {
    match name {
        "magnitude" => Ok(FlexSign::Magnitude),
        "as_ordered" => Ok(FlexSign::AsOrdered),
        _ => Err(refuse(
            "sign",
            format!(
                "sign {}: `magnitude` (UFTP § 2.6.2's table) or `as_ordered` (the sign of OrderedFlexPower); the contract says which",
                crate::grid::shown(name)
            ),
        )),
    }
}

/// A received settlement value the rule does not give, or an ISP on one side only.
#[pyclass(frozen, eq, hash, module = "flexibility.uftp")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Discrepancy(fu::Discrepancy);

#[pymethods]
impl Discrepancy {
    /// The ISP, numbered per day as UFTP numbers it.
    #[getter]
    fn isp(&self) -> u32 {
        self.0.isp
    }

    /// `field` (a value differs), `duplicate` (an ISP addressed twice), `missing_in_message`
    /// or `missing_in_ours`.
    #[getter]
    fn kind(&self) -> &'static str {
        match self.0.kind {
            Kind::Field { .. } => "field",
            Kind::Duplicate => "duplicate",
            Kind::MissingInMessage => "missing_in_message",
            Kind::MissingInOurs => "missing_in_ours",
            _ => "other",
        }
    }

    /// The UFTP attribute that differs, such as `PowerDeficiency` (`field`).
    #[getter]
    fn field(&self) -> Option<&'static str> {
        match self.0.kind {
            Kind::Field { field, .. } => Some(field),
            _ => None,
        }
    }

    /// The value the message sent (`field`).
    #[getter]
    fn sent(&self) -> Option<Power> {
        match self.0.kind {
            Kind::Field { sent, .. } => Some(Power(flexibility::Power::from_watts(sent))),
            _ => None,
        }
    }

    /// The value the rule, or our settlement, gives (`field`).
    #[getter]
    fn expected(&self) -> Option<Power> {
        match self.0.kind {
            Kind::Field { expected, .. } => Some(Power(flexibility::Power::from_watts(expected))),
            _ => None,
        }
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Discrepancy {}>", self.0)
    }
}

/// A FlexRequest as bounds on the deviation per ISP of its day, with each ISP's disposition;
/// the provenance is the sender's domain, the message id and its timestamp.
#[pyfunction]
#[pyo3(name = "uftp_request")]
fn request(py: Python<'_>, message: &Bound<'_, PyAny>) -> PyResult<DeviationEnvelope> {
    let r: wire::FlexRequest = self::message(py, message, "FlexRequest")?;
    fu::request(&r).map(DeviationEnvelope).or_refuse()
}

/// Option `option` of a FlexOffer as `(grid, deviations)`: one deviation per ISP from the
/// first to the last the option names, `None` where it offers nothing. Check it against a
/// request with `request.check(deviations, grid=grid)`.
#[pyfunction]
#[pyo3(name = "uftp_offer", signature = (message, *, option))]
fn offer(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    option: &str,
) -> PyResult<(Grid, Vec<Option<Deviation>>)> {
    let o: wire::FlexOffer = self::message(py, message, "FlexOffer")?;
    let chosen = only(&o.options, "options", Some(option), |x| {
        Some(x.option_reference.as_str())
    })?
    .ok_or_else(|| {
        let known: Vec<&str> = o
            .options
            .iter()
            .map(|x| x.option_reference.as_str())
            .collect();
        refuse(
            "uftp",
            format!(
                "FlexOffer has no option {}; it has {}",
                crate::grid::shown(option),
                plain(&known.join(", "))
            ),
        )
    })?;
    let profile = fu::profile(&o.header, &chosen.isps).or_refuse()?;
    let values = profile.values().iter().map(|d| d.map(Deviation)).collect();
    Ok((Grid(profile.grid().clone()), values))
}

/// The deviation a FlexOrder orders per ISP: its power × ActivationFactor, rounded as named.
#[pyfunction]
#[pyo3(name = "uftp_ordered", signature = (message, *, rounding))]
fn ordered(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    rounding: &str,
) -> PyResult<DeviationSeries> {
    let o: wire::FlexOrder = self::message(py, message, "FlexOrder")?;
    fu::ordered(&o, self::rounding(rounding)?)
        .map(DeviationSeries)
        .or_refuse()
}

/// Checks every FlexOrderSettlement item of a FlexSettlement on its own: DeliveredFlexPower and
/// PowerDeficiency against what the settlement rule gives from the item's BaselinePower,
/// OrderedFlexPower and ActualPower. The discrepancies by OrderReference; an empty list where
/// an item is right. Two items with one OrderReference are refused.
#[pyfunction]
#[pyo3(name = "uftp_check", signature = (message, *, sign))]
fn check<'py>(
    py: Python<'py>,
    message: &Bound<'py, PyAny>,
    sign: &str,
) -> PyResult<Bound<'py, PyDict>> {
    let s: wire::FlexSettlement = self::message(py, message, "FlexSettlement")?;
    let sign = self::sign(sign)?;
    let out = PyDict::new(py);
    for item in &s.order_settlements {
        let order = item.order_reference.as_deref();
        if out.contains(order)? {
            return Err(twice("items for order", order));
        }
        let found = fu::check(item, sign).or_refuse()?;
        out.set_item(
            order,
            found.into_iter().map(Discrepancy).collect::<Vec<_>>(),
        )?;
    }
    Ok(out)
}

/// Compares the item for OrderReference `order` in a FlexSettlement with our settlement of
/// that order, ISP by ISP: every field that differs, and ISPs on one side only.
#[pyfunction]
#[pyo3(name = "uftp_compare", signature = (message, ours, *, order, sign))]
fn compare(
    py: Python<'_>,
    message: &Bound<'_, PyAny>,
    ours: &Settlement,
    order: &str,
    sign: &str,
) -> PyResult<Vec<Discrepancy>> {
    let s: wire::FlexSettlement = self::message(py, message, "FlexSettlement")?;
    let item = only(&s.order_settlements, "items for order", Some(order), |i| {
        i.order_reference.as_deref()
    })?
    .ok_or_else(|| {
        refuse(
            "uftp",
            format!(
                "FlexSettlement has no item for order {}",
                crate::grid::shown(order)
            ),
        )
    })?;
    let found = fu::compare(item, &ours.0, self::sign(sign)?).or_refuse()?;
    Ok(found.into_iter().map(Discrepancy).collect())
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Discrepancy>()?;
    m.add_function(wrap_pyfunction!(request, m)?)?;
    m.add_function(wrap_pyfunction!(offer, m)?)?;
    m.add_function(wrap_pyfunction!(ordered, m)?)?;
    m.add_function(wrap_pyfunction!(check, m)?)?;
    m.add_function(wrap_pyfunction!(compare, m)?)?;
    Ok(())
}
