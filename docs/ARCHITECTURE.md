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
corrosion_items       <- (serde/ron only)
corrosion_gameplay    <- shared, world, items
corrosion_network     <- gameplay, items, world + renet/postcard
corrosion_server      <- all logic crates + headless Bevy ECS + bevy_renet
corrosion_client      <- all of the above + Bevy renderer/UI (embeds the server for single player)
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

## Networking

* renet 2 over UDP with the netcode handshake in *unsecure* mode (no
  matchmaker or token server; direct IP works). Three channels: reliable-ordered
  commands/events, unreliable state (moves, snapshots, vitals), and a reliable
  bulk channel for the initial world state.
* Messages are serde enums (`ClientMessage`, `ServerMessage`) encoded with
  postcard. A move update is under 48 bytes.
* **Single player = embedded server.** `EmbeddedServer::start` builds the same
  headless server app on a background thread, bound to `127.0.0.1:0`, and the
  client connects to it over loopback. There is one code path for every feature.
* **Authority.** The server owns inventories, vitals, crafting, resource nodes
  and (later) buildings and combat. Clients send intents (swing along a view
  ray, interact, inventory action, craft). The server re-does the ray cast
  against its own collision world, checks tool cooldowns and reach, and replies
  with authoritative state.
* **Movement** is simulated on the client (responsive, no rubber-banding) and
  validated on the server: max horizontal speed (stamina aware), max rise,
  not under terrain, not inside solid objects, inside map bounds. Invalid moves
  are answered with a rate-limited `Teleport` correction. Fall damage is
  computed server-side from the observed trajectory.
* **Identity** without accounts: the connect token carries a random 128-bit key
  that the client generates per server and stores locally. The server keys player
  records by it, so a malicious server cannot reuse your key elsewhere.
* **Replication**: interest management per client (players within 450 m,
  dropped items within 90 m). Entities are spawned/despawned reliably and their
  states are sent in 15 Hz unreliable snapshots. Clients interpolate 100 ms
  behind the server clock.
* **Anti-abuse**: per-client message budget per tick, malformed messages
  dropped, flooders disconnected, all client floats checked for finiteness.

## Persistence

* RON save (`world.ron`) with a `version` field. It is written to a temporary
  file, fsynced, then atomically renamed; the previous save is kept as
  `world.ron.bak` and used automatically if the main file is corrupt.
* Saves newer than the server are refused. Older saves go through `migrate()`.
* Autosave interval is configurable. Shutdown (Ctrl+C / SIGTERM on the dedicated
  server, menu exit for single player) always saves.

## Testing

* Unit tests cover noise determinism, biome coverage, mesh topology,
  collision and the movement controller.
* `corrosion --autotest <dir>` runs the real game with simulated input,
  visits every biome, writes screenshots and logs FPS. It is used to
  verify graphics changes on the development machine (Intel UHD).
