#!/usr/bin/env bash
# The Python package: build it in place, lint, type-check, test. Needs uv.
set -euo pipefail
cd "$(dirname "$0")/.."
for f in LICENSE-MIT LICENSE-APACHE; do
    cmp -s "$f" "python/licenses/$f" || { echo "python/licenses/$f differs from $f: copy it"; exit 1; }
done
cargo clippy --locked -p flexibility-python --all-targets -- -D warnings
venv="$PWD/target/python"
uv venv -q --allow-existing --python 3.11 "$venv"
cd python
VIRTUAL_ENV="$venv" uv pip install -q --group pyproject.toml:dev
VIRTUAL_ENV="$venv" "$venv/bin/maturin" develop -q --uv --locked
"$venv/bin/ruff" format --check .
"$venv/bin/ruff" check .
"$venv/bin/mypy" flexibility tests
"$venv/bin/python" -m mypy.stubtest flexibility._native --allowlist ../tools/python-stubtest-allowlist.txt
"$venv/bin/pytest" -q
"$venv/bin/python" ../tools/python-doctest.py
