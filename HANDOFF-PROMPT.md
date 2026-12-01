# Handoff prompt

Paste everything below the line into a coding agent (Junie, GPT, Claude, …) to continue
work on this repository. Facts here were checked against the repository on 2026-12-01;
if something disagrees with the code, trust the code and fix this file.

---

You are continuing development of **CORROSION**, an open-world multiplayer survival
sandbox written in **Rust (edition 2024, rust-version 1.97) with Bevy 0.20.1**.
License: AGPL-3.0-or-later. Linux is the primary platform (Vulkan via wgpu).
No Godot, no proprietary anti-cheat or DRM.

## Read first

- `DEVELOPMENT_STATUS.md`: the single source for what works, known issues and next tasks.
  Its "Next tasks" list may lag behind the "Completed" sections; check both.
- `README.md`: install, build, controls, hosting, configuration.
- `docs/ARCHITECTURE.md`: technical decisions; `docs/EOS.md`: optional Epic Online Services.
- `CHANGELOG.md`: recent changes.
- `DEV-CHEATSHEET.md` is a **local, untracked file that exists only in the owner's checkout**
  (it is gitignored). If you don't have it, rebuild the key facts from the files above,
  `Cargo.toml` and `git log`; don't create it in the repository or link to it.

## Layout

Cargo workspace: root package `corrosion` (game binary, `src/main.rs`) plus `crates/*`:

| Crate | Purpose | Depends on (workspace crates) |
|---|---|---|
| `corrosion_shared` | World constants, deterministic RNG, math helpers | none |
| `corrosion_world` | Procedural terrain, biomes, objects, ruins, roads | shared |
| `corrosion_items` | Items, inventories, crafting (data from `assets/data/*.ron`) | none |
| `corrosion_gameplay` | Shared rules: movement, survival, building, AI, loot, trade, weather | shared, world, items |
| `corrosion_network` | Protocol messages, server info query | shared, world, items, gameplay |
| `corrosion_eos` | Optional EOS support (runtime-loaded SDK, P2P tunnel) | none |
| `corrosion_server` | Authoritative server (headless Bevy); binaries `corrosion-server` and `corrosion-master` (server list) | shared, world, items, gameplay, network, eos |
| `corrosion_client` | Rendering, UI, audio; embeds the server for single player | all of the above |

Other folders: `assets/` (data, textures, sounds, icon), `config/` (example `client.toml`,
`server.toml`), `tools/` (texture/icon generators, `clean-build-cache.sh`), `packaging/`
(desktop file), `docs/`. Single player runs an embedded server over loopback UDP, so every
feature is multiplayer by construction.

## Build and test

```sh
cargo build                                   # debug (dependencies optimised)
cargo run                                     # play (alias: cargo game)
cargo test --workspace                        # unit + real-UDP integration tests
cargo clippy --workspace --all-targets        # keep at zero warnings
cargo build --release                         # optimised; --profile dist for fully optimised
cargo run -p corrosion_server --bin corrosion-server -- --config config/server.toml
./target/debug/corrosion --autotest <empty-temp-dir>   # end-to-end smoke test; exit code = result
```

On machines with little RAM or when the machine is in use, limit parallelism with
`CARGO_BUILD_JOBS=<n>`. `target/` grows large over time; `tools/clean-build-cache.sh` trims it.

## Project conventions

- Item and recipe IDs are index-based and stored in saves: **append** new entries to
  `assets/data/items.ron` / `recipes.ron`, never insert or reorder.
- Bump `WORLDGEN_VERSION` in `crates/corrosion_world/src/lib.rs` whenever world object
  placement changes; bump the network protocol version when messages change.
- Run the autotest only with a throwaway directory, never a real save directory.

## Safety rules

- This is a **public** repository. Never commit API keys, EOS/Epic credentials or tokens,
  `.env` contents, home paths, usernames, hostnames, hardware details or other personal data.
  EOS credentials belong in the user's config directory (see `docs/EOS.md`), never in the repo.
  The EOS crate can also read credentials from `CORROSION_EOS_*` variables **at compile time**:
  don't build binaries you publish with those set. The proprietary EOS SDK goes in the
  gitignored `third_party/` and must never be committed.
- Don't commit, push, rewrite history or run destructive commands (`git reset --hard`,
  `git clean`, `git rm --cached`, `rm -rf`, force pushes) without the owner's explicit OK.
  Prefer `git revert` to undo published commits.
- Don't delete or overwrite user data: client saves live in the XDG data directory
  (`corrosion/saves/`), settings and identities in the XDG config directory (`corrosion/`),
  and dedicated-server worlds in the configured `save_dir` (default `server_saves/default`).

## Standing rule

After ANY change: (1) add a `CHANGELOG.md` entry, (2) update CURRENT STATE in
`DEV-CHEATSHEET.md` in place if it exists locally (it is gitignored), (3) say in your reply
that you did. Never commit secrets. Don't commit or push without the owner's OK.

## Current state (2026-12-01)

All eight roadmap phases in `DEVELOPMENT_STATUS.md` are implemented. The last code commit
is `db31fee`; `cargo check` and `cargo test --workspace` results from 2026-12-01 are
recorded in `CHANGELOG.md`. Not yet verified: an EOS join between two different machines
and networks. Pick the next task from `DEVELOPMENT_STATUS.md` and confirm it with the owner.
