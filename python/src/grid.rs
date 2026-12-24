//! Instants, dates, zones, grids of ISPs, windows and series: aware `datetime`s in and out.

use std::str::FromStr;

use flexibility::jiff::Timestamp;
use flexibility::jiff::civil::{Date, Time};
use flexibility::jiff::tz::{Offset, TimeZone};
use pyo3::buffer::PyBuffer;
use pyo3::exceptions::{PyIndexError, PyTypeError};
use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::{PyByteArray, PyBytes, PyDict, PyIterator, PyList, PyString, PyTuple, PyType};

use crate::values::{Deviation, Energy, Power, deviation, power};
use crate::{OrRefuse, refuse, type_name};

static DATETIME: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static DATE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static TIME: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static TIMEDELTA: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static TIMEZONE: PyOnceLock<Py<PyType>> = PyOnceLock::new();
static EPOCH: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static MICROSECOND: PyOnceLock<Py<PyAny>> = PyOnceLock::new();
static SECOND: PyOnceLock<Py<PyAny>> = PyOnceLock::new();

fn timedelta<'py>(py: Python<'py>) -> PyResult<&'py Bound<'py, PyType>> {
    TIMEDELTA.import(py, "datetime", "timedelta")
}

fn timezone<'py>(py: Python<'py>) -> PyResult<&'py Bound<'py, PyType>> {
    TIMEZONE.import(py, "datetime", "timezone")
}

fn epoch(py: Python<'_>) -> PyResult<&Bound<'_, PyAny>> {
    EPOCH
        .get_or_try_init(py, || {
            let utc = timezone(py)?.getattr("utc")?;
            let kwargs = PyDict::new(py);
            kwargs.set_item("tzinfo", utc)?;
            Ok(DATETIME
                .import(py, "datetime", "datetime")?
                .call((1970, 1, 1), Some(&kwargs))?
                .unbind())
        })
        .map(|e| e.bind(py))
}

fn unit<'py>(
    py: Python<'py>,
    cell: &'static PyOnceLock<Py<PyAny>>,
    key: &str,
) -> PyResult<&'py Bound<'py, PyAny>> {
    cell.get_or_try_init(py, || {
        let kwargs = PyDict::new(py);
        kwargs.set_item(key, 1)?;
        Ok(timedelta(py)?.call((), Some(&kwargs))?.unbind())
    })
    .map(|e| e.bind(py))
}

/// An instant from an aware `datetime` (a pandas `Timestamp` included); a naive one is refused.
pub(crate) fn timestamp(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Timestamp> {
    let py = obj.py();
    if let Ok(s) = obj.cast::<PyString>() {
        let text = s.to_str()?;
        return Timestamp::from_str(text.trim()).map_err(|_| {
            refuse(
                "time_range",
                format!(
                    "{what}: {} is not an instant with an offset, such as 2026-12-01T16:00:00Z",
                    shown(text)
                ),
            )
        });
    }
    if !obj.is_instance(DATETIME.import(py, "datetime", "datetime")?)? {
        return Err(PyTypeError::new_err(format!(
            "{what}: an aware datetime or ISO 8601 text with an offset, got {}",
            type_name(obj)
        )));
    }
    if obj.call_method0("utcoffset")?.is_none() {
        return Err(PyTypeError::new_err(format!(
            "{what}: a naive datetime is no instant; give it a tzinfo (datetime.UTC or a ZoneInfo)"
        )));
    }
    let micros: i64 = obj
        .sub(epoch(py)?)?
        .floor_div(unit(py, &MICROSECOND, "microseconds")?)?
        .extract()?;
    Timestamp::from_microsecond(micros).map_err(|e| refuse("time_range", format!("{what}: {e}")))
}

/// An aware `datetime`: at the zone's offset at that instant, or UTC.
pub(crate) fn instant<'py>(
    py: Python<'py>,
    t: Timestamp,
    zone: Option<&TimeZone>,
) -> PyResult<Bound<'py, PyAny>> {
    let micros = t.as_microsecond();
    let utc = epoch(py)?.add(timedelta(py)?.call1((0, 0, micros))?)?;
    match zone {
        None => Ok(utc),
        Some(zone) => utc.call_method1("astimezone", (offset_zone(py, zone.to_offset(t))?,)),
    }
}

fn offset_zone(py: Python<'_>, offset: Offset) -> PyResult<Bound<'_, PyAny>> {
    if offset.seconds() == 0 {
        return timezone(py)?.getattr("utc");
    }
    timezone(py)?.call1((timedelta(py)?.call1((0, offset.seconds()))?,))
}

/// Text shown in an error: quoted, at most 80 characters, control characters escaped.
pub(crate) fn shown(text: &str) -> String {
    let cut: String = text.chars().take(80).collect();
    format!("{cut:?}")
}

/// A calendar date from a `datetime.date` (not a `datetime`) or `YYYY-MM-DD`.
pub(crate) fn date(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Date> {
    let py = obj.py();
    if let Ok(s) = obj.cast::<PyString>() {
        let text = s.to_str()?;
        return Date::from_str(text.trim()).map_err(|_| {
            refuse(
                "day",
                format!("{what}: {} is not a date such as 2026-12-01", shown(text)),
            )
        });
    }
    if !obj.is_instance(DATE.import(py, "datetime", "date")?)?
        || obj.is_instance(DATETIME.import(py, "datetime", "datetime")?)?
    {
        return Err(PyTypeError::new_err(format!(
            "{what}: a datetime.date or 'YYYY-MM-DD', got {}",
            type_name(obj)
        )));
    }
    let text: String = obj.call_method0("isoformat")?.extract()?;
    Date::from_str(&text).map_err(|e| refuse("day", format!("{what}: {e}")))
}

pub(crate) fn date_py(py: Python<'_>, d: Date) -> PyResult<Bound<'_, PyAny>> {
    DATE.import(py, "datetime", "date")?
        .call1((i32::from(d.year()), d.month(), d.day()))
}

/// A wall-clock time from a naive `datetime.time` or `HH:MM[:SS]`.
pub(crate) fn time(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Time> {
    let py = obj.py();
    if let Ok(s) = obj.cast::<PyString>() {
        let text = s.to_str()?;
        return Time::from_str(text.trim()).map_err(|_| {
            refuse(
                "local_time",
                format!(
                    "{what}: {} is not a wall-clock time such as 17:00",
                    shown(text)
                ),
            )
        });
    }
    if !obj.is_instance(TIME.import(py, "datetime", "time")?)? {
        return Err(PyTypeError::new_err(format!(
            "{what}: a datetime.time or 'HH:MM', got {}",
            type_name(obj)
        )));
    }
    if !obj.getattr("tzinfo")?.is_none() {
        return Err(PyTypeError::new_err(format!(
            "{what}: a local wall-clock time without tzinfo; the grid's zone reads it"
        )));
    }
    let text: String = obj.call_method0("isoformat")?.extract()?;
    Time::from_str(&text).map_err(|e| refuse("local_time", format!("{what}: {e}")))
}

/// A time zone from an IANA name, a `zoneinfo.ZoneInfo` or a fixed `datetime.timezone`.
pub(crate) fn zone(obj: &Bound<'_, PyAny>) -> PyResult<TimeZone> {
    let py = obj.py();
    let named = |name: &str| {
        TimeZone::get(name).map_err(|_| {
            refuse(
                "zone",
                format!(
                    "zone {}: not an IANA time zone, such as Europe/Berlin",
                    shown(name)
                ),
            )
        })
    };
    if let Ok(s) = obj.cast::<PyString>() {
        return named(s.to_str()?);
    }
    if obj.is_instance(timezone(py)?)? {
        let seconds: i32 = obj
            .call_method1("utcoffset", (py.None(),))?
            .floor_div(unit(py, &SECOND, "seconds")?)?
            .extract()?;
        if seconds == 0 {
            return Ok(TimeZone::UTC);
        }
        let offset = Offset::from_seconds(seconds)
            .map_err(|e| refuse("zone", format!("zone offset {seconds} s: {e}")))?;
        return Ok(TimeZone::fixed(offset));
    }
    if let Ok(key) = obj.getattr("key")
        && let Ok(key) = key.cast::<PyString>()
    {
        return named(key.to_str()?);
    }
    Err(PyTypeError::new_err(format!(
        "zone: an IANA name such as 'Europe/Berlin', a ZoneInfo or a datetime.timezone, got {}",
        type_name(obj)
    )))
}

/// The zone as Python names it: the IANA name, or a fixed `datetime.timezone`.
pub(crate) fn zone_py<'py>(py: Python<'py>, zone: &TimeZone) -> PyResult<Bound<'py, PyAny>> {
    if let Some(name) = zone.iana_name() {
        return Ok(PyString::new(py, name).into_any());
    }
    match zone.to_fixed_offset() {
        Ok(offset) => offset_zone(py, offset),
        Err(_) => Ok(PyString::new(py, "UTC").into_any()),
    }
}

pub(crate) fn range<'py>(py: Python<'py>, first: u32, last: u32) -> PyResult<Bound<'py, PyAny>> {
    py.import("builtins")?
        .getattr("range")?
        .call1((first, u64::from(last) + 1))
}

/// A run of imbalance settlement periods (ISPs) in a time zone, numbered from 1.
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, PartialEq, Eq, Hash)]
pub(crate) struct Grid(pub(crate) flexibility::Grid);

#[pymethods]
impl Grid {
    /// `count` ISPs of `isp_minutes` from `start`, labelled in `zone`; `first` numbers them as
    /// a slice of a larger grid would be.
    #[new]
    #[pyo3(signature = (start, count, *, isp_minutes, zone, first = 1))]
    fn new(
        start: &Bound<'_, PyAny>,
        count: u32,
        isp_minutes: u16,
        zone: &Bound<'_, PyAny>,
        first: u32,
    ) -> PyResult<Self> {
        let t = timestamp(start, "start")?;
        let zone = self::zone(zone)?;
        let isp = crate::values::isp_duration(isp_minutes)?;
        if first == 0 {
            return Err(refuse("isp_range", "first: ISPs are numbered from 1"));
        }
        if first == 1 {
            return flexibility::Grid::new(t, isp, count, zone)
                .map(Self)
                .or_refuse();
        }
        // A slice of the grid that starts `first − 1` ISPs earlier keeps the numbers.
        let before = i64::from(first - 1) * i64::from(isp_minutes) * 60;
        let parent_start = t
            .checked_sub(flexibility::jiff::SignedDuration::from_secs(before))
            .map_err(|e| refuse("time_range", format!("start: {e}")))?;
        let total = (first - 1).checked_add(count).ok_or_else(|| {
            refuse(
                "isp_range",
                format!("first {first} + count {count} is out of range"),
            )
        })?;
        let parent = flexibility::Grid::new(parent_start, isp, total, zone).or_refuse()?;
        parent.slice(first..=total).map(Self).or_refuse()
    }

    /// The ISPs of `date` in `zone`: 96 quarter hours, or 92 or 100 on a DST day.
    #[staticmethod]
    #[pyo3(signature = (date, zone, *, isp_minutes))]
    fn day(date: &Bound<'_, PyAny>, zone: &Bound<'_, PyAny>, isp_minutes: u16) -> PyResult<Self> {
        let d = self::date(date, "date")?;
        let z = self::zone(zone)?;
        flexibility::Grid::day(d, &z, crate::values::isp_duration(isp_minutes)?)
            .map(Self)
            .or_refuse()
    }

    /// The start of the first ISP, at the zone's offset.
    #[getter]
    fn start<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        instant(py, self.0.start(), Some(self.0.zone()))
    }

    /// The end of the last ISP, at the zone's offset.
    #[getter]
    fn end<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        instant(py, self.0.end(), Some(self.0.zone()))
    }

    /// The ISP length in minutes.
    #[getter]
    fn isp_minutes(&self) -> u16 {
        self.0.isp().minutes()
    }

    /// The number of ISPs.
    #[getter]
    fn count(&self) -> u32 {
        self.0.count()
    }

    /// The number of the first ISP: 1, or where a slice starts.
    #[getter]
    fn first(&self) -> u32 {
        self.0.first()
    }

    /// The number of the last ISP.
    #[getter]
    fn last(&self) -> u32 {
        *self.0.numbers().end()
    }

    /// The zone: an IANA name, or a fixed `datetime.timezone`.
    #[getter]
    fn zone<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        zone_py(py, self.0.zone())
    }

    /// The local date of the start.
    #[getter]
    fn date<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        date_py(py, self.0.date())
    }

    /// The ISP numbers, first to last.
    #[getter]
    fn numbers<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        range(py, self.0.first(), self.last())
    }

    /// The window from the start of the first ISP to the end of the last.
    #[getter]
    fn span(&self) -> PyResult<Window> {
        flexibility::Window::new(self.0.start(), self.0.end())
            .map(Window)
            .or_refuse()
    }

    /// ISPs `first` to `last` (inclusive) as a grid of its own, keeping their numbers.
    fn slice(&self, first: u32, last: u32) -> PyResult<Self> {
        self.0.slice(first..=last).map(Self).or_refuse()
    }

    /// The window of ISP `isp`; `None` outside the grid.
    fn interval(&self, isp: u32) -> Option<Window> {
        self.0.interval(isp).map(Window)
    }

    /// ISP `isp` with its interval and local offset; `None` outside the grid.
    fn label(&self, isp: u32) -> Option<IspLabel> {
        self.0.label(isp).map(|l| IspLabel::new(l, self.0.zone()))
    }

    /// Every ISP's label, first to last.
    fn labels(&self) -> Vec<IspLabel> {
        labels(&self.0)
    }

    /// The ISP that contains instant `at`; `None` outside the grid.
    fn isp_at(&self, at: &Bound<'_, PyAny>) -> PyResult<Option<u32>> {
        Ok(self.0.isp_at(timestamp(at, "at")?))
    }

    /// The ISP numbers `window` overlaps, even partly; `None` if none.
    fn isps<'py>(&self, py: Python<'py>, window: Window) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0
            .isps(window.0)
            .map(|r| range(py, *r.start(), *r.end()))
            .transpose()
    }

    /// The ISP numbers wholly inside `window`; `None` if none.
    fn isps_within<'py>(
        &self,
        py: Python<'py>,
        window: Window,
    ) -> PyResult<Option<Bound<'py, PyAny>>> {
        self.0
            .isps_within(window.0)
            .map(|r| range(py, *r.start(), *r.end()))
            .transpose()
    }

    /// The instant of local wall-clock `time` on the grid's date; a time a clock change skips
    /// or repeats is refused.
    fn local<'py>(&self, py: Python<'py>, time: &Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>> {
        let t = self.0.local(self::time(time, "time")?).or_refuse()?;
        instant(py, t, Some(self.0.zone()))
    }

    /// The window from local `start` to local `end` on the grid's date (`end` at midnight
    /// is the next day's).
    fn window(&self, start: &Bound<'_, PyAny>, end: &Bound<'_, PyAny>) -> PyResult<Window> {
        self.0
            .window(time(start, "start")?, time(end, "end")?)
            .map(Window)
            .or_refuse()
    }

    /// The same ISPs, labelled in `zone`.
    fn with_zone(&self, zone: &Bound<'_, PyAny>) -> PyResult<Self> {
        Ok(Self(self.0.clone().with_zone(self::zone(zone)?)))
    }

    fn __len__(&self) -> usize {
        self.0.count() as usize
    }

    fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyIterator>> {
        PyList::new(py, labels(&self.0))?.try_iter()
    }

    fn __getnewargs_ex__<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<(Bound<'py, PyTuple>, Bound<'py, PyDict>)> {
        let g = &self.0;
        let kwargs = PyDict::new(py);
        kwargs.set_item("isp_minutes", g.isp().minutes())?;
        kwargs.set_item("zone", zone_py(py, g.zone())?)?;
        kwargs.set_item("first", g.first())?;
        let args = PyTuple::new(
            py,
            [
                instant(py, g.start(), None)?,
                g.count().into_pyobject(py)?.into_any(),
            ],
        )?;
        Ok((args, kwargs))
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Grid {}>", self.0)
    }
}

pub(crate) fn labels(grid: &flexibility::Grid) -> Vec<IspLabel> {
    grid.numbers()
        .filter_map(|n| grid.label(n))
        .map(|l| IspLabel::new(l, grid.zone()))
        .collect()
}

/// A span of time from `start` (inclusive) to `end` (exclusive).
#[pyclass(frozen, eq, hash, from_py_object, module = "flexibility")]
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Window(pub(crate) flexibility::Window);

#[pymethods]
impl Window {
    #[new]
    fn new(start: &Bound<'_, PyAny>, end: &Bound<'_, PyAny>) -> PyResult<Self> {
        flexibility::Window::new(timestamp(start, "start")?, timestamp(end, "end")?)
            .map(Self)
            .or_refuse()
    }

    /// The start, UTC.
    #[getter]
    fn start<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        instant(py, self.0.from(), None)
    }

    /// The end, UTC.
    #[getter]
    fn end<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        instant(py, self.0.until(), None)
    }

    /// Whether instant `at` lies inside.
    fn __contains__(&self, at: &Bound<'_, PyAny>) -> PyResult<bool> {
        let t = timestamp(at, "at")?;
        Ok(self.0.from() <= t && t < self.0.until())
    }

    fn __getnewargs__<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
        Ok((self.start(py)?, self.end(py)?))
    }

    fn __str__(&self) -> String {
        self.0.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<Window {}>", self.0)
    }
}

/// An ISP number with its interval and the local UTC offset at its start: `ISP 69
/// (17:00–17:15 +01:00)`.
#[pyclass(frozen, eq, hash, module = "flexibility")]
#[derive(Clone)]
pub(crate) struct IspLabel {
    pub(crate) label: flexibility::IspLabel,
    zone: TimeZone,
}

impl PartialEq for IspLabel {
    fn eq(&self, other: &Self) -> bool {
        self.label == other.label
    }
}

impl Eq for IspLabel {}

impl std::hash::Hash for IspLabel {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.label.hash(state);
    }
}

impl IspLabel {
    pub(crate) fn new(label: flexibility::IspLabel, zone: &TimeZone) -> Self {
        Self {
            label,
            zone: zone.clone(),
        }
    }
}

#[pymethods]
impl IspLabel {
    /// The ISP number.
    #[getter]
    fn isp(&self) -> u32 {
        self.label.isp()
    }

    /// The ISP's start, at the local offset.
    #[getter]
    fn start<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        instant(py, self.label.window().from(), Some(&self.zone))
    }

    /// The ISP's end, at the local offset of its start.
    #[getter]
    fn end<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let w = self.label.window();
        let utc = instant(py, w.until(), None)?;
        utc.call_method1(
            "astimezone",
            (offset_zone(py, self.zone.to_offset(w.from()))?,),
        )
    }

    /// The ISP's window.
    #[getter]
    fn window(&self) -> Window {
        Window(self.label.window())
    }

    fn __str__(&self) -> String {
        self.label.to_string()
    }

    fn __repr__(&self) -> String {
        format!("<IspLabel {}>", self.label)
    }

    /// Pickled as the label of a one-ISP grid numbered as the original.
    fn __reduce__<'py>(
        &self,
        py: Python<'py>,
    ) -> PyResult<(Bound<'py, PyAny>, (Bound<'py, PyAny>,))> {
        let w = self.label.window();
        let seconds = w.until().duration_since(w.from()).as_secs();
        let kwargs = PyDict::new(py);
        kwargs.set_item("isp_minutes", seconds / 60)?;
        kwargs.set_item("zone", zone_py(py, &self.zone)?)?;
        kwargs.set_item("first", self.label.isp())?;
        let grid = py
            .get_type::<Grid>()
            .call((instant(py, w.from(), None)?, 1), Some(&kwargs))?;
        let label = py
            .import("operator")?
            .getattr("methodcaller")?
            .call1(("label", self.label.isp()))?;
        Ok((label, (grid,)))
    }
}

/// Values for a series from a buffer of int64 (numpy), or any iterable of values `one` reads.
fn read<T>(
    values: &Bound<'_, PyAny>,
    one: impl Fn(&Bound<'_, PyAny>) -> PyResult<T>,
    from_watts: impl Fn(i64) -> T,
) -> PyResult<Vec<T>> {
    let py = values.py();
    if values.is_instance_of::<PyString>()
        || values.is_instance_of::<PyBytes>()
        || values.is_instance_of::<PyByteArray>()
    {
        return Err(PyTypeError::new_err(format!(
            "values: one value per ISP (a list, an array or a pandas Series), got {}",
            type_name(values)
        )));
    }
    if let Ok(buffer) = PyBuffer::<i64>::get(values) {
        return Ok(buffer.to_vec(py)?.into_iter().map(from_watts).collect());
    }
    let iter = values.try_iter().map_err(|_| {
        PyTypeError::new_err(format!(
            "values: one value per ISP (a list, an array or a pandas Series), got {}",
            type_name(values)
        ))
    })?;
    iter.map(|v| one(&v?)).collect()
}

/// A Python index (negative from the end) into `len` values.
fn position(index: isize, len: usize) -> PyResult<usize> {
    let i = if index < 0 {
        len.checked_sub(index.unsigned_abs())
    } else {
        Some(index.unsigned_abs())
    };
    i.filter(|&i| i < len)
        .ok_or_else(|| PyIndexError::new_err("series index out of range"))
}

fn frame_module(py: Python<'_>) -> PyResult<Bound<'_, PyModule>> {
    py.import("flexibility._frames")
}

/// The ISP starts of `grid`, as microseconds since 1970 (the index of a pandas object).
pub(crate) fn starts(grid: &flexibility::Grid) -> Vec<i64> {
    grid.numbers()
        .filter_map(|n| grid.interval(n))
        .map(|w| w.from().as_microsecond())
        .collect()
}

macro_rules! series {
    ($name:ident, $value:ident, $read:ident, $what:literal, $doc:literal, { $($extra:tt)* }) => {
        #[doc = $doc]
        #[pyclass(frozen, eq, from_py_object, module = "flexibility")]
        #[derive(Clone, PartialEq)]
        pub(crate) struct $name(pub(crate) flexibility::Series<flexibility::$value>);

        impl $name {
            pub(crate) fn from_py(grid: &flexibility::Grid, values: &Bound<'_, PyAny>) -> PyResult<Self> {
                let values = read(values, |v| $read(v, $what), flexibility::$value::from_watts)?;
                flexibility::Series::new(grid.clone(), values).map(Self).or_refuse()
            }
        }

        #[pymethods]
        impl $name {
            /// One value per ISP of `grid`: values, whole watts or text, a list, a numpy array
            /// or a pandas Series.
            #[new]
            fn new(grid: Grid, values: &Bound<'_, PyAny>) -> PyResult<Self> {
                Self::from_py(&grid.0, values)
            }

            /// `value` in every ISP of `grid`.
            #[staticmethod]
            fn filled(grid: Grid, value: &Bound<'_, PyAny>) -> PyResult<Self> {
                Ok(Self(flexibility::Series::filled(grid.0, $read(value, "value")?)))
            }

            /// The grid.
            #[getter]
            fn grid(&self) -> Grid {
                Grid(self.0.grid().clone())
            }

            /// The values, first ISP to last.
            #[getter]
            fn values(&self) -> Vec<$value> {
                self.0.values().iter().copied().map($value).collect()
            }

            /// The values in whole watts.
            #[getter]
            fn watts(&self) -> Vec<i64> {
                self.0.values().iter().map(|v| v.watts()).collect()
            }

            /// The value of ISP `isp` (its number, not its position); `None` outside the grid.
            fn get(&self, isp: u32) -> Option<$value> {
                self.0.get(isp).copied().map($value)
            }

            /// `(isp, value)` pairs, first ISP to last.
            fn items(&self) -> Vec<(u32, $value)> {
                self.0.iter().map(|(n, v)| (n, $value(*v))).collect()
            }

            /// ISPs `first` to `last` (inclusive, by number).
            fn slice(&self, first: u32, last: u32) -> PyResult<Self> {
                self.0.slice(first..=last).map(Self).or_refuse()
            }

            /// The ISPs `window` covers.
            fn over(&self, window: Window) -> PyResult<Self> {
                self.0.over(window.0).map(Self).or_refuse()
            }

            /// The values in whole watts as a numpy `int64` array (needs numpy).
            fn to_numpy<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
                frame_module(py)?.getattr("array")?.call1((self.watts(),))
            }

            /// A pandas Series of whole watts indexed by ISP start in the grid's zone (needs
            /// pandas).
            fn to_pandas<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
                let grid = self.0.grid();
                frame_module(py)?.getattr("series")?.call1((
                    starts(grid),
                    zone_py(py, grid.zone())?,
                    self.watts(),
                    grid.first(),
                    "pandas",
                ))
            }

            /// A Polars DataFrame of `start` (in the grid's zone), `isp` and `watts` (needs
            /// Polars).
            fn to_polars<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
                let grid = self.0.grid();
                frame_module(py)?.getattr("series")?.call1((
                    starts(grid),
                    zone_py(py, grid.zone())?,
                    self.watts(),
                    grid.first(),
                    "polars",
                ))
            }

            fn __len__(&self) -> usize {
                self.0.values().len()
            }

            fn __getitem__(&self, index: isize) -> PyResult<$value> {
                let values = self.0.values();
                let i = position(index, values.len())?;
                values.get(i).copied().map($value).ok_or_else(|| PyIndexError::new_err("series index out of range"))
            }

            fn __iter__<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyIterator>> {
                PyList::new(py, self.values())?.try_iter()
            }

            fn __getnewargs__(&self) -> (Grid, Vec<i64>) {
                (self.grid(), self.watts())
            }

            fn __repr__(&self) -> String {
                // The first values, enough to recognise a series at a glance.
                let values = self.0.values();
                let mut shown: Vec<String> = values.iter().take(4).map(ToString::to_string).collect();
                if values.len() > 4 {
                    shown.push("…".to_owned());
                }
                format!("<{} {}: {}>", stringify!($name), self.0.grid(), shown.join(", "))
            }

            $($extra)*
        }
    };
}

series!(
    PowerSeries,
    Power,
    power,
    "value",
    "Power per ISP of a grid.",
    {
        /// The energy of the whole series.
        fn energy(&self) -> PyResult<Energy> {
            self.0.energy().map(Energy).or_refuse()
        }
    }
);
series!(
    DeviationSeries,
    Deviation,
    deviation,
    "value",
    "A deviation per ISP of a grid.",
    {}
);

pub(crate) fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Grid>()?;
    m.add_class::<Window>()?;
    m.add_class::<IspLabel>()?;
    m.add_class::<PowerSeries>()?;
    m.add_class::<DeviationSeries>()?;
    Ok(())
}
