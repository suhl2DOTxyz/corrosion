# CORROSION

An open-source, Linux-first, open-world multiplayer survival sandbox written in
Rust with the [Bevy](https://bevyengine.org) engine.

Explore a procedurally generated island, gather resources, craft tools, build
a base and survive the environment, other players and the wildlife. No launcher,
no accounts, no kernel anti-cheat: one native executable and an optional
headless dedicated server.

> **Status:** early development. See [DEVELOPMENT_STATUS.md](DEVELOPMENT_STATUS.md)
> for exactly what works today and what is next.

## Features (current)

- Deterministic procedural island worlds (seed + size), 8 land biomes: coast,
  grassland, temperate forest, dense woodland, swamp, desert, rocky mountains, snowfields
- Streamed terrain chunks with 4 LOD levels built on background threads
- First-person controller: walk, sprint, crouch, jump, swim, slopes, steps, fall tracking
- Day/night lighting, distance fog, sea surface and underwater fog
- Scalable graphics (quality preset, render distance, shadows, FOV)
- Main menu, pause menu, F3 debug overlay, F12 screenshots

## Installing on Arch Linux / CachyOS

### 1. System packages

```sh
sudo pacman -S --needed git base-devel rustup pkgconf \
    alsa-lib systemd-libs vulkan-icd-loader wayland libxkbcommon \
    libx11 libxcursor libxrandr libxi
```

Install the Vulkan driver for your GPU (one of):

```sh
sudo pacman -S --needed vulkan-intel     # Intel integrated graphics
sudo pacman -S --needed vulkan-radeon    # AMD
sudo pacman -S --needed nvidia-utils     # NVIDIA (proprietary driver)
```

Check that Vulkan works with `vulkaninfo --summary` (package `vulkan-tools`).

### 2. Rust toolchain

```sh
rustup default stable      # Rust 1.97 or newer is required
```

### 3. Build and run

```sh
git clone https://github.com/suhl2DOTxyz/corrosion.git
cd corrosion
cargo run --release
```

The first build compiles Bevy and takes several minutes. Later builds are incremental.

If the build runs out of memory on a machine with little free RAM, limit parallelism:

```sh
CARGO_BUILD_JOBS=6 cargo build --release
```

The executable is `target/release/corrosion`. Run it from the repository root
(or set `BEVY_ASSET_ROOT` to the repository path) so it can find `assets/` and `config/`.

For a fully optimised build (slower to compile): `cargo build --profile dist`.

### Development build

```sh
cargo run            # debug build; dependencies are still optimised
cargo test --workspace
cargo clippy --workspace --all-targets
```

## Controls

| Input | Action |
|---|---|
| Mouse | Look |
| W A S D | Move |
| Shift | Sprint |
| Ctrl / C | Crouch (dive while swimming) |
| Space | Jump (rise while swimming) |
| Esc | Pause menu |
| F3 | Toggle debug overlay |
| F12 | Screenshot (saved to `~/.config/corrosion/screenshots/`) |

## Configuration

Default settings live in [`config/client.toml`](config/client.toml). Your own
settings are saved to `~/.config/corrosion/client.toml` and override the defaults.

On integrated graphics, `quality = "low"`, `shadows = "low"` and
`render_distance = 448.0` give the best frame rate.

## Automated smoke test

```sh
cargo run --release -- --autotest /tmp/corrosion-autotest
```

This starts a game, drives the player with simulated input, visits each
biome, saves screenshots to the given directory, logs average FPS and exits.

## Project layout

```
crates/
  corrosion_shared/    constants, deterministic RNG, math helpers (no engine deps)
  corrosion_world/     procedural generation, terrain meshes, collision (no engine deps)
  corrosion_gameplay/  movement and gameplay rules shared by client and server
  corrosion_client/    Bevy client: rendering, UI, input, audio
src/main.rs            `corrosion` game executable
config/                default configuration files
assets/                game assets (all original or permissively licensed)
docs/                  architecture and design notes
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for design decisions.

## License

CORROSION is free software under the GNU Affero General Public License v3.0
or later. See [LICENSE](LICENSE).
