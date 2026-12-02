# Credits and third-party assets

| Asset | Author | License | Location |
|---|---|---|---|
| Barlow Semi Condensed (Medium, Bold) | The Barlow Project Authors (Jeremy Tribby) | SIL Open Font License 1.1 (`assets/fonts/OFL-Barlow.txt`) | `assets/fonts/` |
| App icon steel and rust (photo Metal041B) | [ambientCG](https://ambientcg.com) (Lennart Demes) | CC0 1.0 Universal (public domain) | `assets/icon/` (composited by `tools/icon/make_icon.py`) |
| Recorded sound effects and ambient loops (71 files: footsteps, tools, weapons, explosions, voices, wildlife, doors, rain, wind, birds, crickets, waves, fire) | Freesound users and Kenney, listed per file in [`assets/sounds/SOURCES.md`](assets/sounds/SOURCES.md) | CC0 1.0 Universal (public domain), checked per sound | `assets/sounds/` (cut, looped and level-matched by `tools/sounds/build_sounds.py`) |
| Textures Grass004, ScatteredLeaves009, Ground080, Rock030, Snow006, Ground071, Bark014, Wood062, Metal041B, ScatteredLeaves008, Fabric086 | [ambientCG](https://ambientcg.com) (Lennart Demes) | CC0 1.0 Universal (public domain) | `assets/textures/` (resized and graded by `tools/textures/build_textures.py`) |

Everything else is original CORROSION work, including procedural and Blender-authored models,
the procedural fur texture, remaining synthesised sounds, item icons and UI.

Rust crates used are listed in `Cargo.lock`; all are under permissive
licenses (MIT / Apache-2.0 / similar).
