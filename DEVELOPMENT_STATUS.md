# CORROSION — Development Status

_Last updated: 2026-12-02 (Phases 1–8 complete; Blender-authored inventory, building and world models)_

## Build status

| Check | Result |
|---|---|
| `cargo build` | ✅ clean, no warnings |
| `cargo test --workspace` | ✅ all 238 tests pass (incl. 17 real-UDP client/server integration tests) |
| `cargo clippy --workspace --all-targets` | ✅ 0 warnings |
| `corrosion --autotest DIR` | ✅ Last completed full run passed at 1600×900 Medium (40.0 FPS avg, 30.3 p5) and 1920×1080 Low. The latest Blender-model run produced 28 screenshots, including the map and wildlife, but ended before its final result line; completion is unconfirmed. |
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
- Deterministic objects per chunk (`corrosion_world::objects`): 19 kinds including trees,
  bushes, berry bushes, hemp, desert plants, mushrooms, boulders and ore nodes; biome flora tables.
- Blender-authored close-range LOD0 models: four variants for all 19 kinds (76 models). LOD1/2
  remain procedural and chunk meshes remain merged. Editable source `assets/models/world_objects_catalog.blend`,
  authoring script `tools/models/world_objects.py`; all models stay below 3,000 vertices.
- Collision with objects; ray casts identify hit objects.
- Server-authoritative gathering, node health and depletion, timed respawn (`assets/data/nodes.ron`).
- Tree and rock weakpoints: eight stable surface locations rotate after each hit; a confirmed hit
  deals 2× gather damage. The marker index is saved in `NodeStates`, sent in world state and
  broadcast to clients (current protocol v11). Markers appear only after a hit: red Xs on trunks, small
  white glints on rocks.
- Real-UDP test verifies doubled weakpoint damage, normal damage at the previous marker, and the
  current marker index for both a connected client and a late joiner; a unit test covers rock damage.
  Focused visual autotest checks hidden-before/visible-after behavior and captures both marker styles.

### Phase 3 — Survival gameplay ✅
- `corrosion_items`: data-driven items (`assets/data/items.ron`, 67 items) and recipes
  (`assets/data/recipes.ron`), inventories (stack/split/move/swap/wear rules), crafting
  queue with refund on cancel. Data is compiled in; servers may override via `data_dir`.
- `corrosion_gameplay::survival`: health, food, water, stamina, felt temperature (clothing
  insulation, wetness, night cooling), bleeding, starvation, heal-over-time, fall damage.
- Client UI: HUD (vitals, hotbar, prompts, node health bar, gain feed, notices, crafting
  progress), inventory screen (equipment, grid, hotbar, item details, drag & drop,
  right-click use/equip, shift quick-move, ctrl split, drag-out drop), crafting panel.
- Procedural item icons (`corrosion_client::icons`), Barlow font (OFL) embedded.
- Blender-authored low-poly models for all 67 built-in item IDs. One embedded tagged OBJ catalog is
  shared by first-person, remote-held and dropped-item views; the model meshes use the same
  texture-surface shader as the rest of the world. Source: `tools/models/item_catalog.py` and
  `assets/models/item_catalog.blend`.
- Interaction: swing (LMB) with tool cooldowns, E interact (pick up items/plants, drink water),
  G drop, hotbar keys/wheel. Death screen + respawn with starter kit; items dropped on death.
- Settings menu (display, graphics, audio, mouse, key rebinding) — all options work.

### Farming foundation ✅
- Data-driven `planter_box`, `berry_seed`, `mushroom_spore` and `hemp_seed`; plant a seed/spore in an
  outdoor planter. Rain supplies moisture; three crops advance through four visible stages and yield
  their resources plus replacement seeds/spores. Growth, moisture, crop kind and stage are server-authoritative.
- Crop state is part of the planter deployable and persists in save v7; protocol v11 carries all crop
  kinds in the deployable state. Tests cover wet/dry growth for all species, species rewards, atomic
  harvest capacity, seed selection, and restart persistence of berry, mushroom and hemp crops.
- Client has procedural planter, berry-vine, mushroom-cap and hemp-leaf meshes. The 120 s farming-only
  test verifies berry stages 1–3 and harvests 6 berries plus 2 seeds; ripe fruit/empty planter captures
  were visually reviewed. More crop varieties and balance remain follow-ups.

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
  2 min cooldown), wooden/metal doors (owner-only, hinged, collision when closed), and planter box.
- `corrosion_gameplay::structures`: shared collision index + ray casts identifying pieces /
  deployables; shared obstruction test.
- Server: Build/Upgrade/Demolish/Rotate (building plan / hammer required), Deploy, doors,
  container sessions with range checks, burning/smelting ticks, crafting stations, campfire
  warmth, sleeping-bag respawn. Saves v7 (buildings, deployables, unexpired dropped items, crop
  states and node weakpoint positions); older v1–v6 saves migrate with missing fields defaulted.
- Client: Blender-authored meshes for all 9 building piece types at all 4 tiers and 13 deployables
  (the tool cupboard has its own detailed Blender model); source `tools/models/structures.py`,
  editable catalog `assets/models/structures_catalog.blend`. Live ghost
  preview (green/red) using the shared validation, R rotate, RMB piece menu, hammer menu,
  container screen (drag & drop + shift-click between container and inventory, light fires),
  door animation, fire flames + point lights, respawn-at-bag buttons, chat input (Enter, `/`).
- Integration test `build_lock_and_persist_a_base`: builds over UDP, stranger is refused by
  the door, owner opens it, base and door survive a server restart.

### Phase 5 — Combat and AI ✅
- `corrosion_gameplay::combat`: hit zones (head ×1.6, legs ×0.75), armour, bleeding, structure
  damage by tier (melee barely scratches stone/metal), projectile ballistics, weapon spread.
- `corrosion_gameplay::ai`: deer, rabbit (passive), wolf (hostile), bear (defensive); idle/roam/
  flee/chase/attack/return state machine; crouching halves detection; per-biome spawn weights.
- Client actors use Blender-authored, surface-tagged meshes while preserving the existing animated
  body/limb transforms: deer, rabbit, wolf, bear, trader, scavenger, and five survivor parts.
  Editable source `assets/models/actor_catalog.blend`, generator `tools/models/actors.py`; dropped
  loot keeps its separate pack mesh. Actor catalog structure, indices, tags and bounds have unit tests.
- Server: one combat system for melee + ranged + projectiles (sub-stepped, server simulated),
  reload, ammo, durability; hits resolve against terrain, objects, structures, players, animals and
  corpses; kill attribution; death drops a lootable bag; wildlife population manager (spawns out of
  sight, sleeps animals > 350 m from players, thinks 4 Hz near / 0.5 Hz far); animal attacks;
  harvestable corpses (bone knife best); `/spawn deer|rabbit|wolf|bear` admin command.
- Client: animated low-poly animals and corpses, first-person held item on its own camera layer,
  torch light (local and remote), arrow/bullet tracers, hit marker, directional damage vignette, R reload.
- Recipes: spears, hunting bow, arrows, cleaver, scrap pistol, pistol rounds, scrap chestplate, fuel.
- Integration test `combat_pvp_ranged_and_hunting`.
- Dev toggles for A/B profiling: `CORROSION_PERF_NO_VIEWMODEL`, `CORROSION_PERF_NO_ANIMALS`.

### Phase 6 groundwork (done early, by design) ✅
- `corrosion_network`: renet channels, postcard messages, connect-token user data.
- `corrosion_server`: headless Bevy ECS server, dedicated binary `corrosion-server` and
  `EmbeddedServer` for single player. Movement validation (speed, rise, terrain, penetration,
  bounds) with rate-limited corrections, flood protection, per-server identity keys,
  interest-managed replication (players 450 m, dropped items 90 m) at 15 Hz,
  autosave + graceful shutdown, versioned crash-safe RON saves with backup and migration hook.
- Client: connect flow (single player or direct IP), snapshot interpolation of remote players
  (animated low-poly figures) and dropped items (gently bobbing and spinning), disconnect handling.
- Dropped items retain their stack, position and remaining world-clock lifetime across server
  restarts; restoration happens before clients connect. Save v7 migrates v1–v6 with an empty
  ground-item list. Real-UDP integration test covers the drop → shutdown → restart → replication
  path; expired and invalid records are ignored.
- Dedicated server has a local stdin operator console: `status`, `players`, `save`, `kick
  <client-id>`, `announce <message>` and graceful `shutdown`. Kick notices are sent before
  disconnect. This is local-only; client identities remain unauthenticated by the current
  transport, and `allow_cheats` must remain false on public servers.

### Visual pass ✅
- Terrain shader (`crates/corrosion_client/src/shaders/terrain.wesl`, embedded in the binary):
  `ExtendedMaterial<StandardMaterial, TerrainExtension>` with detail at four scales (0.7 m, 3.5 m,
  23 m, 140 m) to hide tiling, triplanar rock strata on cliffs, glossier wet sand at the waterline.
- Grass near the camera (`grass.rs`): shadowless merged blades per chunk, biome-dependent density
  and colour, cleared under buildings; radius 0 / 48 / 72 / 100 m by quality preset.
- Per-instance colour variation for trees, plants and rocks.
- Item icons: outlines, diagonal lighting, part seams, drop shadow
  (`cargo run -p corrosion_client --example icon_sheet -- icons.ppm` renders a review sheet).
- Measured on an idle machine after these changes: 57 FPS avg (vsync-capped), Intel UHD, debug build.

### Phase 7 — Audio ✅
- `corrosion_client::audio::synth`: offline synthesiser (noise, oscillators, filters, envelopes,
  seamless loops, WAV encoding). `audio::library`: 29 effects (with variants) and 5 ambient loops,
  all generated at startup in ~0.1 s. No audio files; missing audio devices never break the game.
- Spatial playback with per-sound audible ranges (rodio attenuates 1/d², compensated with
  `SpatialScale`), random pitch variation, settings categories (master/effects/ambient/UI).
- Triggers: footsteps by surface (grass, sand, snow, hard floors/rock, water), landing, swings,
  chopping / mining / rustling by node class, pickups, hits, hurt, death, bow and pistol shots
  (spatial, for every player), doors, building, crafting done, eating, UI clicks / open / close,
  wolf howls and bear growls; ambient wind (altitude, exposure), birds (day, forests),
  crickets (night), waves (near the coast), crackling fires (spatial loops).
- `cargo run -p corrosion_client --example sound_preview -- out_dir` writes every sound as WAV.

### Phase 7 — Realistic textures ✅
- Terrain: six photographic CC0 layers from ambientCG (grass, forest floor, sand, rock, snow, mud;
  1024² colour + 512² normal maps) in texture arrays with full mip chains and 8× anisotropic
  filtering. `corrosion_world::terrain` writes per-vertex layer weights (biome mix, snow line,
  cliffs) into UV0/UV1/colour alpha; `terrain.wesl` samples only layers with weight, uses
  triplanar projection for rock, a rotated second sample against tiling, normal maps on flat
  ground and wet roughness at the waterline.
- Objects, buildings, deployables, animals, players and held items: `MeshBuilder` now emits
  box-projected UVs (metres, model space) and a `Surface` id per triangle (bark, wood, stone,
  metal, foliage, cloth, hide). `surface.wesl` multiplies vertex colours by mean-normalised
  photographic detail maps and applies normal maps with a derivative-based tangent frame (no
  tangent attribute). Wood grain follows each plank's long axis. A rotated, broader-scale albedo
  sample now softens texture repetition on nearby textured objects (off on Low quality and beyond
  55 m). Fur is a procedural texture.
- `tools/textures/build_textures.py` regenerates every texture from the ambientCG downloads
  (grading, normalisation, procedural fur). Textures are embedded in the binary (~3.4 MB).
- Cost measured in the autotest: ~50–51 FPS avg vs ~52–56 before (busy machine, debug build).

### Phase 7 — Weather and sky ✅
- `corrosion_gameplay::weather`: clouds, rain, fog, wind and storm intensity. Natural weather is a
  pure function of (seed, world age, hour) — fronts every ~15 min, ~45 % clear, ~15 % rain,
  a few % storms, fog mostly on calm mornings — so it needs no saving. Server smooths towards
  it (30 s; 2 s for `/weather` overrides) and replicates it in snapshots (protocol v4).
- Gameplay: weather cools the air (clouds, rain, wind chill); rain wets players unless a roof is
  overhead (server raycast against structures), snow wets less, deserts stay dry. Fixed the
  survival model so steady rain out-wets drying.
- `sky.rs` + `sky.wesl`: sky dome with zenith/horizon gradient (horizon = fog colour, same
  tonemapping as lit surfaces, so terrain melts into the sky), sun disc and glow, moon, stars,
  procedural cloud layer drifting with the wind with sun-side shading and silver linings;
  fog/rain haze hides the sky; lightning lights the clouds.
- `weather.rs` + `rain.wesl`: rain streaks / snowflakes on three camera-centred cylinders
  (slanted by wind, hidden under roofs, one layer on Low quality), wet terrain and objects
  (darker, glossier), lightning flashes with thunder delayed by distance, rain/wind ambience,
  birds and crickets fall quiet in the rain. Overcast dims the sun and flattens the light;
  fog and rain pull the distance fog in (down to ~45 m in thick fog).
- Autotest: storm, wetness, lightning, fog, sunset, night sky and snowfall checks + screenshots.
- Wind sway (`sway.wesl`, the object material's vertex shader): trees and plants bend with
  height-based weights (UV1.y), leaves flutter, grass tips sway; amplitude and direction follow
  the weather's wind (gentle breeze to storms). Shadows stay still (default shadow vertex shader).
  Verified by diffing two storm frames 0.6 s apart (canopy and grass move, ground does not).
- Sea (`water.rs` + `water.wesl`, ExtendedMaterial so PBR glints, shadows and fog still apply):
  four deep-water swell waves (dispersion-correct speeds) leaning with the wind plus two
  drifting noise ripple layers, Fresnel opacity, sky reflection from the sky dome colours,
  choppier and duller in storms, waves fade with distance to avoid shimmer. A 1024² depth
  map is baked off-thread per world: shallows turn turquoise and animated, noise-broken surf
  bands and a waterline edge add foam; the coastal autotest captures an open-sea view. The
  completed map is reused if the same world is re-entered.
- Measured in the autotest: ~46–48 FPS avg (includes a heavy storm; busy machine, debug build).

### Multiplayer hosting ✅
- "Friends can join" setting hosts the single-player world on UDP 28015 (LAN, port forwarding
  or playit.gg); admin commands are off while hosting.

### Optimisation pass (release build, idle machine) ✅
- Release autotest ≈ 47.6 FPS avg (Medium, 1600×900, Intel UHD): GPU-bound, same as debug.
  A/B switches `CORROSION_PERF_NO_SKY / NO_WATER / NO_RAIN`: sky ≈ 1.6 FPS, water ≈ 0.5, rain ≈ 0.4.
- Normal maps skipped where invisible (terrain > 150 m, objects > 70 m); Low quality uses
  one sample per terrain layer and no normal maps. Debug autotest 45.8 → 49.2 FPS avg.
- 2026-12-01 release verification: 1920×1080, Low quality, 400 m draw distance, Low shadows,
  VSync enabled. Full autotest passed at 60.1 FPS average / 57.0 FPS 5th percentile, exceeding
  the original 30 FPS 1080p-low target. Screenshot output verified at 1920×1080; config restored.
- Post-feature 1080p Low run passes at 55.4 average / 25.9 p5; turning off sky, rain, water and the
  viewmodel together raises p5 to 37.5 (55.6 average). Profile these toggles individually before
  deciding which Low-preset reductions preserve the most gameplay/visual quality.
- Settings: "Share over EOS" toggle next to "Friends can join".

### Phase 8 — Server browser ✅
- `corrosion_network::query`: info query on UDP game port + 1 (padded 96-byte requests,
  < 3x amplification, 200 answers/s cap); `ServerInfo` (name, motd, players, max, version,
  protocol, world size, EOS join code). Dedicated and hosted servers answer on all
  interfaces; private single player only on loopback.
- Client `browser.rs`: LAN broadcast + direct queries to recently played servers (saved in
  `~/.config/corrosion/servers.toml` after a successful join, resolved off the main thread);
  rows with players, ping, "recent" / "other version"; one click connects.
  `corrosion --servers` opens the list. `CORROSION_MENU_SHOT=file.png` takes an in-engine
  screenshot of the menu for testing.
- Verified: integration test (live player count over the query), real dedicated server listed
  in the client (in-engine screenshot), unicast query from Python. Broadcast discovery could
  not be verified on this machine because ufw drops inbound LAN UDP (documented fix).

### Phase 8 — Ruins, loot crates and scavengers ✅
- `corrosion_world::ruins`: ~10 deterministic sites per 2 km map (outposts, warehouses,
  villages) on dry flat land; broken concrete / brick / rusted-metal walls in every collision
  and ray query; no trees or grass inside; trampled dirt around. Quarter turns only, so
  layouts are bit-identical on client and server. Client renders one textured mesh per site.
- Loot crates (`DeployableKind::LootCrate`, world-owned, indestructible) at every crate spot,
  restocked 10 min after being emptied (`ruin_sites.rs`); loot tables in `gameplay::loot`
  (warehouses richer; rare weapons and armour).
- Scavengers (`Species::Scavenger`, hostile, leash 45 m, roam ≤ 9 m) at every guard post,
  replaced 5 min after death; melee damage; they drop a loot bag instead of a corpse.
- Animals now step onto floors/slabs and steer around walls and trees instead of stopping.
- Dirt roads (`corrosion_world::roads`): minimum spanning tree over the ruins, each link routed
  with A* on a 16 m grid (no water, slope-penalised), Chaikin-smoothed, indexed in a 32 m grid;
  painted as packed dirt with sandy ruts, kept clear of trees, rocks and grass. Default map:
  10 ruins, 9 roads, ~3.8 km, generated in ~50 ms. `worldmap` example draws ruins and roads.
- Tests: ruins deterministic/spread/dry; loot uses real items; scavengers leash home;
  integration test (every crate spot stocked, crate opens with loot, guards replicated and
  attack); autotest visits a ruin and checks crates and guards.

### Phase 8 — Research progression and new weapons ✅
- Scrap (new currency) from ruin crates and scavengers. Research table (crafted at a
  workbench): put an item in slot 1 and scrap in slot 2, press Research to learn its recipe
  (the item is consumed). Research-locked recipes: scrap pistol, pistol rounds, scrap
  chestplate, metal door, crossbow, pipe shotgun, handmade shells; the crafting menu lists them
  dimmed as "locked" with the research cost.
- Crossbow (75 damage bolts, slow reload) and pipe shotgun (8 pellets × 13 damage, 2 shells);
  `RangedDef.pellets`; one gunshot sound per trigger pull. Both can be found in crates.
- New items/recipes are appended (ids are saved with players); protocol v5.
- Tests: research unit test (cost, consumption, refusals), research preview text, loot item
  ids, shotgun integration test (≥ 3 pellets hit at 3 m).
- Half wall building piece (1.2 m, half cost, cap rail): fences and railings; bears no load, so
  floors and walls cannot rest on it (tested).
- Rain barrel (fills at 0.25 L/s in full rain when under the open sky; none in deserts; less
  from snow; E drinks 25 L) and large wooden box (36 slots, workbench). Integration test: a
  barrel fills in a storm and drinking moves water from barrel to player.

### Phase 8 — Bigger worlds ✅
- `world_size` is configurable from 1024 to 8192 m. Measured (release, seed 1337): ruins and
  roads generate in 50 ms (2 km: 10 ruins, 3.8 km of road), 146 ms (3 km: 23 ruins, 9.4 km),
  183 ms (4 km: 40 ruins, 14.9 km); every road routed. A 4 km dedicated server idles at ~2 %
  CPU and answers browser queries; integration test joins a 4 km world, crosses it and finds
  all 90 crates stocked and the far ruin's guards replicated (3.4 s).
- Saves record `WORLDGEN_VERSION`; loading an older world keeps players and buildings but
  resets depleted resource nodes (their ids may name other objects now).

### Phase 8 — New biomes and resources ✅
- Tundra (cold belt below the snowfields: sparse grass with lingering snow patches, dead
  trees, frosted pines, rocks, dry shrubs; wolves; snowfall instead of rain; −5 °C) and
  Autumn Woodland (cool forests: red/orange autumn oaks, yellow autumn birches, pines,
  leaf-litter floor; deer, bears; birdsong). Default map: 4 % each.
- Mushrooms: new forage (dense woodland, swamp, autumn woodland, tundra) → food that also heals.
- `WORLDGEN_VERSION` 3 (older saves reset resource nodes, keep players and buildings).
- Autotest visits both new biomes (9-biome tour).

### Phase 8 — Village traders ✅
- Every fourth ruin is a village trading post (`WORLDGEN_VERSION` 4) with one invulnerable,
  neutral trader (`Species::Trader`) and no scavengers. Look at a trader and press E to
  trade: 12 buy offers (bandages, food, ammo, gunpowder, metal, research table, crossbow,
  armour) and 4 sell offers (cloth, leather, metal, fat) for scrap (`gameplay::trade`;
  a test ensures no offer pair can be traded for profit). Protocol v6.
- Server validates distance (5 m), payment and inventory room; integration test buys
  bandages, checks the trader cannot be hurt and that distant customers are refused.
- Island map (M, rebindable): rendered once per world on a background thread (shaded biomes,
  water depth, roads, red hostile ruins, green trading posts) with a live player marker.
  Test checks sea/land colours and that every ruin is marked; if opened while rendering is still
  underway, the loading panel is replaced automatically once the map image is ready.
- Autotest walks up to a trader and opens the trade screen. It now picks a level base site
  clear of ruins and roads (the biome changes had moved it onto a slope, making the base
  step flaky) and heals after the scavenger ruin. Client logs server notices.

### Internet server list (master server) ✅
- New `corrosion-master` binary (`corrosion_server::master`, protocol in
  `corrosion_network::master`): dedicated servers with `master_servers` set send a heartbeat
  every 120 s from their query socket; the master lists a server only after it answers an
  info query from the same IP, and drops it 330 s after the last verified heartbeat.
- Abuse limits: every request is padded to 96 bytes, replies stay under 3× that (list pages
  of 12 addresses), at most 4 verification queries per IP per 10 s, 500 replies/s overall.
- Client: `[browser] master_servers` in `client.toml`; listed servers are queried for info
  and ping alongside LAN and recent servers.
- Fixed: embedded servers (single player, tests) reported the configured port instead of the
  port actually bound in their browser info.
- Integration test: a spoofed heartbeat is not listed; a real server is listed and answers.
  Not yet tried over the real internet (no public master is running).

### Other players: name tags and held items ✅
- Names float above other players within 28 m when nothing (terrain, trees, walls) is in
  the way (line of sight re-checked 4×/s), fading out with distance; hidden when dead.
- The item another player holds (already in every snapshot) is drawn in their right hand,
  using the same models as the first-person view (`viewmodel::HeldMeshes`, now shared).
- Autotest injects a second player through the normal network message path, checks the tag
  is visible and the pickaxe is in their hand, and screenshots it. The village step also
  stops facing the trader before the explosion check.

### Explosive charges (raiding) ✅
- `explosive_charge` (workbench, research 150 scrap; 50 gunpowder, 20 metal fragments,
  5 cloth). Left click throws it (14 m/s); it flies under gravity, sticks to the first
  surface and explodes after 5 s: 300 damage at the centre, full within 1 m, zero at 4 m.
- New `DamageKind::Explosive`: one charge destroys a wooden wall, three a stone wall,
  eight a metal wall (unit test); metal doors resist like metal. Players and animals are
  only hurt when no terrain, object or structure blocks the line to the blast, and a
  building piece only when no other piece is between it and the blast (walls shield the
  rooms behind them; `Shape::closest_point`).
- Protocol v7: `ChargeThrown`, `ChargeStuck`, `Explosion`. The client shows the tin with a
  blinking fuse, a flash of light, a fireball, a matte low-poly smoke cloud, a recorded
  explosion sound (audible to 160 m) and camera shake nearby.
- Integration test: three charges destroy a stone wall, a player behind the wall takes no
  damage, the thrower 5 m away is unhurt, an open-air blast hurts a bystander. Autotest
  throws one and screenshots the blast.

### Recorded sound effects ✅
- 27 of the 30 effects and all 6 ambient beds now use recorded CC0 audio (Freesound field
  recordings and Kenney packs; 71 OGG files, 3.8 MB, compiled into the binary like the
  textures). `Rustle`, `Land` and `HitTick` stay synthesised; the synthesiser remains the
  fallback for any effect without a recording.
- `tools/sounds/build_sounds.py` rebuilds everything reproducibly: downloads each source,
  refuses any Freesound sound whose licence link is not CC0, cuts single footsteps and
  hammer blows out of longer recordings, makes seamless equal-power loops, and matches each
  file's loudness to the synthesised sound it replaces so the mix stays balanced. It writes
  `assets/sounds/SOURCES.md` (per-file credits) and `audio/recorded.rs`.
- Test decodes every recording with the game's own decoder. Not verified by ear here
  (the sounds were chosen from popular, well-described recordings and checked as waveforms).

### Tool cupboard and team authorisation ✅
- New deployable `tool_cupboard` (500 wood + 25 metal fragments, no station). It must stand
  on a floor or foundation of a building you are authorised on, one per building, and is tied
  to that floor piece (destroying the floor removes it).
- Press E on it to add yourself to the building's authorisation list (max 16), and again to
  remove yourself. Authorised players can build, upgrade, demolish and open the doors of that
  building, so friends can share a base; a raider who reaches the cupboard can also authorise.
- No protocol change: the existing `Authorised` message and the deployable's `attached_to`
  drive the client prompt. Integration test covers placement, the one-per-building rule,
  refusal before authorising, building after it and deauthorising; autotest places one.
- The cupboard now uses an original Blender-authored low-poly model: editable source
  `assets/models/tool_cupboard.blend`, rebuild script `tools/models/tool_cupboard.py`, and
  embedded `assets/models/tool_cupboard.obj` (3,916 triangles). Material tags map to the
  existing wood, metal, hide and plain texture surfaces; parser tests validate face indices,
  dimensions and surface assignments. The background game screenshot
  `target/tool-cupboard-blender-autotest/08_base_day.png` confirms it in the shelter.

### Epic Online Services join codes ✅ (verified live)
- `crates/corrosion_eos`: SDK loaded at runtime (libloading; nothing proprietary linked),
  hand-written FFI with layouts verified against the real headers, one service thread doing
  device-ID login and UDP ⇄ EOS P2P forwarding with fragmentation (P2P max 1170 bytes,
  netcode packets reach ~1230). The game protocol is untouched: EOS is just a tunnel.
- Hosting also shares over EOS (join code in the chat feed and pause menu); Connect accepts
  join codes; `corrosion-server --eos`; `corrosion --eos-setup` creates the private
  credentials file; `eos_check` example verifies login.
- Verified live with the product's credentials: login + join code (`eos_check`), 60/60
  datagrams incl. fragmented ones between two EOS identities (`eos_tunnel_test`), and a real
  netcode client joining `corrosion-server --eos` by code in 2.4 s (`eos_join_check`).
  Re-login on auth expiry; `CORROSION_EOS_VERBOSE=1` shows backend errors.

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

- Each building piece is its own entity (batched by Bevy); very large bases may need merged meshes.
- Models are still low-poly (now textured); trees use leaf-textured blobs, not alpha cards.
- No underwater caustics yet; reflections show the sky only (not terrain).
- Screenshot-heavy 1080p Low autotest readbacks lowered p5 to 25.9 FPS; the screenshot-free full
  gameplay route passed at 53.5 average / 31.3 p5, meeting the original 30 FPS target. Recheck on an
  idle system when profiling very large bases or changing render settings.
- Server logs printed before the log plugin starts (world load messages) are not shown.
- Netcode currently uses unsecure authentication: per-server identity keys restore player data
  but are not proof of identity. No remote admin authentication is available; keep cheats disabled
  on public servers.

## Next tasks

1. Profile very large bases and merge building meshes if measurements show a need; repeat the Low run on an idle system if display settings change.
2. Add more crop varieties and tune farming growth/yield balance.
3. Try an EOS join between two real machines/networks (verified on one machine so far).
4. Decide whether to host a public master server (`corrosion-master` exists; no official one runs).

## Commands to resume

```sh
cd ~/Documents/corrosion
cargo build                                  # debug build (deps optimised)
cargo test --workspace                       # 238 tests incl. UDP integration tests
cargo clippy --workspace --all-targets
cargo run                                    # play
./target/debug/corrosion --autotest /tmp/at  # end-to-end checks + screenshots, exit code = result
cargo run -p corrosion_server --bin corrosion-server -- --config config/server.toml
cargo run -p corrosion_world --release --example worldmap -- 1337 2048 map.ppm
```
