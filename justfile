# flexibility — task runner (https://just.systems)
#
# `just` with no arguments lists every recipe.

set shell := ["bash", "-uc"]

# MSRV — read from `rust-version` in Cargo.toml, its one source.
msrv := `sed -n 's/^rust-version *= *"\(.*\)"/\1/p' Cargo.toml`

# Tests may read fixture files; the purity bans in clippy.toml hold for the
# library alone, which `purity` checks.
impure_ok := "-A clippy::disallowed_methods -A clippy::disallowed_types"

# 📋 List all recipes
default:
    @just --list

# ✅ The CI gate, exactly — the `gate` job in .github/workflows/ci.yml runs `just ci`
ci: fmt-check lint purity test doc example package deny
    @echo "✅ all checks passed"

# 🧊 No clock, no env, no I/O, no float in the library: clippy.toml's bans
purity:
    cargo clippy --lib --all-features -- -D warnings

# 🎨 Format
fmt:
    cargo fmt --all

# 🎨 Fail if anything is unformatted
fmt-check:
    cargo fmt --all -- --check

# 📎 Clippy with warnings denied (default + all features)
lint:
    cargo clippy --all-targets -- -D warnings {{ impure_ok }}
    cargo clippy --all-targets --all-features -- -D warnings {{ impure_ok }}

# 🧪 Test suite with default and with all features, incl. doctests
test:
    cargo test --locked
    cargo test --locked --all-features

# ▶️  Run every example (each asserts its own results)
example:
    cargo run --all-features --example evening_cap
    cargo run --all-features --example settle_an_order
    cargo run --all-features --example check_a_settlement
    cargo run --all-features --example control_box
    cargo run --all-features --example curtail_pv
    cargo run --all-features --example charge_by_seven
    cargo run --all-features --example offer_from_a_pool
    cargo run --all-features --example verify_a_receipt
    cargo run --all-features --example prove_a_limit

# 📚 Build the docs with warnings denied
doc:
    RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features

# `--allow-dirty` matters only locally; CI checks out clean.
#
# 📦 Dry-run the crates.io package (catches bad metadata before tagging)
package:
    cargo publish --dry-run --all-features --allow-dirty

# 🛡️ Advisories, licenses, duplicate crates, sources (needs `cargo install cargo-deny`)
deny:
    cargo deny check

# 🧾 CycloneDX bill of materials of the packaged crate (needs cargo-cyclonedx 0.5.10 and jq)
sbom:
    scripts/build-sbom.sh

# 🦀 Run the whole test suite, every feature, on the MSRV (`rust-version` in Cargo.toml)
msrv:
    RUSTUP_TOOLCHAIN={{ msrv }} cargo test --all-features

# 🎲 Fuzz every reader of received bytes, `seconds` each, all at once (needs cargo-fuzz and the nightly)
fuzz seconds="20":
    scripts/fuzz.sh {{ seconds }}

# 🌐 Serve the documentation site on http://127.0.0.1:1111 with live reload
site:
    zola --root site serve

# 🌐 Check the site's internal links and build it into site/public
site-build:
    zola --root site check --skip-external-links
    zola --root site build

# 🔐 Recompute a digest outside Rust from a canonical text: `just digest settlement.json`
digest file:
    scripts/digest.sh {{ file }}

# 🐍 The Python package: clippy, build, ruff, mypy, stubtest, pytest, documented examples (needs uv)
python:
    tools/python-check.sh

# 🐍 Build the sdist, rebuild a wheel from it and compare with one from the checkout
python-dist:
    #!/usr/bin/env bash
    set -euo pipefail
    out="$PWD/target/python-dist"
    rm -rf "$out" && mkdir -p "$out"
    target/python/bin/maturin sdist -m python/Cargo.toml -o "$out/sdist"
    uv build -q --wheel -o "$out/from-sdist" "$out"/sdist/*.tar.gz
    uv build -q --wheel -o "$out/from-checkout" python
    uv run -q --no-project python tools/python-dist-check.py "$out"/sdist/*.tar.gz "$out"/from-sdist/*.whl "$out"/from-checkout/*.whl

# Replay every case through Rust and the installed Python binding (run just python first).
vectors:
    cargo test --locked --test vectors
    target/python/bin/python tools/check_vectors.py

# Quick workload checks, including optional frames. Full protocol in tools/PERFORMANCE.md.
perf:
    target/python/bin/python tools/performance.py run --quick
