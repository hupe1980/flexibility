//! A CLS.EEDI message to a control box, or the evidence one exported. A cap written as a
//! control is read back; the order of the records does not matter.
#![no_main]

use flexibility::cls::{
    self,
    wire::{
        engine::{Evidence, Stamp},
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
        let exported = export(&records, end.as_second());
        let held = cls::in_force(&records, exported, end, "dso.example");
        let reversed = cls::in_force(records.iter().rev(), exported, end, "dso.example");
        // Which of two faults is named first may differ; whether there is one may not.
        assert_eq!(held.as_ref().ok(), reversed.as_ref().ok());
        one_at_a_time(&read(held).unwrap_or_default());
        let mut corrected = records;
        cls::correct_clock(&mut corrected, exported);
        one_at_a_time(&cls::in_force(&corrected, exported, end, "dso.example").unwrap_or_default());
    }
});

/// The stamp of an export at `end`, on the clock of the last stamp in the records.
fn export(records: &[Evidence], end: i64) -> Stamp {
    let stamps = records
        .iter()
        .flat_map(|r| [Some(r.received), r.dispatched, r.completed]);
    let last = stamps.flatten().max_by_key(|s| (s.run, s.tick));
    let last = last.unwrap_or(Stamp { at: end, run: 1, tick: 0 });
    let left = u64::try_from(end.saturating_sub(last.at)).unwrap_or(0);
    Stamp {
        at: end.max(last.at),
        run: last.run,
        tick: last.tick.saturating_add(left),
    }
}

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
