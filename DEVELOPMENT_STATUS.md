# CORROSION — Development Status

_Last updated: 2026-11-30 (Phase 1 complete)_

## Build status

| Check | Result |
|---|---|
| `cargo build` | ✅ clean, no warnings |
| `cargo test --workspace` | ✅ 47 tests pass |
| `cargo clippy --workspace --all-targets` | ✅ clean |
| Runtime (`--autotest`) | ✅ Intel UHD (RPL-P), Mesa 26.2 Vulkan, Wayland: ~58 FPS avg (vsync-capped), debug build, medium preset |

## Environment used

- CachyOS (Arch), kernel 7.3, Wayland
- Rust 1.98.1 stable (MSRV 1.97, required by Bevy 0.20)
- Intel i7-13620H, Intel UHD graphics (Vulkan via Mesa ANV), 16 GB RAM

## Dependencies

| Crate | Version | Used by |
|---|---|---|
| bevy | 0.20.1 (features `3d`, `ui`, `audio`, `wav`) | client |
| glam | 0.33 (must match bevy_math) | logic crates |
| serde | 1 | all |
| toml | 1 | client settings |
| ron | 0.12 | (workspace dep, reserved for data files) |

Planned: `bevy_renet 6.0` + `renet 2.0.1` (networking), `postcard 1.2` (wire format).
Note: `bincode 3.0.0` is a tombstone release; do not use it.

## Completed

### Phase 1 — Foundation ✅
- Cargo workspace: `corrosion_shared`, `corrosion_world`, `corrosion_gameplay`, `corrosion_client`, root binary `corrosion`
- Bevy app, window from settings (resolution, window mode, vsync), FPS limiter
- Main menu (Play, Quit), pause menu (Resume, Quit to menu, Quit game)
- Procedural terrain with chunk streaming and 4 LODs (async meshing, skirts)
- First-person controller: walk / sprint / crouch / jump / swim, slope limit, step-up, ground snap, coyote time
- Camera: smoothing for steps, head bob, landing dip, sprint FOV kick
- Sun + moon, basic day/night cycle, sky/fog colours, sea plane, underwater fog
- Graphics settings applied at runtime (MSAA/FXAA by preset, cascaded shadows by quality)
- Settings persistence (`~/.config/corrosion/client.toml`, atomic save)
- F3 debug overlay, F12 screenshots, `--autotest` automated smoke test

## Current architecture (short)

See `docs/ARCHITECTURE.md`. Key points:
- World = pure function of `(seed, size)`; deterministic custom simplex noise.
- Collision = analytic heightfield + primitives; character = vertical cylinder.
- Client streams chunk meshes from `corrosion_world::terrain::build_terrain_mesh`.

## Important files

| File | Purpose |
|---|---|
| `crates/corrosion_world/src/generator.rs` | Height, climate, biomes, spawn points |
| `crates/corrosion_world/src/terrain.rs` | Chunk mesh data + LOD + skirts + vertex colours |
| `crates/corrosion_world/src/collision.rs` | Shapes, character-vs-shape, ray casts |
| `crates/corrosion_gameplay/src/movement.rs` | Character controller |
| `crates/corrosion_client/src/lib.rs` | App setup, states, session start |
| `crates/corrosion_client/src/terrain.rs` | Chunk streaming, terrain material |
| `crates/corrosion_client/src/environment.rs` | Camera, sun, fog, water, quality settings |
| `crates/corrosion_client/src/player.rs` | Input, movement, camera |
| `crates/corrosion_client/src/autotest.rs` | Automated smoke test |
| `crates/corrosion_world/examples/worldmap.rs` | Renders a top-down map PPM of a seed |

## Known issues

- Ground uses one tiling detail texture; a proper terrain shader (multi-scale,
  per-biome textures, triplanar cliffs) is planned for Phase 7.
- Sky is a flat clear colour (no gradient/sky dome yet).
- Time of day is client-local (will become server-authoritative in Phase 6).

## Next tasks (Phase 2)

1. `corrosion_world::objects`: deterministic per-chunk placement of trees,
   bushes, rocks, ore nodes, hemp/cloth plants (biome-dependent density, slope/height rules).
2. Procedural low-poly meshes for each object kind (vertex coloured), merged per chunk per LOD.
3. Static collider grid (cylinders/spheres) fed into `CollisionWorld::collect_shapes`.
4. Resource nodes with health; gathering by ray cast and hit; depletion and respawn timers.
5. Grass (near-player chunks only).
6. Server crate skeleton so gathering is authoritative from the start.

## Commands to resume

```sh
cd ~/Documents/corrosion
cargo build                       # debug (deps optimised)
cargo test --workspace
cargo clippy --workspace --all-targets
cargo run                         # play
./target/debug/corrosion --autotest /tmp/at   # automated visual/gameplay check
cargo run -p corrosion_world --release --example worldmap -- 1337 2048 map.ppm
```
