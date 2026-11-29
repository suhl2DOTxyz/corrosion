# CORROSION architecture

This document records the major technical decisions and the reasons for them.

## Engine: Bevy 0.20

* Native Rust, ECS-based, plugin architecture that maps cleanly onto game systems.
* Renders through wgpu, which uses **Vulkan on Linux** (verified on Intel UHD /
  Mesa ANV), with DX12/Metal fallbacks on Windows/macOS.
* Mature windowing (winit, Wayland + X11), input, audio, UI and asset loading,
  so we do not reinvent them.
* The client enables only the `3d`, `ui` and `audio` feature sets (no 2D
  renderer) to keep compile times and binary size down.

Bevy 0.20 notes: UI buttons use `bevy::ui_widgets::Button` + the `Activate`
event (the old `Interaction` component is deprecated); hover state comes from
`bevy::picking::hover::Hovered`.

## Workspace layering

```
corrosion_shared      <- no engine dependency
corrosion_world       <- shared
corrosion_gameplay    <- shared, world
corrosion_client      <- all of the above + Bevy
(corrosion_server)    <- all logic crates + minimal Bevy ECS (planned, Phase 6 groundwork earlier)
```

The logic crates do not depend on Bevy. They compile in seconds, can be unit
tested in isolation, and run unchanged on a headless dedicated server.
`glam` is pinned to the same version Bevy uses (0.33), so math types pass
between layers at no cost.

## Deterministic world generation

* The world is a pure function of `(seed, size)`. Clients and the server
  generate terrain locally; it is never sent over the network.
* We use our own seeded simplex noise and PCG32 RNG instead of external
  crates, whose algorithms could change between versions.
* Noise and terrain code avoid platform-dependent float functions (`sin`,
  `exp`, `powf`). Only IEEE-exact operations are used, so results are
  bit-identical across machines. Tests assert bit-exact reproducibility.
* The island is a domain-warped "squircle" mask. Elevation combines
  continental noise, hills, masked ridged mountains, swamp flattening and
  detail. Climate (temperature by latitude and altitude, plus moisture)
  selects the biome.

## Terrain rendering

* 64 m chunks, 4 LODs (1, 2, 4 and 8 m grid spacing) chosen by distance and
  scaled by the quality preset.
* Meshes are built on `AsyncComputeTaskPool` threads (a bounded number in
  flight) and uploaded as `RENDER_WORLD`-only assets, so the CPU-side copy is freed.
* Skirts hide LOD cracks. Vertex colours carry blended biome colours. One
  shared `StandardMaterial` with a procedurally generated, mip-mapped
  detail texture keeps it to a single material and pipeline.
* Fog ends at the render distance, so chunk loading at the edge is not visible.

## Physics and collision

No general rigid-body engine is used for the core loop:

* Terrain collision samples the analytic heightfield, interpolated over the
  exact triangles of the LOD0 mesh, so what you see is what you stand on.
* Static objects are simple primitives (vertical cylinders for trees,
  spheres for rocks, yaw-rotated boxes and ramps for buildings).
* Characters are vertical cylinders resolved against these primitives
  (`corrosion_world::collision`), with step-up, slope limits, ground snapping,
  ceilings and swimming in `corrosion_gameplay::movement`.

Why: it is cheap, deterministic, needs no physics world on the server, and the
*same code* runs for client prediction and server validation. A rigid-body
crate (e.g. Avian) can be added later for debris, ragdolls or vehicles
without touching the character controller.

## Networking plan

Client-server with an authoritative server (renet 2 / bevy_renet 6 over UDP
with netcode). Single-player will run an embedded server on a background
thread and connect over loopback, so there is one code path for every
feature. Gameplay state (inventory, gathering, building, combat) lives on the
server. Clients send intents and the server validates them. Movement is
client-simulated with server-side validation (speed, collision and
teleport checks) for responsiveness.

## Testing

* Unit tests cover noise determinism, biome coverage, mesh topology,
  collision and the movement controller.
* `corrosion --autotest <dir>` runs the real game with simulated input,
  visits every biome, writes screenshots and logs FPS. It is used to
  verify graphics changes on the development machine (Intel UHD).
