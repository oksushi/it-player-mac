#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
export CARGO_TARGET_DIR="$PWD/target"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build"
cargo build --release --locked
app="$PWD/target/IT Player for Mac.app"
resources="$app/Contents/Resources"
mkdir -p "$resources" "$app/Contents/MacOS"
cp native/Info.plist "$app/Contents/"
cp target/release/it-player-mac "$app/Contents/MacOS/"
cp licenses/impulse-tracker.txt "$resources/impulse-tracker-LICENSE"
cp LICENSE NOTICE.md "$resources/"
cp vendor/it2play/LICENSE "$resources/it2play-LICENSE"
cargo metadata --locked --offline --format-version 1 --filter-platform "$(rustc -vV | awk '/^host:/ {print $2}')" |
  python3 native/notices.py > "$resources/Dependencies.txt"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
echo "$app"
