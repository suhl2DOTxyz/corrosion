# Changelog

Every change to this repository gets an entry here (newest first).
What works and what is planned lives in [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md);
this file only records what changed and when.

## 2026-12-02

- **Blender-authored model pass.** Generated all 67 built-in inventory-item meshes, 36 building
  piece/tier meshes, 13 deployable meshes (the tool cupboard has its own model), 76 natural-object
  variants, and 17 animated actor parts for wildlife, NPCs and survivors. Added reproducible scripts
  under `tools/models/`, editable `.blend` catalogs, and tagged OBJ files embedded by the client;
  Blender preview paths are project-relative and contain no local home directory. Natural-object
  LOD1/2 remain procedural. First-person, remote-held and dropped items use their
  item models. Fixed the map loading panel to refresh after asynchronous rendering and made the
  autotest wait for the real map image before screenshotting. Full gameplay autotest completion is
  not claimed because the background run ended without a final result line. Verified: 238 workspace
  tests pass; workspace Clippy with warnings denied is clean.

- **Blender-authored tool cupboard.** Replaced the procedural cabinet with an original low-poly
  model with separate wooden planks, iron straps and hinges, a lock, raised lettering, and mounted
  hammer and saw. Editable source: `assets/models/tool_cupboard.blend`; reproducible authoring and
  OBJ export: `tools/models/tool_cupboard.py`; the game embeds `assets/models/tool_cupboard.obj` and
  maps its material tags to existing texture surfaces. Parser tests check geometry, bounds, surface
  assignments and malformed indices/materials. Verified: `cargo test --workspace` (214 passed),
  workspace Clippy with warnings denied, and a background game build/run screenshot at
  `target/tool-cupboard-blender-autotest/08_base_day.png`. The longer autotest ended after its trader
  screenshot without a final summary, so that run is not counted as a full autotest pass.

- **Object texture tiling reduction.** Nearby textured objects now blend a rotated, broader-scale
  sample into the existing detail map to soften obvious repetition on bark, wood and stone. The
  extra texture read is disabled on Low quality, plain surfaces and beyond 55 m. Verified:
  `cargo test -p corrosion_client --lib` (42 passed), Clippy with warnings denied, and
  `git diff --check`. Not visually inspected; no game window was launched.

- **Procedural character model pass.** Rebuilt deer, wolves, bears and remote survivors in Rust
  without Blender: rounded low-poly bodies, tapered limbs, clearer faces, hands, muzzles, ears and
  antlers; reused existing fur/cloth textures and shared-mesh rendering. Dropped-item visuals now
  use a rounded pack mesh too. Added mesh-finiteness, index, attribute and surface tests. Verified:
  `cargo test --workspace` (229 passed) and
  `cargo clippy --workspace --all-targets -- -D warnings` clean. Not visually inspected: no
  isolated virtual display runner was available, and no foreground game was launched.

## 2026-12-01

- **Developer workflow.** CORROSION GUI/autotest launches are run as background processes, not in
  the foreground, to avoid taking over the developer's session; runs are allowed to exit before
  any idle GUI remains.

- **1080p Low performance verified for normal gameplay.** The full release autotest with 31
  screenshots measured 55.4 FPS average / 25.9 FPS p5; the same full 1920×1080 Low route with
  `CORROSION_AUTOTEST_NO_SCREENSHOTS=1` passed every check at 53.5 FPS average / 31.3 FPS p5,
  meeting the 30 FPS target. Screenshot readbacks account for the capture-heavy test's p5 drop.
  Client defaults were restored; no GUI remains running.

- **Harvest weakpoints.** Trees and mineable rocks have eight stable, rotating target locations; a
  server-confirmed hit within 0.28 m doubles tool damage. The current index is saved in `NodeStates`,
  included in the world snapshot and broadcast after every hit (protocol v9). Markers appear only
  after a hit: red Xs on tree trunks, white glints on rocks. Verified by a real-UDP test (weak vs
  normal damage and late-join synchronization), 210 workspace tests and clean Clippy. The focused
  visual autotest confirms hidden-before/visible-after behavior; inspected
  `target/weakpoint-glint-final/02_weakpoint_tree.png` and
  `target/weakpoint-glint-final/04_weakpoint_rock_glint.png`. Ray hits are projected through the
  forgiving interaction collider to the true surface before matching. Tree X anchors follow the
  rendered trunk radius (including the cactus collider offset) to avoid visible gaps.

- **Rain-fed berry, mushroom and hemp farming.** Added server-authoritative seeds/spores, four-stage
  crop growth, species-specific harvest rewards and staged planter meshes. Save v7 persists all
  crop kinds; protocol v11 carries them to clients. Unit tests cover dry/wet growth for all species,
  rewards and atomic harvest; real-UDP integration covers seed validation, planting all three crops
  and crop persistence across restart. The 120 s
  farming-only autotest reaches maturity, harvests the rewards, and visually verifies the seedling,
  ripe fruit and empty planter (`target/farming-harvest-final3/`). The full updated autotest passes at
  1600×900 Medium (31 screenshots, 40.0 FPS average, 30.3 FPS p5); 1080p Low is 55.4/25.9, with
  the 5th percentile below the 30 FPS target. Broader crop variety/balance and Low-preset profiling
  remain follow-ups. The first
  graphical run exposed autotest sites that were too sloped or blocked by natural objects; the
  site selector now checks both elevation and the local 5 m placement footprint before choosing.
  The base step no longer silently falls back to the player's obstructed starting position when
  Grassland has no suitable site; it can select another open-land biome and asserts a valid target.
  The foundation preview was also being aimed from the center of the site at a nearby obstruction;
  the scripted player now stands at the clear site's edge and looks inward. The multi-piece base
  sequence now approaches from both sides and spaces placement requests within the server's 6 m range.
  The base autotest selects a clear, flat site and builds the shelter from within the server's 6 m
  range; the cupboard support ray ignores deployables. Farming-only run verifies planting and a
  120 s rain-fed growth/harvest cycle (6 berries + 2 seeds). The full updated autotest passes at
  1600×900 Medium: 31 screenshots, 40.0 FPS average, 30.3 FPS p5. The ripe-fruit mesh has since
  been revised, so its final visual screenshot is pending.

- **Local server operator console.** Dedicated-server stdin accepts `help`, `status`, `players`,
  `save`, `kick <client-id>`, `announce <message>` and graceful `shutdown`; kick waits briefly
  after sending its notice. Verified: all 204 workspace tests and Clippy pass; a real piped-stdin
  smoke test exercised help/status/players/announce/save/shutdown and confirmed the save file.
  README documents that identities are not authenticated and cheats must stay disabled on public servers.

- **1080p Low performance verified.** Release build on Intel UHD completed the full autotest
  at 1920×1080, Low quality, 400 m draw distance and Low shadows: 60.1 FPS average and
  57.0 FPS at the 5th percentile (VSync on), above the 30 FPS target. Benchmark config was
  isolated and the repository defaults were restored afterward.

- **Autotest recovery.** Release profiling showed that scavengers could kill the scripted
  player before the trader/map/explosion steps, leaving those later checks behind the death
  screen. The trader step now uses the real respawn message when needed and asserts recovery.
  Dropped items bob and rotate with a stable network-ID phase; an in-game autotest checks both
  motions and captures the pickup. Verified: all workspace tests pass, Clippy is clean, and
  the full autotest passes (53.9 FPS average, 27.8 FPS 5th percentile); inspected screenshot.

- **Dropped-item persistence.** Save format v3 now retains each ground stack, position and
  remaining world-clock lifetime; unexpired drops are restored before clients connect, while
  v1/v2 saves migrate with no drops. A real-UDP restart regression test was confirmed failing
  before the fix and passing after it. Verified with the workspace suite and Clippy.

- **Shallow water and shoreline foam.** `water.rs` bakes a 1024² depth map on a background
  thread per world; `water.wesl` uses it for turquoise shallows and animated surf foam. Added a
  coastal autotest view and retained the baked image when recreating the sea material on re-entry.
  The depth-map test covers offshore, inland and shallow-water values. Verified: clippy clean,
  192 workspace tests pass, and the full autotest passes; coastal screenshot visibly shows foam.
  Updated the local cheatsheet's crate map to include the existing `corrosion-master` binary.

- **Walls shield building pieces from blasts.** A piece only takes explosive damage when no
  other piece is between it and the charge (`Shape::closest_point` in
  `corrosion_world::collision`, used by `server/combat.rs`). The explosives integration test
  now has a second room behind the wall and checks it stays untouched (verified to fail
  without the change).

### Earlier: master server

- **Internet server list.** New `corrosion-master` binary and `corrosion_network::master`
  protocol (heartbeats verified by querying the server back; padded requests, small replies,
  per-IP limits). `server.toml` `master_servers`, `client.toml` `[browser] master_servers`.
  Fixed embedded servers reporting the configured instead of the bound port.
  New integration test `master_server_lists_only_verified_servers`; README section.
  HANDOFF-PROMPT.md crate table mentions the new binary.

### Earlier: name tags

- **Name tags and held items for other players.** New `crates/corrosion_client/src/nametags.rs`
  (tags within 28 m, hidden behind terrain/trees/walls); `remote.rs` draws the held item in
  the right hand; `viewmodel::HeldMeshes` is now a shared resource. Autotest checks both
  with an injected second player. Smoke from explosions toned down (lighter, smaller).
  Verified: clippy 0 warnings, 187 tests pass, autotest all checks passed.

### Earlier: explosives

- **Explosive charges.** New `explosive_charge` (research-locked workbench recipe): thrown
  with left click, sticks where it lands and explodes after 5 s (300 damage, 4 m radius).
  New `DamageKind::Explosive` (1/3/8 charges for wood/stone/metal walls); walls shield
  players and animals. Protocol v7 (`ChargeThrown`, `ChargeStuck`, `Explosion`).
  Client: `explosives.rs` (charge, flash, fireball, smoke, camera shake), recorded explosion
  sound (2 more CC0 files). `Shape::distance_to` in `corrosion_world::collision`.
  Tests: unit tests for charges and shape distances, integration test
  `explosive_charges_breach_stone_but_not_through_walls`, autotest throws one.
  Verified: clippy 0 warnings, 187 tests pass, autotest all checks passed.

### Earlier: recorded sounds

- **Recorded sound effects.** 27 of 30 effects and all 6 ambient loops now use recorded
  CC0 audio (Freesound and Kenney; 69 OGG files, 3.7 MB, embedded in the binary).
  New `tools/sounds/build_sounds.py` (download, CC0 check, cutting, looping, loudness matching),
  generated `crates/corrosion_client/src/audio/recorded.rs`, credits in `assets/sounds/SOURCES.md`
  and `CREDITS.md`. New test decodes every recording with Bevy's decoder.
  Verified: clippy 0 warnings, tests pass, autotest all checks passed. Not checked by ear.

### Earlier: tool cupboard

- **Tool cupboard and team authorisation.** New `tool_cupboard` deployable (500 wood,
  25 metal fragments). It stands on a floor of a building you are authorised on (one per
  building); pressing E on it adds you to that building's authorisation list or removes you.
  Authorised players can build, upgrade, demolish and open doors there.
  Files: `gameplay/deployables.rs`, `server/structures.rs`, `client/interaction.rs`,
  `client/structure_models.rs`, `client/autotest.rs`, `assets/data/{items,recipes}.ron`.
  New integration test `tool_cupboard_authorises_friends_on_a_base`.
- `DEVELOPMENT_STATUS.md`: refreshed the header and build status, added the cupboard,
  removed the matching known issue and rewrote the stale "Next tasks" list.
- Verified: clippy 0 warnings; `cargo test --workspace` 182 passed, 0 failed; autotest all checks passed.

### Earlier on 2026-12-01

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
