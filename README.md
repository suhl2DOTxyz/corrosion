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

- **Client-server from day one**: single player runs an embedded authoritative
  server on a background thread and connects over loopback UDP, which is exactly the
  same path as connecting to a dedicated server by IP
- Deterministic procedural island worlds (seed + size, 1–8 km), 10 land biomes: coast,
  grassland, temperate forest, autumn woodland, dense woodland, swamp, desert, rocky
  mountains, tundra, snowfields
- Streamed terrain chunks with 4 LOD levels built on background threads
- 19 kinds of trees, plants, rocks and ore deposits, with four Blender-authored close-range
  variants per kind; low-detail LODs remain procedural and chunk meshes stay merged
- Server-authoritative gathering (trees, stone, metal and sulfur ore, hemp, berries)
  with tool tiers, durability and respawning resource nodes
- Farming foundation: craft a planter and berry, mushroom or hemp seeds; rain waters growth, and
  harvesting a ripe crop returns its resources plus replacement seeds/spores
- Weakpoints appear on trees and mineable rocks once they are worked: red Xs on tree trunks,
  small white glints on rocks. Hitting the active marker with a gathering tool deals 2× damage
- Data-driven items (67) and recipes ([`assets/data`](assets/data)); inventory with
  stacking, splitting, drag & drop, equipment slots, hotbar; crafting queue with cancel/refund
- Blender-authored low-poly models for all 67 built-in items, every building tier and all
  deployables, plus 76 natural-object variants; editable `.blend` sources and reproducible
  exporters live in `tools/models/`
- Blender-authored wildlife, NPC and survivor meshes use the existing animated body/limb
  structure; deer, rabbit, wolf, bear, trader, scavenger and player parts have editable sources
- Survival: health, food, water, stamina, body temperature (clothing insulation,
  wetness, day/night), bleeding, starvation, fall damage, death and respawn
- Combat: melee and ranged weapons (bow, pistol) with server-simulated projectiles,
  hit zones, armour, bleeding, raiding, loot bags on death
- Wildlife: deer, rabbits, wolves and bears with AI; hunt and butcher them for food and leather
- Ruins (abandoned outposts, rusted warehouses, ruined villages) linked by dirt roads, with
  loot crates that restock, guarded by hostile scavengers who drop their gear
- Village trading posts with traders who buy and sell for scrap
- Island map (M) showing roads, ruins, trading posts and where you are
- Research: study found items at a research table with scrap to learn advanced recipes
  (crossbow, pipe shotgun, scrap pistol, armour, metal doors)
- Raiding: thrown explosive charges stick to walls and blow after 5 s (1 for wood,
  3 for stone, 8 for metal); walls shield the people behind them
- Shared bases: a tool cupboard on your floor lets friends authorise themselves to build,
  upgrade and open the doors of that building
- First-person controller: walk, sprint, crouch, jump, swim, slopes, steps
- Photographic CC0 terrain and surface textures (terrain splatting, bark, wood grain, stone,
  rusty metal, foliage, fabric, fur) with normal maps
- Recorded CC0 sound: footsteps by surface, tools, weapons, voices, wildlife, doors and
  ambient rain, wind, birds, crickets, waves and fires (a few effects are still synthesised)
- Dynamic weather shared by everyone on a server: drifting clouds, rain, snow in cold places,
  thunderstorms with lightning and thunder, fog banks and wind. Rain soaks and chills you
  unless you are under a roof, and leaves the ground and buildings wet
- Sky dome with sun, moon, stars, sunsets and weather-lit clouds; day/night lighting,
  distance fog, animated sea with shallow-water color and shoreline foam, and underwater fog
- Persistent, versioned, crash-safe world saves (players, inventories, buildings, deployables,
  depleted nodes and dropped items)
- Ground pickups gently bob and rotate so dropped loot is easy to spot in the world
- Main menu, direct connect, settings (display, graphics, audio, mouse, key rebinding),
  pause menu, death screen, F3 debug overlay, F12 screenshots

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

### Desktop launcher and icon

To get CORROSION in your application menu (with its rusted-steel icon, also shown in the
taskbar on Wayland):

```bash
cargo build --release
./packaging/install-desktop.sh            # uses target/release/corrosion
./packaging/install-desktop.sh --uninstall
```

The script only writes to `~/.local/share/applications` and `~/.local/share/icons`.

### Disk space

Rust keeps every build artifact it ever produced in `target/`, so after a lot of
development it can grow to 15-20 GB (the game itself is under 100 MB).
`./tools/clean-build-cache.sh` removes the stale copies of CORROSION's own crates
and the incremental cache but keeps the compiled dependencies, so the next build
only takes about a minute. `cargo clean` removes everything.

## Controls

| Input | Action |
|---|---|
| Mouse | Look |
| W A S D | Move |
| Shift | Sprint |
| Ctrl / C | Crouch (dive while swimming) |
| Space | Jump (rise while swimming) |
| Left mouse | Swing tool / gather |
| E | Interact: pick up, gather plants, drink water |
| Tab | Inventory and crafting |
| M | Island map |
| 1-6 / mouse wheel | Select hotbar slot |
| G | Drop held item |
| R | Reload |
| Enter, / | Chat, admin command |
| RMB (building plan) | Choose building piece; R rotates |
| LMB (hammer) | Upgrade / rotate / demolish the piece you look at |
| Esc | Pause menu |
| F3 | Toggle debug overlay |
| F12 | Screenshot (saved to `~/.config/corrosion/screenshots/`) |

## Playing with friends

There are several ways to play together. Only the optional EOS join codes need
any external service.

### 1. Host your single-player world

Open **Settings → Single player → Friends can join** and set it to **On**, then
press **Play**. Your world now listens on UDP port 28015. Friends use **Connect
to server** and enter your address. Admin commands are disabled while hosting.

**Connect to server** also lists servers on your network and the servers you
played on recently, with player counts and ping (`corrosion --servers` opens it
directly). Servers answer browser queries on UDP *game port + 1* (28016).

If your PC runs a firewall such as **ufw** (CachyOS enables it), allow the game
and query ports or LAN friends cannot see or join you:

```bash
sudo ufw allow 28015:28016/udp
```

They can reach you in one of these ways:

* **Same network (LAN):** your local IP, e.g. `192.168.1.20:28015`.
* **Port forwarding:** forward UDP port 28015 on your router to your PC, then
  share your public IP.
* **EOS join code (no port forwarding, free):** if the game has the Epic Online
  Services SDK and credentials (see section 3), hosting also shares the world over
  EOS. Your join code appears in the chat feed and the pause menu; friends paste
  it into **Connect to server** instead of an address.
* **playit.gg (no port forwarding, free):** playit gives your PC a public UDP address.
  1. Install the agent: `yay -S playit-bin` (AUR), or the installer from
     [playit.gg/download/linux](https://playit.gg/download/linux).
  2. Run `playit setup` (or `playit`) and claim the agent to a free playit.gg account.
  3. In the playit.gg dashboard, create a **UDP** tunnel to local port **28015**.
  4. Share the tunnel address (`something.playit.gg:12345`) with your friends.

  Traffic goes through playit's servers, which adds a little latency.

### 2. Run a dedicated server

See below. A free always-on option is an Oracle Cloud "Always Free" ARM VM
(build with `cargo build --release -p corrosion_server` on the VM, then open
UDP 28015 in both the OCI security list and the VM firewall). The same
playit.gg tunnel also works for a dedicated server at home.

### 3. Epic Online Services join codes (optional)

EOS provides free NAT traversal with a relay fallback. CORROSION loads the
proprietary EOS SDK library at runtime only if it is present, so normal builds
stay free software and need no Epic account.

1. Put `libEOSSDK-Linux-Shipping.so` next to the `corrosion` binary (or in
   `third_party/eos-sdk/SDK/Bin/` in a checkout, or point `CORROSION_EOS_LIB` at it).
2. Run `corrosion --eos-setup` and fill in the IDs it asks for in
   `~/.config/corrosion/eos.toml` (never commit that file).
3. Check it works: `cargo run -p corrosion_eos --example eos_check` prints your join code.

Dedicated servers: `corrosion-server --eos` prints a join code at start-up.
Details: [docs/EOS.md](docs/EOS.md).

## Dedicated servers

Run a dedicated server (headless, no GPU needed):

```sh
cargo run --release -p corrosion_server --bin corrosion-server -- --config config/server.toml
```

Open UDP port 28015 (default) in your firewall. Players choose **Connect to
server** in the main menu and enter `host:port`. There are no accounts: each
client keeps a random identity key per server (in
`~/.config/corrosion/identities.toml`), which the server uses to restore that
player's character. These identities are not authenticated credentials; the
current network transport does not provide account authentication. `Ctrl+C`
saves the world and shuts the server down cleanly.

When launched with stdin attached, the dedicated server also accepts local
operator commands: `help`, `status`, `players`, `save`, `kick <client-id>`,
`announce <message>` and `shutdown`. Use the client ID shown by `players` when
kicking. This console is local to the server process; remote admin authentication
is not implemented. Keep `allow_cheats = false` on public servers, since it enables
commands for every connected client.

Single-player worlds are saved to `~/.local/share/corrosion/saves/singleplayer/`.
Press **Enter** to chat. Single player enables the admin commands `/tp x z`,
`/give item [count]`, `/time hour`, `/weather clear|cloudy|overcast|rain|storm|fog|auto` and `/heal` (press `/` to start one). On a
dedicated server they are available when `allow_cheats = true`.

### Internet server list (master server)

CORROSION has no official master server, but anyone can run one:

```sh
cargo run --release -p corrosion_server --bin corrosion-master   # UDP 28100
```

Servers that should appear in the list add `master_servers = ["master-host:28100"]` to
`server.toml` and send a heartbeat every 2 minutes. The master lists a server only after
querying it back on its own info port (UDP `port + 1`, so open that too), and drops it
5½ minutes after its last heartbeat. Players add the same address under `[browser]
master_servers` in `client.toml`; those servers then show up under **Connect to server**
next to LAN and recently played ones.

## Configuration

Default settings live in [`config/client.toml`](config/client.toml). Your own
settings are saved to `~/.config/corrosion/client.toml` and override the defaults.

On integrated graphics, `quality = "low"`, `shadows = "low"` and
`render_distance = 448.0` give the best frame rate.

## Automated smoke test

```sh
cargo run --release -- --autotest /tmp/corrosion-autotest
```

This starts a real single-player session in a throwaway world, drives the
game with simulated keyboard, mouse and UI-pointer input, checks the results
reported by the server (gathering, crafting, equipping, drag and drop,
teleporting to every biome), saves screenshots to the given directory, logs
FPS and exits with a non-zero status if any check fails.

## Project layout

```
crates/
  corrosion_shared/    constants, deterministic RNG, math helpers (no engine deps)
  corrosion_world/     procedural generation, terrain meshes, collision (no engine deps)
  corrosion_items/     data-driven items, inventories, crafting (no engine deps)
  corrosion_gameplay/  movement, survival, gathering rules shared by client and server
  corrosion_network/   wire protocol (renet channels + postcard messages)
  corrosion_server/    authoritative server (dedicated binary + embeddable library)
  corrosion_client/    Bevy client: rendering, UI, input, audio
src/main.rs            `corrosion` game executable
config/                default configuration files
assets/                game assets (all original or permissively licensed)
docs/                  architecture and design notes
```

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for design decisions.

## License

CORROSION is free software under the GNU Affero General Public License v3.0
or later. See [LICENSE](LICENSE) and the additional permission for the
optional Epic Online Services SDK in [LICENSE-EXCEPTIONS.md](LICENSE-EXCEPTIONS.md).
