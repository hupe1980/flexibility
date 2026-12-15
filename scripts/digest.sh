#!/usr/bin/env bash
# Hash exact bytes, including any final newline. No JSON parsing or normalization.
set -euo pipefail
if (( $# > 1 )); then echo 'usage: digest.sh [file]' >&2; exit 2; fi
if (( $# )); then exec < "$1"; fi
if command -v sha256sum >/dev/null; then
    sum=$(sha256sum)
else
    sum=$(shasum -a 256)
fi
printf 'sha256:%s\n' "${sum%% *}"
