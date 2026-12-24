//! A settlement receipt from the other party. What is accepted is, byte for byte, the
//! canonical text of the settlement read, so its digest is that of the bytes received.
#![no_main]

use flexibility::jiff::tz::TimeZone;
use flexibility::{Digest, Settlement};
use flexibility_fuzz::{another_number, read};
use libfuzzer_sys::{fuzz_mutator, fuzz_target};

fuzz_mutator!(|data: &mut [u8], size: usize, max_size: usize, seed: u32| {
    another_number(data, size, max_size, seed)
});

fuzz_target!(|text: &str| {
    // A stored receipt file ends in a newline the canonical text does not have.
    let text = text.strip_suffix('\n').unwrap_or(text);
    let result = Settlement::from_canonical(text, TimeZone::UTC);
    if let Err(e) = &result {
        assert!(!e.to_string().contains(char::is_control), "{e:?}");
    }
    if let Some(settlement) = read(result) {
        assert_eq!(settlement.canonical(), text);
        assert_eq!(settlement.digest(), Digest::of(text.as_bytes()));
        assert_eq!(settlement.diff(&settlement), None);
    }
});
