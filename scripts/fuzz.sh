#!/usr/bin/env bash
# Fuzz every target at once, `seconds` each (default 20), from fuzz/seeds and the receipts in
# vectors/. Each seed must first be read, or it tests nothing. A failing input is kept in
# fuzz/artifacts/<target>/.
set -euo pipefail
cd "$(dirname "$0")/../fuzz" # its rust-toolchain.toml pins the nightly
seconds="${1:-20}"

# Named, because a prebuilt cargo-fuzz targets musl, where no sanitizer runs.
host=$(rustc -vV | sed -n 's/^host: //p')
cargo fuzz build --target "$host"

fuzz() {
    local bin="target/$host/release/$1" seeds=("seeds/$1"/*)
    [ "$1" = receipt ] && seeds=(../vectors/*.receipt.json)
    mkdir -p "corpus/$1" "artifacts/$1"
    FUZZ_SEEDS=1 "$bin" "${seeds[@]}" -artifact_prefix="artifacts/$1/"
    "$bin" "corpus/$1" -seed_inputs="$(IFS=,; echo "${seeds[*]}")" \
        -artifact_prefix="artifacts/$1/" -max_total_time="$seconds" -timeout=5 -max_len=16384
}

mkdir -p artifacts
pids=() targets=()
for path in fuzz_targets/*.rs; do
    target=$(basename "$path" .rs)
    (set -e; fuzz "$target") >"artifacts/$target.log" 2>&1 &
    pids+=($!) targets+=("$target")
done

failed=0
for i in "${!pids[@]}"; do
    log="artifacts/${targets[$i]}.log"
    if wait "${pids[$i]}"; then
        echo "✅ ${targets[$i]}: $(tail -1 "$log")"
    else
        failed=1
        echo "❌ ${targets[$i]}:"
        grep -vE '^#[0-9]+|NEW_FUNC' "$log" | tail -60
    fi
done
exit "$failed"
