//! What the targets share.

use std::fmt::Debug;
use std::sync::LazyLock;

/// The value read, or `None` for refused input. Under `FUZZ_SEEDS=1`, with which
/// `scripts/fuzz.sh` replays the seeds first, a refusal fails: a seed nothing reads tests nothing.
pub fn read<T, E: Debug>(result: Result<T, E>) -> Option<T> {
    static SEEDS: LazyLock<bool> = LazyLock::new(|| std::env::var_os("FUZZ_SEEDS").is_some());
    match result {
        Ok(value) => Some(value),
        Err(e) => {
            assert!(!*SEEDS, "seed refused: {e:?}");
            None
        }
    }
}

/// Half of all mutations put another number in the place of one in the text, an amount or part
/// of an instant. Every rule here is about numbers, and byte edits seldom leave a valid one.
pub fn another_number(data: &mut [u8], size: usize, max_size: usize, seed: u32) -> usize {
    const OTHERS: [&str; 13] = [
        "0",
        "1",
        "-1",
        ".5",
        ".0",
        "0.001",
        "24",
        "59",
        "3600",
        "9999",
        "9007199254740993",
        "9223372036854775807",
        "-9223372036854775808",
    ];
    let text = &data[..size];
    let digit = |i: usize| text.get(i).is_some_and(u8::is_ascii_digit);
    let starts: Vec<usize> = (0..size)
        .filter(|&i| digit(i) && (i == 0 || !digit(i - 1)))
        .collect();
    let pick = seed as usize / 2;
    if seed % 2 == 0 || starts.is_empty() {
        return libfuzzer_sys::fuzzer_mutate(data, size, max_size);
    }
    let start = starts[pick % starts.len()];
    let end = (start..size).find(|&i| !digit(i)).unwrap_or(size);
    let other = OTHERS[pick / starts.len() % OTHERS.len()];
    // `.5` and `.0` go behind the number: a fraction, and another spelling of the same value.
    let from = if other.starts_with('.') { end } else { start };
    let new = [&text[..from], other.as_bytes(), &text[end..]].concat();
    if new.len() > max_size {
        return libfuzzer_sys::fuzzer_mutate(data, size, max_size);
    }
    data[..new.len()].copy_from_slice(&new);
    new.len()
}
