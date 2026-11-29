# CORROSION — Development Status

_Last updated: 2026-11-30 (Phases 1–4 complete, networking foundation of Phase 6 in place)_

## Build status

| Check | Result |
|---|---|
| `cargo build` | ✅ clean, no warnings |
| `cargo test --workspace` | ✅ 112 tests pass (incl. two real-UDP client/server integration tests) |
| `cargo clippy --workspace --all-targets` | ✅ 0 warnings |
| `corrosion --autotest DIR` | ✅ all 22 end-to-end checks pass; ~57–59 FPS avg (vsync), 5th pct 30–44 FPS, Intel UHD, debug build, medium preset |
| `corrosion-server` | ✅ listens on UDP, Ctrl+C performs a graceful save and exit |

## Environment used

- CachyOS (Arch), kernel 7.3, Wayland; Rust 1.98.1 (MSRV 1.97, required by Bevy 0.20)
- Intel i7-13620H, Intel UHD graphics (Vulkan via Mesa ANV), 16 GB RAM

## Dependencies

| Crate | Version | Used by |
|---|---|---|
| bevy | 0.20.1 (client: `3d`,`ui`,`audio`,`wav`; server: `std`,`multi_threaded`,`bevy_log`) | client, server |
| bevy_renet / renet / renet_netcode | 6.0.0 / 2.0.1 / 2.0.1 | network, client, server |
| postcard | 1.2 | wire format |
| ron | 0.12 | data files, saves |
| toml | 1 | configuration |
| glam | 0.33 (must match bevy_math) | logic crates |
| serde | 1 | everything |
| ctrlc | 3.5 | dedicated server signal handling |

Note: `bincode 3.0.0` is a tombstone release; do not use it.

## Completed

### Phase 1 — Foundation ✅
Workspace, Bevy app, window from settings, procedural chunked terrain (4 LODs),
first-person controller (walk/sprint/crouch/jump/swim/slopes/steps), camera smoothing,
lighting, fog, sea, menus, settings persistence, debug overlay, screenshots.

### Phase 2 — Playable world ✅
- Deterministic objects per chunk (`corrosion_world::objects`): 8 tree kinds, bushes,
  berry bushes, hemp, boulders, stone/metal/sulfur nodes; biome flora tables.
- Procedural low-poly model library (4 variants × 3 LODs), per-chunk merged meshes.
- Collision with objects; ray casts identify hit objects.
- Server-authoritative gathering, node health and depletion, timed respawn (`assets/data/nodes.ron`).

### Phase 3 — Survival gameplay ✅
- `corrosion_items`: data-driven items (`assets/data/items.ron`, 53 items) and recipes
  (`assets/data/recipes.ron`), inventories (stack/split/move/swap/wear rules), crafting
  queue with refund on cancel. Data is compiled in; servers may override via `data_dir`.
- `corrosion_gameplay::survival`: health, food, water, stamina, felt temperature (clothing
  insulation, wetness, night cooling), bleeding, starvation, heal-over-time, fall damage.
- Client UI: HUD (vitals, hotbar, prompts, node health bar, gain feed, notices, crafting
  progress), inventory screen (equipment, grid, hotbar, item details, drag & drop,
  right-click use/equip, shift quick-move, ctrl split, drag-out drop), crafting panel.
- Procedural item icons (`corrosion_client::icons`), Barlow font (OFL) embedded.
- Interaction: swing (LMB) with tool cooldowns, E interact (pick up items/plants, drink water),
  G drop, hotbar keys/wheel. Death screen + respawn with starter kit; items dropped on death.
- Settings menu (display, graphics, audio, mouse, key rebinding) — all options work.

### Phase 4 — Building ✅
- `corrosion_gameplay::building`: per-building 3 m grid with typed slots (cell floor, cell
  volume, edge, corner); pieces Foundation, Floor, Wall, Doorway, Window, Roof, Stairs, Pillar;
  tiers Twig/Wood/Stone/Sheet Metal with costs and health; snapping from the aim point;
  validation (support, occupancy, ownership, 18 m building block, terrain depth, obstruction by
  trees/rocks/players/deployables); structural stability (vertical −10, cantilever ×0.5,
  < 5% collapses, cascading removal); collision shapes (doorways/windows have real openings,
  roofs and stairs are ramps). 10 unit tests.
- `corrosion_gameplay::deployables`: storage box (18 slots), workbench (station within 4 m),
  campfire (cooking, heat 18 °C), furnace (smelting ore, charcoal), sleeping bag (respawn point,
  2 min cooldown), wooden/metal doors (owner-only, hinged, collision when closed).
- `corrosion_gameplay::structures`: shared collision index + ray casts identifying pieces /
  deployables; shared obstruction test.
- Server: Build/Upgrade/Demolish/Rotate (building plan / hammer required), Deploy, doors,
  container sessions with range checks, burning/smelting ticks, crafting stations, campfire
  warmth, sleeping-bag respawn. Saves v2 (buildings + deployables), v1 saves migrate.
- Client: piece/deployable meshes per tier (sticks, planks, bricks, rusty sheets), live ghost
  preview (green/red) using the shared validation, R rotate, RMB piece menu, hammer menu,
  container screen (drag & drop + shift-click between container and inventory, light fires),
  door animation, fire flames + point lights, respawn-at-bag buttons, chat input (Enter, `/`).
- Integration test `build_lock_and_persist_a_base`: builds over UDP, stranger is refused by
  the door, owner opens it, base and door survive a server restart.

### Phase 6 groundwork (done early, by design) ✅
- `corrosion_network`: renet channels, postcard messages, connect-token user data.
- `corrosion_server`: headless Bevy ECS server, dedicated binary `corrosion-server` and
  `EmbeddedServer` for single player. Movement validation (speed, rise, terrain, penetration,
  bounds) with rate-limited corrections, flood protection, per-server identity keys,
  interest-managed replication (players 450 m, dropped items 90 m) at 15 Hz,
  autosave + graceful shutdown, versioned crash-safe RON saves with backup and migration hook.
- Client: connect flow (single player or direct IP), snapshot interpolation of remote players
  (animated low-poly figures) and dropped items, disconnect handling.

## Current architecture

See `docs/ARCHITECTURE.md`. Crate graph:
`shared ← world ← items ← gameplay ← network ← server ← client ← corrosion (bin)`.
Single player = embedded server + loopback UDP, so every feature is multiplayer by construction.

## Important files

| File | Purpose |
|---|---|
| `crates/corrosion_world/src/generator.rs` | Height, climate, biomes, spawn points |
| `crates/corrosion_world/src/objects.rs` | Object placement, ObjectId, colliders |
| `crates/corrosion_world/src/store.rs` | ObjectStore cache, WorldCollision + raycast |
| `crates/corrosion_gameplay/src/{movement,survival,gathering}.rs` | Core rules |
| `crates/corrosion_items/src/{def,inventory,crafting}.rs` | Item system |
| `crates/corrosion_network/src/lib.rs` | Protocol |
| `crates/corrosion_server/src/{net,players,world,persistence}.rs` | Server |
| `crates/corrosion_server/tests/server_integration.rs` | Real-UDP end-to-end test |
| `crates/corrosion_client/src/net.rs` | Client connection + movement sending |
| `crates/corrosion_client/src/game_state.rs` | Client mirror of authoritative state |
| `crates/corrosion_client/src/{hud,inventory_ui,slots,icons}.rs` | UI |
| `crates/corrosion_client/src/{terrain,objects,models,environment,remote}.rs` | Rendering |
| `crates/corrosion_client/src/autotest.rs` | Automated end-to-end smoke test |
| `assets/data/{items,recipes,nodes}.ron` | Game data |

## Known issues / limitations

- Building pieces cannot be damaged yet (raiding arrives with combat in Phase 5).
- Each building piece is its own entity (batched by Bevy); very large bases may need merged meshes.
- No tool cupboard / team authorisation UI yet: only the building's creator is an owner.
- Ground uses one tiling detail texture; a proper terrain shader is planned (Phase 7).
- Sky is a flat colour (no gradient/sky dome); no audio yet (Phase 7).
- Remote players have no name tags or held-item models yet.
- Server logs printed before the log plugin starts (world load messages) are not shown.

## Next tasks (Phase 5 — Combat and AI)

1. Melee hits on players (server ray vs player capsules, damage minus armour protection,
   bleeding chance, PvP toggle), on wildlife and on building pieces/deployables (raiding:
   damage by tool vs tier, piece destruction with collapse).
2. Ranged: bow + arrows and scrap pistol: server-simulated projectiles (gravity, travel time),
   ammo in magazine, reload (R), durability.
3. Wildlife (`corrosion_gameplay::ai`): deer, rabbit (passive, flee), wolf (hostile, packs),
   bear (defensive/hostile); state machine idle/roam/flee/chase/attack/return, ticked at
   reduced rates by distance to players; spawning per biome with caps; corpses harvestable for
   raw meat, leather, bone fragments, animal fat (bone knife bonus).
4. Client: remote animal rendering (low-poly models + simple animation), hit markers, damage
   feedback, view-model swing animation, ammo HUD.
5. Recipes: spears, bow, arrows, cleaver, pistol + rounds, hide clothing, bone helmet, low grade fuel.

Later phases: multiplayer polish/server browser (6), audio/weather/terrain shader/settings
polish (7), expansion (8).

## Commands to resume

```sh
cd ~/Documents/corrosion
cargo build                                  # debug build (deps optimised)
cargo test --workspace                       # 112 tests incl. UDP integration tests
cargo clippy --workspace --all-targets
cargo run                                    # play
./target/debug/corrosion --autotest /tmp/at  # end-to-end checks + screenshots, exit code = result
cargo run -p corrosion_server --bin corrosion-server -- --config config/server.toml
cargo run -p corrosion_world --release --example worldmap -- 1337 2048 map.ppm
```
