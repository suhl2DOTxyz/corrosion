//! Writes every synthesised sound effect and ambient loop to WAV files.
//! Usage: cargo run -p corrosion_client --example sound_preview -- out_dir
use corrosion_client::audio::{Ambience, Sfx};

fn main() {
    let dir = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "sounds".into()));
    std::fs::create_dir_all(&dir).expect("create output dir");
    for s in Sfx::ALL {
        for v in 0..s.variants() {
            let path = dir.join(format!("{s:?}_{v}.wav"));
            std::fs::write(&path, s.render(v).to_wav()).expect("write wav");
        }
    }
    for a in Ambience::ALL {
        std::fs::write(dir.join(format!("ambience_{a:?}.wav")), a.render().to_wav()).expect("write wav");
    }
    println!("wrote sounds to {}", dir.display());
}
