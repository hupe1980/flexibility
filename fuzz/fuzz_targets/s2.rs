//! An S2 instruction from an energy manager, or a power profile from a device. Every bound
//! read is the number written, and the elements follow one another without a gap.
#![no_main]

use flexibility::jiff::{Timestamp, tz::TimeZone};
use flexibility::s2::{self, Read, wire};
use flexibility::{Grid, IspDuration, Power, Provenance, Rounding};
use flexibility_fuzz::{another_number, read};
use libfuzzer_sys::{fuzz_mutator, fuzz_target};

fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    another_number(data, size, max_size, seed)
});

fuzz_target!(|json: &str| {
    let start: Timestamp = "2026-03-14T00:00:00Z".parse().unwrap();
    let by = Provenance::new("ems.example", "i-1", start);
    match read(wire::decode(json)) {
        Some(wire::Message::PebcInstruction(instruction)) => {
            for envelope in &instruction.power_envelopes {
                let quantity = envelope.commodity_quantity;
                let Some(limits) = read(s2::limits(&instruction, quantity, &by)) else {
                    continue;
                };
                let written = instruction.envelope_for(quantity).unwrap();
                assert_eq!(limits.len(), written.power_envelope_elements.len());
                for (limit, element) in limits.iter().zip(&written.power_envelope_elements) {
                    let number = |p: Option<Power>| p.unwrap().watts() as f64;
                    assert_eq!(number(limit.bounds().min()), element.lower_limit);
                    assert_eq!(number(limit.bounds().max()), element.upper_limit);
                }
                for pair in limits.windows(2) {
                    assert_eq!(pair[0].window().until(), pair[1].window().from());
                }
            }
        }
        Some(wire::Message::PpbcPowerProfileDefinition(profile)) => {
            let grid = Grid::new(start, IspDuration::FIFTEEN_MINUTES, 96, TimeZone::UTC).unwrap();
            for container in &profile.power_sequence_containers {
                for sequence in &container.power_sequences {
                    let (total, rounding) = (Read::ElectricTotal, Rounding::TowardZero);
                    let plan = s2::schedule(sequence, total, start, &grid, rounding, by.clone());
                    if let Some(plan) = read(plan) {
                        let covered = u64::from(plan.series().grid().count()) * 900_000;
                        let written: u64 = sequence
                            .elements
                            .iter()
                            .map(|e| e.duration.as_millis())
                            .sum();
                        assert_eq!((plan.series().grid().start(), covered), (start, written));
                    }
                }
            }
        }
        _ => {}
    }
});
