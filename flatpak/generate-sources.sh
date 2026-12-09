#!/bin/sh
# Regenerate cargo-sources.json from Cargo.lock, for the offline build the
# COSMIC Flatpak repository runs. Needs flatpak-cargo-generator.py
# (https://github.com/flatpak/flatpak-builder-tools/tree/master/cargo) and
# Python with aiohttp and tomlkit:
#   flatpak/generate-sources.sh path/to/flatpak-cargo-generator.py
set -e
cd "$(dirname "$0")/.."
python3 "$1" Cargo.lock -o flatpak/cargo-sources.json
# If the first crate alphabetically is a git crate (like a11y-zbus), its shell
# copy runs before any crates.io archive has created cargo/vendor/.
python3 - <<'PY'
import json
path = "flatpak/cargo-sources.json"
sources = json.load(open(path))
mkdir_entry = {"type": "shell", "commands": ["mkdir -p cargo/vendor"]}
if mkdir_entry not in sources:
    idx = next((i for i, s in enumerate(sources) if s.get("type") == "shell"), len(sources))
    sources.insert(idx, mkdir_entry)
json.dump(sources, open(path, "w"), indent=4)
PY
