//! A CLS.EEDI message to a control box, or the evidence one exported. A cap written as a
//! control is read back; the order of the records does not matter.
#![no_main]

use flexibility::cls::{
    self,
    wire::{
        engine::Evidence,
        wire::{Message, Payload},
    },
};
use flexibility::jiff::Timestamp;
use flexibility::{Limit, Provenance};
use flexibility_fuzz::{another_number, read};
use libfuzzer_sys::{fuzz_mutator, fuzz_target};

fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    another_number(data, size, max_size, seed)
});

fuzz_target!(|json: &[u8]| {
    let start: Timestamp = "2026-12-01T16:00:00Z".parse().unwrap();
    let end: Timestamp = "2026-12-02T00:00:00Z".parse().unwrap();
    let by = Provenance::new("dso.example", "c-1", start);
    if let Ok(message) = Message::decode(json) {
        let Payload::Control(control) = &message.payload else {
            return;
        };
        for cap in read(cls::limits(control, start, end, &by)).unwrap_or_default() {
            let control = cls::control(&cap, start).unwrap();
            assert_eq!(cls::limits(&control, start, end, &by).unwrap(), [cap]);
        }
    } else if let Some(records) = read(serde_json::from_slice::<Vec<Evidence>>(json)) {
        let held = cls::in_force(&records, end, "dso.example");
        let reversed = cls::in_force(records.iter().rev(), end, "dso.example");
        // Which of two faults is named first may differ; whether there is one may not.
        assert_eq!(held.as_ref().ok(), reversed.as_ref().ok());
        one_at_a_time(&read(held).unwrap_or_default());
    }
});

/// A device holds at most one cap per direction.
fn one_at_a_time(held: &[Limit]) {
    for (i, a) in held.iter().enumerate() {
        for b in &held[i + 1..] {
            let same = a.bounds().max().is_some() == b.bounds().max().is_some();
            let (a, b) = (a.window(), b.window());
            assert!(!same || a.until() <= b.from() || b.until() <= a.from());
        }
    }
}
