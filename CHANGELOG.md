# Changelog

Every change to this repository gets an entry here (newest first).
What works and what is planned lives in [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md);
this file only records what changed and when.

## 2026-12-01

- Added `HANDOFF-PROMPT.md`: a paste-in prompt so another coding agent can continue the project.
- Added identical agent rule files `CLAUDE.md`, `AGENTS.md` and `.junie/guidelines.md`
  (changelog entry after every change, no secrets, no commit/push without the owner's OK).
- Added this `CHANGELOG.md`.
- `.gitignore`: ignore `/DEV-CHEATSHEET.md`, a local-only notes file kept outside version control.
- No code changes. Verified on code commit `db31fee`: `cargo check --workspace --all-targets`
  finished with 0 warnings and 0 errors; `cargo test --workspace` passed 181 tests, 0 failed, 0 ignored.

## History before this file (reconstructed from `git log`, 2026-11-30)

These entries were written afterwards from commit messages, not recorded at the time.

- `db31fee` Add a build cache cleanup script (`tools/clean-build-cache.sh`, README "Disk space").
- `64a5100` Map: share the render thread code; README lists the M key.
- `f1edb97` Island map (M): biomes, roads, hostile ruins, trading posts, player marker.
- `9a00d1d` Rain barrel (fills in rain) and large wooden box (36 slots).
- `f6ff748` Village traders and trading posts (scrap-based offers).
- `fab78f4` Tundra and autumn woodland biomes; mushrooms.
- `6b7c48b` Big worlds: 4 km integration test and measurements.
- `c95561d` Version the world generator in saves (`WORLDGEN_VERSION`).
- `c64acde` Fix clippy lint in the half wall test.
- `84810d4` Half wall building piece.

Earlier history: see `git log`.
