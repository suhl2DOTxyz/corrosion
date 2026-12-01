#!/usr/bin/env python3
"""Rebuilds CORROSION's recorded sound effects from CC0 sources.

Usage:
    python3 tools/sounds/build_sounds.py CACHE_DIR SYNTH_REF_DIR [REPO_ROOT]

CACHE_DIR      where downloads are kept (re-used on later runs)
SYNTH_REF_DIR  output of `cargo run -p corrosion_client --example sound_preview -- DIR`;
               every recording is matched to the loudness of the synthesised sound it
               replaces, so the in-game mix stays balanced.

Every source is CC0 (public domain): Freesound sounds are checked against the licence
shown on their page before use (the script stops otherwise); the Kenney packs are CC0
(their licence files are in the zips). Freesound files are the public high-quality
OGG previews. Requires ffmpeg (with libvorbis) and NumPy.

Outputs:
  assets/sounds/sfx/<Sfx>_<n>.ogg       mono one-shots, 44.1 kHz
  assets/sounds/ambience/<Ambience>.ogg stereo seamless loops
  assets/sounds/SOURCES.md              per-file credits (title, author, link, licence)
  crates/corrosion_client/src/audio/recorded.rs   include_bytes! table (generated)
Sounds without an entry here keep their synthesised version.
"""
import json
import os
import re
import subprocess
import sys
import urllib.request
import zipfile

import numpy as np

RATE = 44100
UA = {"User-Agent": "Mozilla/5.0 (X11; Linux x86_64) corrosion-sound-builder"}
KENNEY = {
    "rpg": ("https://opengameart.org/sites/default/files/RPGsounds_Kenney.zip", "https://opengameart.org/content/50-rpg-sound-effects", "50 RPG Sound Effects"),
    "ui": ("https://opengameart.org/sites/default/files/kenney_interfaceSounds.zip", "https://opengameart.org/content/interface-sounds", "Interface Sounds"),
}

# (target, source, mode, options)
#   source: freesound id (int) or ("rpg"|"ui", file name inside the Kenney zip)
#   mode:   "trim"  whole sound, leading silence removed, capped at `max` seconds
#           "hits"  the `n` clearest separate hits (footsteps, hammer blows), `len` s each
#           "loop"  a seamless loop of `len` s starting at `start` s
SOURCES = [
    # Ambient beds.
    ("ambience/Rain", 200272, "loop", dict(start=8.0, len=24.0)),
    ("ambience/Wind", 697217, "loop", dict(start=4.0, len=30.0)),
    ("ambience/Birds", 385280, "loop", dict(start=20.0, len=40.0)),
    ("ambience/Crickets", 129678, "loop", dict(start=0.5, len=12.5)),
    ("ambience/Waves", 531015, "loop", dict(start=10.0, len=40.0)),
    ("ambience/Fire", 364992, "loop", dict(start=5.0, len=20.0)),
    # Footsteps, cut out of walking recordings.
    ("sfx/StepGrass", 127955, "hits", dict(n=5, len=0.26, gap=0.2)),
    ("sfx/StepSand", 352870, "hits", dict(n=5, len=0.3)),
    ("sfx/StepSnow", 559459, "hits", dict(n=5, len=0.42)),
    ("sfx/StepHard", 459964, "hits", dict(n=5, len=0.32)),
    ("sfx/StepWater", 861369, "hits", dict(n=4, len=0.5)),
    # Tools and combat.
    ("sfx/Swing", 60013, "trim", dict(max=0.6)),
    ("sfx/Swing", 389590, "trim", dict(max=0.6)),
    ("sfx/Swing", 59988, "trim", dict(max=0.6)),
    ("sfx/ChopWood", 421928, "trim", dict(max=0.7)),
    ("sfx/ChopWood", 421929, "trim", dict(max=0.7)),
    ("sfx/ChopWood", 536736, "trim", dict(max=0.7)),
    ("sfx/HitStone", 431019, "trim", dict(max=0.7)),
    ("sfx/HitStone", 760567, "trim", dict(max=0.7)),
    ("sfx/HitStone", 233630, "trim", dict(max=0.8)),
    ("sfx/HitFlesh", 244513, "trim", dict(max=0.6)),
    ("sfx/HitFlesh", 276600, "trim", dict(max=0.8)),
    ("sfx/BowShot", 394179, "trim", dict(max=0.8)),
    ("sfx/BowShot", 536068, "trim", dict(max=0.8)),
    ("sfx/PistolShot", 427592, "trim", dict(max=1.6)),
    ("sfx/Reload", 396331, "trim", dict(max=1.2)),
    ("sfx/Build", 342542, "trim", dict(max=0.5)),
    ("sfx/Build", 202231, "hits", dict(n=2, len=0.4)),
    # Bodies, food, water.
    ("sfx/Hurt", 547209, "trim", dict(max=0.8)),
    ("sfx/Hurt", 257709, "trim", dict(max=0.9)),
    ("sfx/Death", 257710, "trim", dict(max=1.6)),
    ("sfx/Eat", 275015, "trim", dict(max=1.0)),
    ("sfx/Eat", 348112, "trim", dict(max=0.6)),
    ("sfx/Splash", 9508, "trim", dict(max=1.6)),
    ("sfx/Thunder", 244053, "trim", dict(max=6.8)),
    ("sfx/Thunder", 399656, "trim", dict(max=6.8)),
    ("sfx/Explosion", 235968, "trim", dict(max=3.8)),
    ("sfx/Explosion", 136765, "trim", dict(max=3.8)),
    # Wildlife.
    ("sfx/WolfHowl", 398430, "trim", dict(max=8.0)),
    ("sfx/BearGrowl", 342204, "trim", dict(max=3.3)),
    ("sfx/BearGrowl", 410343, "trim", dict(max=4.0)),
    # Handling, doors, interface (Kenney, CC0).
    ("sfx/Pickup", ("rpg", "handleSmallLeather.ogg"), "trim", dict(max=0.8)),
    ("sfx/Pickup", ("rpg", "handleSmallLeather2.ogg"), "trim", dict(max=0.8)),
    ("sfx/CraftDone", ("rpg", "metalLatch.ogg"), "trim", dict(max=0.8)),
    ("sfx/DoorOpen", ("rpg", "doorOpen_1.ogg"), "trim", dict(max=1.5)),
    ("sfx/DoorOpen", ("rpg", "doorOpen_2.ogg"), "trim", dict(max=1.5)),
    ("sfx/DoorClose", ("rpg", "doorClose_1.ogg"), "trim", dict(max=1.2)),
    ("sfx/DoorClose", ("rpg", "doorClose_2.ogg"), "trim", dict(max=1.2)),
    ("sfx/UiClick", ("ui", "click_002.ogg"), "trim", dict(max=0.4)),
    ("sfx/UiOpen", ("rpg", "cloth2.ogg"), "trim", dict(max=0.8)),
    ("sfx/UiClose", ("rpg", "cloth4.ogg"), "trim", dict(max=0.8)),
]


def fetch(url, path):
    if not os.path.exists(path):
        req = urllib.request.Request(url, headers=UA)
        data = urllib.request.urlopen(req, timeout=60).read()
        with open(path, "wb") as f:
            f.write(data)
    return path


def freesound(cache, sid):
    """Downloads a Freesound preview after checking its licence; returns (path, credit)."""
    meta_path = os.path.join(cache, f"fs_{sid}.json")
    if os.path.exists(meta_path):
        meta = json.load(open(meta_path))
    else:
        req = urllib.request.Request(f"https://freesound.org/s/{sid}/", headers=UA)
        resp = urllib.request.urlopen(req, timeout=60)
        page = resp.read().decode("utf-8", "replace")
        lic = re.search(r'title="Go to the full license text" href="([^"]+)"', page)
        if not lic or "publicdomain/zero/1.0" not in lic.group(1):
            sys.exit(f"Freesound {sid}: licence is not CC0 ({lic and lic.group(1)}), refusing to use it")
        ogg = re.search(r'data-ogg="([^"]+)"', page)
        title = re.search(r'data-title="([^"]*)"', page)
        user = re.search(r"/people/([^/]+)/sounds/", resp.geturl())
        if not (ogg and title and user):
            sys.exit(f"Freesound {sid}: could not read the page")
        import html
        meta = dict(
            url=resp.geturl(),
            ogg=ogg.group(1).replace("-lq.", "-hq."),
            title=html.unescape(title.group(1)),
            user=html.unescape(user.group(1)),
        )
        json.dump(meta, open(meta_path, "w"))
    path = fetch(meta["ogg"], os.path.join(cache, f"fs_{sid}.ogg"))
    credit = f'"{meta["title"]}" by {meta["user"]}, [Freesound #{sid}]({meta["url"]}), CC0 1.0'
    return path, credit


def kenney(cache, pack, name):
    url, page, title = KENNEY[pack]
    z = fetch(url, os.path.join(cache, os.path.basename(url)))
    out = os.path.join(cache, f"kenney_{pack}_{name}")
    if not os.path.exists(out):
        with zipfile.ZipFile(z) as zf:
            member = next(m for m in zf.namelist() if m.endswith("/" + name) or m == name)
            with open(out, "wb") as f:
                f.write(zf.read(member))
    return out, f'`{name}` from Kenney "{title}", [OpenGameArt]({page}), CC0 1.0'


def decode(path, channels):
    raw = subprocess.run(
        ["ffmpeg", "-v", "error", "-i", path, "-ac", str(channels), "-ar", str(RATE), "-f", "f32le", "-"],
        check=True, capture_output=True,
    ).stdout
    return np.frombuffer(raw, dtype=np.float32).reshape(-1, channels).copy()


def encode(x, path, quality):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    subprocess.run(
        ["ffmpeg", "-v", "error", "-y", "-f", "f32le", "-ar", str(RATE), "-ac", str(x.shape[1]), "-i", "-",
         "-c:a", "libvorbis", "-q:a", str(quality), path],
        input=np.ascontiguousarray(x, dtype=np.float32).tobytes(), check=True,
    )


def envelope(x, win=0.01):
    m = np.abs(x).max(axis=1)
    n = max(1, int(win * RATE))
    return np.sqrt(np.convolve(m * m, np.ones(n) / n, mode="same"))


def fade(x, fin=0.004, fout=0.03):
    x = x.copy()
    a, b = min(len(x), int(fin * RATE)), min(len(x), int(fout * RATE))
    if a:
        x[:a] *= np.linspace(0, 1, a)[:, None]
    if b:
        x[-b:] *= np.linspace(1, 0, b)[:, None] ** 2
    return x


def trim(x, max_len):
    env = envelope(x)
    thresh = env.max() * 0.05
    start = max(0, int(np.argmax(env > thresh)) - int(0.01 * RATE))
    end = len(x) - int(np.argmax(env[::-1] > thresh * 0.4))
    end = min(end, start + int(max_len * RATE))
    return fade(x[start:end], fout=min(0.15, (end - start) / RATE * 0.3))


def hits(x, n, length, gap=0.3):
    """The n clearest onsets at least 0.3 s apart, each cut to `length` seconds."""
    env = envelope(x, 0.008)
    slow = envelope(x, 0.25)
    novelty = np.maximum(env - slow * 1.2, 0)
    gap = int(gap * RATE)
    peaks = []
    order = np.argsort(novelty)[::-1]
    for i in order:
        if novelty[i] <= 0 or len(peaks) >= n * 4:
            break
        if all(abs(i - p) > gap for p in peaks):
            peaks.append(int(i))
    # Prefer typical (median-loudness) hits over freak spikes.
    peaks.sort(key=lambda p: -novelty[p])
    pool = peaks[: n * 3]
    med = np.median([env[p] for p in pool])
    pool.sort(key=lambda p: abs(np.log(env[p] / med + 1e-9)))
    out = []
    for p in sorted(pool[:n]):
        start = max(0, p - int(0.03 * RATE))
        # Back up to where the onset begins.
        while start > 0 and env[start] > env[p] * 0.15 and p - start < int(0.08 * RATE):
            start -= int(0.002 * RATE)
        out.append(fade(x[start:start + int(length * RATE)], fin=0.003, fout=length * 0.35))
    return out


def make_loop(x, start, length, xfade=1.5):
    s = int(start * RATE)
    n, f = int(length * RATE), int(xfade * RATE)
    seg = x[s:s + n + f]
    if len(seg) < n + f:
        sys.exit(f"loop source too short ({len(x) / RATE:.1f}s)")
    body = seg[:n].copy()
    w = np.sqrt(np.linspace(0, 1, f))[:, None]
    # The tail fades out over the head as the head fades in: equal-power seam.
    body[:f] = body[:f] * w + seg[n:n + f] * np.sqrt(1 - w ** 2)
    return body


def loudness(x, oneshot):
    """Short-term peak RMS for one-shots, overall RMS for loops."""
    if oneshot:
        return float(envelope(x, 0.05).max())
    return float(np.sqrt(np.mean(x * x)))


def reference(ref_dir, target):
    kind, name = target.split("/")
    path = os.path.join(ref_dir, f"{name}_0.wav" if kind == "sfx" else f"ambience_{name}.wav")
    return loudness(decode(path, 1), kind == "sfx")


def main():
    if len(sys.argv) < 3:
        sys.exit(__doc__)
    cache, ref_dir = sys.argv[1], sys.argv[2]
    root = sys.argv[3] if len(sys.argv) > 3 else os.path.join(os.path.dirname(__file__), "..", "..")
    os.makedirs(cache, exist_ok=True)
    counts, credits, files = {}, [], {}
    for target, src, mode, opt in SOURCES:
        path, credit = freesound(cache, src) if isinstance(src, int) else kenney(cache, *src)
        stereo = target.startswith("ambience/")
        x = decode(path, 2 if stereo else 1)
        if mode == "loop":
            clips = [make_loop(x, opt["start"], opt["len"])]
        elif mode == "hits":
            clips = hits(x, opt["n"], opt["len"], opt.get("gap", 0.3))
        else:
            clips = [trim(x, opt["max"])]
        want = reference(ref_dir, target)
        for clip in clips:
            clip = clip * (want / max(loudness(clip, not stereo), 1e-6))
            peak = np.abs(clip).max()
            if peak > 0.97:
                clip *= 0.97 / peak
            if stereo:
                rel = f"assets/sounds/{target}.ogg"
            else:
                k = counts.get(target, 0)
                counts[target] = k + 1
                rel = f"assets/sounds/{target}_{k}.ogg"
            encode(clip, os.path.join(root, rel), 5 if stereo else 6)
            files.setdefault(target, []).append(rel)
            credits.append((rel, credit))
            print(f"{rel:42} {len(clip) / RATE:5.2f}s  {credit[:70]}")

    with open(os.path.join(root, "assets/sounds/SOURCES.md"), "w") as f:
        f.write("# Recorded sound sources\n\nGenerated by `tools/sounds/build_sounds.py`. All sources are CC0 1.0 "
                "(public domain); files were trimmed, cut into single hits or looped, and level-matched.\n\n"
                "| File | Source |\n|---|---|\n")
        for rel, credit in credits:
            f.write(f"| `{rel.removeprefix('assets/sounds/')}` | {credit} |\n")

    sfx = {t.split("/")[1]: v for t, v in files.items() if t.startswith("sfx/")}
    amb = {t.split("/")[1]: v[0] for t, v in files.items() if t.startswith("ambience/")}
    inc = lambda rel: f'include_bytes!("../../../../{rel}")'
    rs = ["//! Recorded sounds (CC0). GENERATED by tools/sounds/build_sounds.py; do not edit.",
          "//! Credits: assets/sounds/SOURCES.md.", "", "use super::library::{Ambience, Sfx};", "",
          "/// OGG recordings replacing the synthesised effect, if any.",
          "pub fn sfx(s: Sfx) -> &'static [&'static [u8]] {", "    match s {"]
    for name, rels in sorted(sfx.items()):
        rs.append(f"        Sfx::{name} => &[{', '.join(inc(r) for r in rels)}],")
    rs += ["        _ => &[],", "    }", "}", "",
           "/// OGG loop replacing the synthesised ambient bed, if any.",
           "pub fn ambience(a: Ambience) -> Option<&'static [u8]> {", "    match a {"]
    for name, rel in sorted(amb.items()):
        rs.append(f"        Ambience::{name} => Some({inc(rel)}),")
    if len(amb) < 6:
        rs.append("        _ => None,")
    rs += ["    }", "}", ""]
    with open(os.path.join(root, "crates/corrosion_client/src/audio/recorded.rs"), "w") as f:
        f.write("\n".join(rs))
    total = sum(os.path.getsize(os.path.join(root, r)) for r, _ in credits)
    print(f"{len(credits)} files, {total / 1e6:.2f} MB")


if __name__ == "__main__":
    main()
