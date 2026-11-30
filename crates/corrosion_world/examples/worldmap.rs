//! Renders a top-down map of a generated world to a binary PPM image.
//!
//! Usage: `cargo run -p corrosion_world --release --example worldmap -- <seed> <size> <out.ppm>`

use corrosion_shared::WATER_LEVEL;
use corrosion_world::{WorldGen, WorldSettings};
use std::io::Write;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let seed: u64 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1337);
    let size: f32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(2048.0);
    let out = args.get(3).cloned().unwrap_or_else(|| "worldmap.ppm".into());
    let wg = WorldGen::new(WorldSettings { seed, size });
    let px = 512usize;
    let scale = size / px as f32;
    let mut img = Vec::with_capacity(px * px * 3);
    let mut counts = std::collections::BTreeMap::new();
    for y in 0..px {
        for x in 0..px {
            let wx = (x as f32 + 0.5) * scale;
            let wz = (y as f32 + 0.5) * scale;
            let s = wg.sample(wx, wz);
            *counts.entry(format!("{:?}", s.biome)).or_insert(0usize) += 1;
            let mut c = s.biome.ground_color();
            if s.height < WATER_LEVEL {
                let d = ((WATER_LEVEL - s.height) / 30.0).clamp(0.0, 1.0);
                c = [0.10 + 0.1 * (1.0 - d), 0.25 + 0.15 * (1.0 - d), 0.40 + 0.15 * (1.0 - d)];
            } else {
                // Hill shading from the north-west.
                let n = wg.ground_normal(wx, wz);
                let shade = (0.75 + 0.5 * (-n.x * 0.6 - n.z * 0.6 + n.y * 0.5)).clamp(0.4, 1.3);
                c = [c[0] * shade, c[1] * shade, c[2] * shade];
            }
            for ch in c {
                img.push((ch.clamp(0.0, 1.0) * 255.0) as u8);
            }
        }
    }
    // Roads (brown) and ruins (red squares).
    let started = std::time::Instant::now();
    let ruins = wg.ruins();
    println!("ruins and roads generated in {:?}", started.elapsed());
    let mut plot = |wx: f32, wz: f32, rgb: [u8; 3]| {
        let (x, y) = ((wx / scale) as usize, (wz / scale) as usize);
        if x < px && y < px {
            img[(y * px + x) * 3..(y * px + x) * 3 + 3].copy_from_slice(&rgb);
        }
    };
    for path in &ruins.roads.paths {
        for w in path.windows(2) {
            let steps = (w[0].distance(w[1]) / (scale * 0.5)).ceil() as usize;
            for k in 0..=steps {
                let p = w[0].lerp(w[1], k as f32 / steps.max(1) as f32);
                plot(p.x, p.z, [120, 80, 40]);
            }
        }
    }
    for r in &ruins.sites {
        for dx in -3..=3 {
            for dz in -3..=3 {
                plot(r.center.x + dx as f32 * scale, r.center.z + dz as f32 * scale, [200, 30, 30]);
            }
        }
    }
    println!("{} ruins, {} roads, {:.0} m of road", ruins.sites.len(), ruins.roads.paths.len(), ruins.roads.length());
    let spawn = wg.find_spawn_point(0);
    let mut f = std::fs::File::create(&out).expect("create output");
    write!(f, "P6\n{px} {px}\n255\n").unwrap();
    f.write_all(&img).unwrap();
    let total = (px * px) as f32;
    for (k, v) in counts {
        println!("{k:>16}: {:5.1}%", v as f32 / total * 100.0);
    }
    println!("spawn: {spawn}");
}
