//! Renders every item icon into one PNG-convertible PPM sheet for review.
//! Usage: cargo run -p corrosion_client --example icon_sheet -- out.ppm
use std::io::Write;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "icons.ppm".into());
    let data = corrosion_items::GameData::builtin();
    let n = corrosion_client::icons::ICON_SIZE as usize;
    let defs: Vec<_> = data.items.iter().map(|(_, d)| d.clone()).collect();
    let cols = 10;
    let rows = defs.len().div_ceil(cols);
    let (w, h) = (cols * (n + 8), rows * (n + 8));
    let mut img = vec![[38u8, 36, 33]; w * h];
    for (k, d) in defs.iter().enumerate() {
        let (p, s) = (d.icon.primary, d.icon.secondary);
        let px = corrosion_client::icons::rasterize(&d.icon.shape, [p.0, p.1, p.2], [s.0, s.1, s.2]);
        let (ox, oy) = ((k % cols) * (n + 8) + 4, (k / cols) * (n + 8) + 4);
        for y in 0..n {
            for x in 0..n {
                let i = (y * n + x) * 4;
                let a = px[i + 3] as f32 / 255.0;
                let dst = &mut img[(oy + y) * w + ox + x];
                for c in 0..3 {
                    dst[c] = (px[i + c] as f32 * a + dst[c] as f32 * (1.0 - a)) as u8;
                }
            }
        }
    }
    let mut f = std::fs::File::create(out).unwrap();
    write!(f, "P6\n{w} {h}\n255\n").unwrap();
    for p in img {
        f.write_all(&p).unwrap();
    }
}
