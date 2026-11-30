#!/usr/bin/env bash
# Frees disk space in target/ without throwing away the compiled dependencies
# (Bevy & co. take the longest to rebuild).
#
# Cargo never deletes old build artifacts: every change of features, test or
# lint mode writes a fresh 150-300 MB copy of our crates and keeps the old one,
# and the incremental cache grows with every rebuild. This removes both; our
# own crates then rebuild in about a minute.
#
#   ./tools/clean-build-cache.sh        # debug and release
#   cargo clean                         # everything (next build ~10-20 min)
set -euo pipefail
cd "$(dirname "$0")/.."
before=$(du -sm target 2>/dev/null | cut -f1 || echo 0)
for prof in debug release dist; do
    [[ -d "target/$prof" ]] || continue
    rm -rf "target/$prof/incremental"
    for dir in "target/$prof/deps" "target/$prof/examples"; do
        [[ -d "$dir" ]] || continue
        find "$dir" -maxdepth 1 \( -name 'corrosion*' -o -name 'libcorrosion*' -o -name 'server_integration*' \
            -o -name 'eos_*' -o -name 'icon_sheet*' -o -name 'sound_preview*' -o -name 'worldmap*' \) -exec rm -rf {} +
    done
done
after=$(du -sm target 2>/dev/null | cut -f1 || echo 0)
echo "Freed $(( (before - after) / 1024 )) GB (target/ is now $(du -sh target | cut -f1))."
