//! An OpenADR 3 event from a VTN, or a report from a VEN. Caps written as an event are read
//! back unchanged; `USAGE` is consumed energy, so its power is never negative.
#![no_main]

use flexibility::jiff::{Timestamp, tz::TimeZone};
use flexibility::openadr::{
    self,
    wire::model::{EventRequest, ObjectId, ReportRequest},
};
use flexibility::{Grid, IspDuration, Limit, Power, Provenance, Rounding, Window};
use flexibility_fuzz::{another_number, read};
use libfuzzer_sys::{fuzz_mutator, fuzz_target};

fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    another_number(data, size, max_size, seed)
});

fuzz_target!(|json: &[u8]| {
    let start: Timestamp = "2026-03-14T00:00:00Z".parse().unwrap();
    if let Ok(event) = serde_json::from_slice::<EventRequest>(json) {
        let day = Window::new(start, "2026-03-15T00:00:00Z".parse().unwrap()).unwrap();
        let by = Provenance::new("vtn.example", "e1", start);
        if let Some(caps) = read(openadr::limits(&event, None, day, start, &by)) {
            round_trip(&caps, &by);
        }
    } else if let Some(report) = read(serde_json::from_slice::<ReportRequest>(json)) {
        let hour = Grid::new(start, IspDuration::FIFTEEN_MINUTES, 4, TimeZone::UTC).unwrap();
        for resource in &report.resources {
            let name = resource.resource_name.as_str();
            let usage = openadr::usage(&report, name, None, &hour, Rounding::TowardZero);
            if let Some(power) = read(usage) {
                assert!(power.values().iter().all(|&p| p >= Power::ZERO));
            }
        }
    }
});

fn round_trip(caps: &[Limit], by: &Provenance) {
    let Ok(event) = openadr::event(ObjectId::new("p1").unwrap(), caps) else {
        return;
    };
    let json = serde_json::to_vec(&event).unwrap();
    let event: EventRequest = serde_json::from_slice(&json).unwrap();
    let from = caps.iter().map(|c| c.window().from()).min().unwrap();
    let until = caps.iter().map(|c| c.window().until()).max().unwrap();
    let all = Window::new(from, until).unwrap();
    let mut again = openadr::limits(&event, None, all, from, by).unwrap();
    // The expander returns intervals by start; the caps came in the first event's order.
    let mut caps = caps.to_vec();
    let key = |l: &Limit| {
        (
            l.window().from(),
            l.window().until(),
            l.bounds().max(),
            l.bounds().min(),
        )
    };
    caps.sort_by_key(key);
    again.sort_by_key(key);
    assert_eq!(again, caps);
}
