#!/usr/bin/env bash
# Write a CycloneDX 1.6 bill of materials for the crate archive: target/package/flexibility-X.Y.Z.cdx.json.
# Scope: the crate's normal dependencies from Cargo.lock, every feature, all targets; build and
# development dependencies are excluded. The hash is that of target/package/flexibility-X.Y.Z.crate,
# which is packaged first if it is not there (the release job puts the published archive there).
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(cargo metadata --locked --no-deps --format-version 1 |
    jq -er '.packages[] | select(.name == "flexibility") | .version')
package=$(cargo metadata --locked --no-deps --format-version 1 | jq -er .target_directory)/package
crate="$package/flexibility-$version.crate"
[ -f "$crate" ] || cargo package --locked --no-verify --allow-dirty -p flexibility
name="flexibility-$version.cdx"
work=$(mktemp -d)
# cargo-cyclonedx writes beside every workspace member's manifest.
trap 'rm -rf "$work" "$name.json" "python/$name.json"' EXIT
cargo cyclonedx --quiet --format json --spec-version 1.6 --target all --no-build-deps \
    --all-features --override-filename "$name"
# It also lists packages no selected feature links: keep what cargo resolves.
cargo tree --locked -p flexibility --all-features --edges normal --target all --prefix none --format '{p}' |
    jq -R 'split(" ") | "\(.[0])@\(.[1][1:])"' | jq -s unique > "$work/resolved.json"
digest=$(openssl dgst -sha512 -r "$crate" | cut -d' ' -f1)
jq --arg digest "$digest" --slurpfile resolved "$work/resolved.json" '
    ($resolved[0] | map({(.): true}) | add) as $keep
    | .metadata.component.hashes = [{alg: "SHA-512", content: $digest}]
    | .components |= map(select($keep["\(.name)@\(.version)"]))
    | ([.metadata.component["bom-ref"]] + [.components[]["bom-ref"]] | map({(.): true}) | add) as $refs
    | .dependencies |= map(select($refs[.ref]) | if .dependsOn then .dependsOn |= map(select($refs[.])) else . end)
' "$name.json" > "$package/$name.json"
jq -e --slurpfile resolved "$work/resolved.json" '
    [.metadata.component, .components[]] | map("\(.name)@\(.version)") | unique == $resolved[0]
' "$package/$name.json" > /dev/null || { echo "bill of materials differs from cargo tree" >&2; exit 1; }
echo "$package/$name.json"
