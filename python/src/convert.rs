//! OpenADR 3 and S2 documents: JSON text, bytes or mappings in, JSON text out, through the
//! protocol crates' own types.

use flexibility::openadr::wire::model::{EventRequest, ObjectId, Program, ReportRequest};
use flexibility::s2::wire::types::pebc::Instruction;
use flexibility::s2::wire::types::ppbc::PowerSequence;
use flexibility::s2::wire::types::{CommodityQuantity, Id};
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyString};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::grid::{Grid, PowerSeries, Window, shown, timestamp};
use crate::shape::{Envelope, Limit, Provenance, Schedule};
use crate::values::rounding;
use crate::{OrRefuse, refuse, type_name};

/// A JSON document from text, UTF-8 bytes or a mapping (dumped by `json.dumps`, which writes a
/// float as its repr). serde_json refuses nesting deeper than 128.
fn document(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Value> {
    let text = if let Ok(s) = obj.cast::<PyString>() {
        s.to_str()?.to_owned()
    } else if let Ok(b) = obj.cast::<PyBytes>() {
        std::str::from_utf8(b.as_bytes())
            .map(str::to_owned)
            .map_err(|e| {
                refuse(
                    "json",
                    format!("{what}: not UTF-8 at byte {}", e.valid_up_to()),
                )
            })?
    } else if obj.hasattr("keys")? {
        obj.py()
            .import("json")?
            .getattr("dumps")?
            .call1((obj,))
            .map_err(|e| PyTypeError::new_err(format!("{what}: a mapping of JSON values ({e})")))?
            .extract()?
    } else {
        return Err(PyTypeError::new_err(format!(
            "{what}: JSON text, bytes or a mapping, got {}",
            type_name(obj)
        )));
    };
    serde_json::from_str(&text).map_err(|e| json_error(what, &e))
}

fn json_error(what: &str, e: &serde_json::Error) -> PyErr {
    // serde quotes the document's text (an unknown field, a bad variant): escape it.
    refuse("json", format!("{what}: {}", crate::plain(&e.to_string())))
}

/// `value` as `T`; an S2 message's `message_type` is checked against `message_type` and dropped.
fn typed<T: DeserializeOwned>(
    mut value: Value,
    what: &str,
    message_type: Option<&str>,
) -> PyResult<T> {
    if let (Some(expected), Value::Object(map)) = (message_type, &mut value)
        && let Some(found) = map.remove("message_type")
        && found.as_str() != Some(expected)
    {
        return Err(refuse(
            "json",
            format!(
                "{what}: message_type {} is not {expected}",
                shown(&found.to_string())
            ),
        ));
    }
    serde_json::from_value(value).map_err(|e| json_error(what, &e))
}

fn to_json(value: &impl serde::Serialize) -> PyResult<String> {
    serde_json::to_string(value).map_err(|e| refuse("json", e.to_string()))
}

fn limits_of(items: &Bound<'_, PyAny>) -> PyResult<Vec<flexibility::Limit>> {
    items
        .try_iter()?
        .map(|l| {
            let l = l?;
            l.cast::<Limit>()
                .map(|l| l.get().0.clone())
                .map_err(|_| PyTypeError::new_err(format!("limits: Limit, got {}", type_name(&l))))
        })
        .collect()
}

/// The capacity limits an OpenADR 3 `event` sets within `window`: a consumption cap per
/// `IMPORT_CAPACITY_LIMIT`, a feed-in cap per `EXPORT_CAPACITY_LIMIT`. `received` is the
/// instant `Now` means; `program` supplies descriptors the event lacks.
#[pyfunction]
#[pyo3(signature = (event, *, window, received, provenance, program = None))]
fn openadr_limits(
    py: Python<'_>,
    event: &Bound<'_, PyAny>,
    window: Window,
    received: &Bound<'_, PyAny>,
    provenance: Provenance,
    program: Option<&Bound<'_, PyAny>>,
) -> PyResult<Vec<Limit>> {
    let event: EventRequest = typed(document(event, "event")?, "event", None)?;
    let program: Option<Program> = program
        .filter(|p| !p.is_none())
        .map(|p| typed(document(p, "program")?, "program", None))
        .transpose()?;
    let received = timestamp(received, "received")?;
    let limits = py
        .detach(|| {
            flexibility::openadr::limits(
                &event,
                program.as_ref(),
                window.0,
                received,
                &provenance.0,
            )
        })
        .or_refuse()?;
    Ok(limits.into_iter().map(Limit).collect())
}

/// The OpenADR 3 event, as JSON, that carries `limits` (consumption and feed-in caps) to a VEN
/// in programme `program_id`.
#[pyfunction]
fn openadr_event(program_id: &str, limits: &Bound<'_, PyAny>) -> PyResult<String> {
    let id = ObjectId::new(program_id).map_err(|e| {
        refuse(
            "unrepresentable",
            format!("program_id {}: {e}", shown(program_id)),
        )
    })?;
    let event = flexibility::openadr::event(id, &limits_of(limits)?).or_refuse()?;
    to_json(&event)
}

/// The average power per ISP of `grid` from the `USAGE` readings of `resource` in an OpenADR 3
/// `report`, rounded as named.
#[pyfunction]
#[pyo3(signature = (report, *, resource, grid, rounding, event = None))]
fn openadr_usage(
    py: Python<'_>,
    report: &Bound<'_, PyAny>,
    resource: &str,
    grid: Grid,
    rounding: &str,
    event: Option<&Bound<'_, PyAny>>,
) -> PyResult<PowerSeries> {
    let report: ReportRequest = typed(document(report, "report")?, "report", None)?;
    let event: Option<EventRequest> = event
        .filter(|e| !e.is_none())
        .map(|e| typed(document(e, "event")?, "event", None))
        .transpose()?;
    let rounding = self::rounding(rounding)?;
    py.detach(|| flexibility::openadr::usage(&report, resource, event.as_ref(), &grid.0, rounding))
        .map(PowerSeries)
        .or_refuse()
}

fn quantity(name: &str) -> PyResult<CommodityQuantity> {
    serde_json::from_value(Value::String(name.to_owned())).map_err(|_| {
        refuse(
            "quantity",
            format!(
                "quantity {}: an S2 commodity quantity such as ELECTRIC.POWER.3_PHASE_SYMMETRIC or ELECTRIC.POWER.L1",
                shown(name)
            ),
        )
    })
}

/// The limits an S2 PEBC instruction's power envelope for `quantity` sets. The instruction is
/// the message as JSON (its `message_type`, if present, must be `PEBC.Instruction`).
#[pyfunction]
#[pyo3(signature = (instruction, *, quantity, provenance))]
fn s2_limits(
    instruction: &Bound<'_, PyAny>,
    quantity: &str,
    provenance: Provenance,
) -> PyResult<Vec<Limit>> {
    let instruction: Instruction = typed(
        document(instruction, "instruction")?,
        "instruction",
        Some("PEBC.Instruction"),
    )?;
    let limits = flexibility::s2::limits(&instruction, self::quantity(quantity)?, &provenance.0)
        .or_refuse()?;
    Ok(limits.into_iter().map(Limit).collect())
}

/// The S2 power envelope, as JSON, that carries `envelope` for `quantity`; put it in a PEBC
/// instruction whose execution time is the envelope grid's start.
#[pyfunction]
#[pyo3(signature = (envelope, *, id, quantity))]
fn s2_power_envelope(envelope: &Envelope, id: &str, quantity: &str) -> PyResult<String> {
    let id =
        Id::parse(id).map_err(|e| refuse("unrepresentable", format!("id {}: {e}", shown(id))))?;
    let pe =
        flexibility::s2::power_envelope(&envelope.0, id, self::quantity(quantity)?).or_refuse()?;
    to_json(&pe)
}

/// An S2 PPBC power sequence started at `start`, as a schedule on the ISPs of `grid` it
/// covers; `read` is a commodity quantity or `electric_total` (the three-phase total).
#[pyfunction]
#[pyo3(signature = (sequence, *, read, start, grid, rounding, provenance))]
fn s2_schedule(
    sequence: &Bound<'_, PyAny>,
    read: &str,
    start: &Bound<'_, PyAny>,
    grid: Grid,
    rounding: &str,
    provenance: Provenance,
) -> PyResult<Schedule> {
    let sequence: PowerSequence = typed(document(sequence, "sequence")?, "sequence", None)?;
    let read = if read == "electric_total" {
        flexibility::s2::Read::ElectricTotal
    } else {
        flexibility::s2::Read::Quantity(quantity(read)?)
    };
    flexibility::s2::schedule(
        &sequence,
        read,
        timestamp(start, "start")?,
        &grid.0,
        self::rounding(rounding)?,
        provenance.0,
    )
    .map(Schedule)
    .or_refuse()
}

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(openadr_limits, m)?)?;
    m.add_function(wrap_pyfunction!(openadr_event, m)?)?;
    m.add_function(wrap_pyfunction!(openadr_usage, m)?)?;
    m.add_function(wrap_pyfunction!(s2_limits, m)?)?;
    m.add_function(wrap_pyfunction!(s2_power_envelope, m)?)?;
    m.add_function(wrap_pyfunction!(s2_schedule, m)?)?;
    Ok(())
}
