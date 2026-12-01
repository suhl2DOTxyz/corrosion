//! Recipes for every sound effect and ambient loop.

use corrosion_shared::rng::Pcg32;

use super::synth::*;

/// Every sound the game can play.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sfx {
    StepGrass,
    StepSand,
    StepSnow,
    StepHard,
    StepWater,
    Land,
    Swing,
    ChopWood,
    HitStone,
    HitFlesh,
    Rustle,
    Pickup,
    BowShot,
    PistolShot,
    Reload,
    HitTick,
    Hurt,
    Death,
    CraftDone,
    UiClick,
    UiOpen,
    UiClose,
    WolfHowl,
    BearGrowl,
    DoorOpen,
    DoorClose,
    Build,
    Eat,
    Splash,
    Thunder,
    Explosion,
}

/// Looping ambient beds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ambience {
    Wind,
    Birds,
    Crickets,
    Waves,
    Fire,
    Rain,
}

impl Sfx {
    pub const ALL: [Sfx; 31] = [
        Sfx::StepGrass,
        Sfx::StepSand,
        Sfx::StepSnow,
        Sfx::StepHard,
        Sfx::StepWater,
        Sfx::Land,
        Sfx::Swing,
        Sfx::ChopWood,
        Sfx::HitStone,
        Sfx::HitFlesh,
        Sfx::Rustle,
        Sfx::Pickup,
        Sfx::BowShot,
        Sfx::PistolShot,
        Sfx::Reload,
        Sfx::HitTick,
        Sfx::Hurt,
        Sfx::Death,
        Sfx::CraftDone,
        Sfx::UiClick,
        Sfx::UiOpen,
        Sfx::UiClose,
        Sfx::WolfHowl,
        Sfx::BearGrowl,
        Sfx::DoorOpen,
        Sfx::DoorClose,
        Sfx::Build,
        Sfx::Eat,
        Sfx::Splash,
        Sfx::Thunder,
        Sfx::Explosion,
    ];

    /// How many random variants to generate.
    pub fn variants(self) -> u32 {
        match self {
            Sfx::StepGrass | Sfx::StepSand | Sfx::StepSnow | Sfx::StepHard | Sfx::StepWater => 5,
            Sfx::ChopWood | Sfx::HitStone | Sfx::HitFlesh | Sfx::Swing | Sfx::Rustle => 3,
            Sfx::WolfHowl | Sfx::BearGrowl | Sfx::Hurt => 2,
            Sfx::Thunder => 3,
            Sfx::Explosion => 2,
            _ => 1,
        }
    }

    /// Renders one variant.
    pub fn render(self, variant: u32) -> Buf {
        let mut rng = Pcg32::new(0x50_0D ^ ((self as u64) << 8) ^ variant as u64);
        let r = |rng: &mut Pcg32, a: f32, b: f32| rng.range(a, b);
        match self {
            Sfx::Thunder => {
                // A sharp crack followed by a long, uneven rumble.
                let len = r(&mut rng, 4.0, 6.0);
                let crack_gain = r(&mut rng, 0.3, 0.9);
                let mut b = brown(len, &mut rng).lowpass(|t| 260.0 - t * 30.0).gain(1.6);
                let pulses: Vec<(f32, f32)> = (0..7).map(|_| (rng.range(0.0, len * 0.7), rng.range(0.4, 1.0))).collect();
                b = b.envelope(move |t| {
                    let roll: f32 = pulses.iter().map(|(at, a)| a * (-((t - at) / 0.5).powi(2)).exp()).sum();
                    (0.35 + roll) * (1.0 - t / len).max(0.0).powf(1.5)
                });
                b.mix(&noise(0.25, &mut rng).highpass(800.0).lowpass(|_| 6000.0).envelope(perc(0.002, 0.07)), 0.0, crack_gain);
                b.normalize(0.9)
            }
            Sfx::Explosion => {
                // A hard crack, a deep boom and a rumbling tail.
                let len = 3.2;
                let mut b = brown(len, &mut rng).lowpass(|t| 900.0 * (-t * 2.0).exp() + 120.0).envelope(perc(0.004, 0.9)).gain(2.0);
                b.mix(&tone(1.2, |t| 55.0 - t * 25.0).envelope(perc(0.003, 0.35)), 0.0, 1.2);
                b.mix(&noise(0.3, &mut rng).highpass(1200.0).lowpass(|_| 9000.0).envelope(perc(0.001, 0.05)), 0.0, 1.5);
                b.normalize(0.95)
            }
            Sfx::StepGrass => {
                let f = r(&mut rng, 1400.0, 2200.0);
                let mut b = noise(0.14, &mut rng).bandpass(|_| f, 0.7).envelope(perc(0.006, 0.035));
                b.mix(&tone(0.06, |t| 95.0 - t * 200.0).envelope(perc(0.003, 0.02)), 0.0, 0.5);
                b.normalize(0.5)
            }
            Sfx::StepSand => {
                let f = r(&mut rng, 600.0, 1000.0);
                noise(0.18, &mut rng).bandpass(|_| f, 0.6).lowpass(|_| 2500.0).envelope(perc(0.012, 0.05)).normalize(0.45)
            }
            Sfx::StepSnow => {
                // Crunch: a cluster of tiny grains.
                let mut b = Buf::silence(0.2);
                for _ in 0..14 {
                    let at = r(&mut rng, 0.0, 0.11);
                    let grain = noise(0.012, &mut rng).highpass(1500.0).envelope(perc(0.001, 0.003));
                    b.mix(&grain, at, r(&mut rng, 0.3, 1.0));
                }
                b.lowpass(|_| 7000.0).normalize(0.45)
            }
            Sfx::StepHard => {
                let f = r(&mut rng, 110.0, 150.0);
                let mut b = tone(0.12, move |t| f - t * 150.0).envelope(perc(0.002, 0.03));
                b.mix(&noise(0.03, &mut rng).highpass(2500.0).envelope(perc(0.001, 0.006)), 0.0, 0.6);
                b.normalize(0.55)
            }
            Sfx::StepWater | Sfx::Splash => {
                let len = if self == Sfx::Splash { 0.6 } else { 0.25 };
                noise(len, &mut rng)
                    .lowpass(move |t| 3000.0 * (1.0 - t / len).max(0.15))
                    .bandpass(|t| 900.0 + 600.0 * (t * 40.0).sin(), 0.8)
                    .envelope(perc(0.01, len * 0.35))
                    .normalize(if self == Sfx::Splash { 0.7 } else { 0.4 })
            }
            Sfx::Land => {
                let mut b = tone(0.2, |t| 70.0 - t * 80.0).envelope(perc(0.003, 0.06));
                b.mix(&noise(0.1, &mut rng).lowpass(|_| 900.0).envelope(perc(0.002, 0.03)), 0.0, 0.7);
                b.normalize(0.6)
            }
            Sfx::Swing => {
                let peak = r(&mut rng, 1100.0, 1700.0);
                noise(0.28, &mut rng)
                    .bandpass(move |t| 350.0 + peak * (t / 0.28 * std::f32::consts::PI).sin(), 1.4)
                    .envelope(bell(0.28))
                    .normalize(0.35)
            }
            Sfx::ChopWood => {
                let mut b = tone(0.25, |t| 170.0 - t * 120.0).envelope(perc(0.002, 0.05));
                b.mix(&tone(0.25, |_| 95.0).envelope(perc(0.002, 0.08)), 0.0, 0.6);
                let crack = r(&mut rng, 900.0, 1400.0);
                b.mix(&noise(0.06, &mut rng).bandpass(|_| crack, 1.2).envelope(perc(0.001, 0.012)), 0.0, 1.4);
                b.normalize(0.75)
            }
            Sfx::HitStone => {
                let base = r(&mut rng, 1500.0, 2100.0);
                let mut b = Buf::silence(0.45);
                for (k, g) in [(1.0, 1.0), (1.63, 0.6), (2.41, 0.4), (3.17, 0.25)] {
                    b.mix(&tone(0.45, move |_| base * k).envelope(perc(0.001, 0.09 / k)), 0.0, g);
                }
                b.mix(&noise(0.02, &mut rng).highpass(3000.0).envelope(perc(0.0005, 0.004)), 0.0, 1.0);
                b.mix(&tone(0.12, |_| 120.0).envelope(perc(0.002, 0.03)), 0.0, 0.5);
                b.normalize(0.6)
            }
            Sfx::HitFlesh => {
                let mut b = tone(0.15, |t| 80.0 - t * 100.0).envelope(perc(0.002, 0.04));
                b.mix(&noise(0.12, &mut rng).lowpass(|_| 700.0).envelope(perc(0.003, 0.04)), 0.0, 1.0);
                b.normalize(0.6)
            }
            Sfx::Rustle => noise(0.4, &mut rng)
                .highpass(1200.0)
                .lowpass(|_| 6000.0)
                .envelope(|t| bell(0.4)(t) * (0.6 + 0.4 * (t * 70.0).sin().abs()))
                .normalize(0.35),
            Sfx::Pickup => {
                let mut b = tone(0.07, |t| 620.0 + t * 2500.0).envelope(perc(0.004, 0.025));
                b.mix(&tone(0.08, |t| 900.0 + t * 2000.0).envelope(perc(0.004, 0.03)), 0.06, 0.8);
                b.normalize(0.3)
            }
            Sfx::BowShot => {
                let mut b = tone(0.35, |t| 185.0 + 6.0 * (t * 60.0).sin()).envelope(perc(0.002, 0.08));
                b.mix(&tone(0.35, |_| 370.0).envelope(perc(0.002, 0.05)), 0.0, 0.4);
                b.mix(&noise(0.05, &mut rng).bandpass(|_| 2500.0, 1.0).envelope(perc(0.001, 0.01)), 0.0, 0.8);
                b.normalize(0.55)
            }
            Sfx::PistolShot => {
                let mut b = noise(0.18, &mut rng).highpass(800.0).envelope(perc(0.0008, 0.03));
                b.mix(&tone(0.25, |t| 90.0 - t * 120.0).envelope(perc(0.001, 0.06)), 0.0, 0.9);
                // Rough echo tail.
                b.mix(&noise(0.7, &mut rng).lowpass(|_| 1200.0).envelope(perc(0.02, 0.18)), 0.03, 0.35);
                b.normalize(0.9)
            }
            Sfx::Reload => {
                let mut b = Buf::silence(0.35);
                for at in [0.0, 0.22] {
                    b.mix(&noise(0.03, &mut rng).bandpass(|_| 3200.0, 3.0).envelope(perc(0.0005, 0.006)), at, 1.0);
                    b.mix(&tone(0.04, |_| 1400.0).envelope(perc(0.0005, 0.008)), at, 0.4);
                }
                b.normalize(0.45)
            }
            Sfx::HitTick => tone(0.04, |_| 2600.0).envelope(perc(0.001, 0.008)).normalize(0.3),
            Sfx::Hurt => {
                let p = r(&mut rng, 130.0, 160.0);
                let mut b = saw(0.3, move |t| p - t * 80.0).lowpass(|_| 900.0).bandpass(|_| 650.0, 1.5).envelope(perc(0.01, 0.1));
                b.mix(&tone(0.12, |t| 75.0 - t * 60.0).envelope(perc(0.002, 0.04)), 0.0, 0.8);
                b.normalize(0.55)
            }
            Sfx::Death => saw(1.6, |t| 200.0 * (1.0 - t / 2.0))
                .lowpass(|t| 1200.0 - t * 600.0)
                .envelope(|t| (1.0 - t / 1.6).max(0.0).powi(2))
                .normalize(0.5),
            Sfx::CraftDone => {
                let mut b = tone(0.25, |_| 660.0).envelope(perc(0.003, 0.08));
                b.mix(&tone(0.35, |_| 990.0).envelope(perc(0.003, 0.12)), 0.09, 0.8);
                b.normalize(0.3)
            }
            Sfx::UiClick => {
                let mut b = tone(0.03, |_| 1300.0).envelope(perc(0.0005, 0.006));
                b.mix(&noise(0.01, &mut rng).highpass(4000.0).envelope(perc(0.0002, 0.002)), 0.0, 0.5);
                b.normalize(0.25)
            }
            Sfx::UiOpen | Sfx::UiClose => {
                let up = self == Sfx::UiOpen;
                noise(0.14, &mut rng)
                    .bandpass(move |t| if up { 600.0 + t * 9000.0 } else { 1900.0 - t * 9000.0 }, 2.0)
                    .envelope(bell(0.14))
                    .normalize(0.2)
            }
            Sfx::WolfHowl => {
                let base = r(&mut rng, 420.0, 520.0);
                let len = 2.6;
                let f = move |t: f32| {
                    let rise = (t / 0.5).min(1.0);
                    base * (0.75 + 0.35 * rise - 0.15 * (t / len)) + 8.0 * (t * 5.5).sin()
                };
                let mut b = tone(len, f).envelope(|t| bell(len)(t).sqrt());
                b.mix(&tone(len, move |t| f(t) * 2.0).envelope(bell(len)), 0.0, 0.25);
                b.lowpass(|_| 2500.0).normalize(0.5)
            }
            Sfx::BearGrowl => {
                let len = 1.3;
                let mut b = noise(len, &mut rng).lowpass(|_| 320.0).envelope(|t| bell(len)(t) * (0.55 + 0.45 * (t * 26.0).sin()));
                b.mix(&saw(len, |t| 62.0 + 10.0 * (t * 3.0).sin()).lowpass(|_| 400.0).envelope(bell(len)), 0.0, 0.6);
                b.normalize(0.75)
            }
            Sfx::DoorOpen | Sfx::DoorClose => {
                let opening = self == Sfx::DoorOpen;
                let mut b = saw(0.5, move |t| if opening { 180.0 + t * 120.0 } else { 260.0 - t * 100.0 })
                    .bandpass(|_| 900.0, 3.0)
                    .envelope(|t| bell(0.5)(t) * (0.5 + 0.5 * (t * 45.0).sin().abs()));
                let thud_at = if opening { 0.0 } else { 0.42 };
                b.mix(&tone(0.18, |t| 110.0 - t * 100.0).envelope(perc(0.002, 0.05)), thud_at, 1.3);
                b.normalize(0.55)
            }
            Sfx::Build => {
                let mut b = Buf::silence(0.3);
                for at in [0.0, 0.11] {
                    b.mix(&tone(0.15, |t| 150.0 - t * 120.0).envelope(perc(0.002, 0.04)), at, 1.0);
                    b.mix(&noise(0.04, &mut rng).bandpass(|_| 1100.0, 1.5).envelope(perc(0.001, 0.01)), at, 0.7);
                }
                b.normalize(0.6)
            }
            Sfx::Eat => {
                let mut b = Buf::silence(0.5);
                for k in 0..3 {
                    b.mix(&noise(0.06, &mut rng).bandpass(|_| 1800.0, 1.0).envelope(perc(0.003, 0.02)), k as f32 * 0.15, 1.0);
                }
                b.normalize(0.35)
            }
        }
    }
}

impl Ambience {
    pub const ALL: [Ambience; 6] = [Ambience::Wind, Ambience::Birds, Ambience::Crickets, Ambience::Waves, Ambience::Fire, Ambience::Rain];

    /// Renders a seamless loop.
    pub fn render(self) -> Buf {
        let mut rng = Pcg32::new(0xA_B1E ^ self as u64);
        match self {
            Ambience::Wind => {
                let len = 9.0;
                let gust = |t: f32| 0.55 + 0.3 * (t * 0.9).sin() + 0.15 * (t * 2.3 + 1.0).sin();
                brown(len + 1.0, &mut rng)
                    .lowpass(move |t| 350.0 + 500.0 * gust(t))
                    .envelope(gust)
                    .make_loop(1.0)
                    .normalize(0.5)
            }
            Ambience::Birds => {
                let mut b = Buf::silence(11.0);
                for _ in 0..9 {
                    let at = rng.range(0.0, 9.5);
                    let base = rng.range(2600.0, 4800.0);
                    let notes = 2 + rng.below(4);
                    for k in 0..notes {
                        let up = rng.chance(0.5);
                        let chirp = tone(0.07, move |t| base * if up { 1.0 + t * 6.0 } else { 1.3 - t * 5.0 }).envelope(bell(0.07));
                        b.mix(&chirp, at + k as f32 * 0.1, rng.range(0.3, 1.0));
                    }
                }
                b.make_loop(0.5).normalize(0.35)
            }
            Ambience::Crickets => {
                let mut b = Buf::silence(6.5);
                let mut t = 0.0;
                while t < 6.0 {
                    for k in 0..3 {
                        b.mix(&tone(0.018, |_| 4600.0).envelope(bell(0.018)), t + k as f32 * 0.035, 1.0);
                    }
                    t += rng.range(0.35, 0.6);
                }
                b.make_loop(0.4).normalize(0.25)
            }
            Ambience::Waves => {
                let len = 12.0;
                let swell = |t: f32| 0.35 + 0.65 * (t / 4.0 * std::f32::consts::TAU).sin().max(0.0).powf(1.5);
                noise(len + 1.0, &mut rng).lowpass(move |t| 300.0 + 1500.0 * swell(t)).envelope(swell).make_loop(1.0).normalize(0.5)
            }
            Ambience::Rain => {
                // Dense hiss of rain plus individual drops ticking on leaves and ground.
                let len = 7.0;
                let swell = |t: f32| 0.8 + 0.12 * (t * 0.9).sin() + 0.08 * (t * 2.7 + 0.5).sin();
                let mut b = noise(len + 0.8, &mut rng).highpass(900.0).lowpass(|_| 7000.0).envelope(swell).gain(0.5);
                b.mix(&brown(len + 0.8, &mut rng).lowpass(|_| 400.0).gain(0.25), 0.0, 1.0);
                for _ in 0..900 {
                    let f = rng.range(1800.0, 6000.0);
                    let drop = noise(0.012, &mut rng).bandpass(move |_| f, 3.0).envelope(perc(0.0005, 0.003));
                    b.mix(&drop, rng.range(0.0, len), rng.range(0.15, 0.6));
                }
                b.make_loop(0.8).normalize(0.5)
            }
            Ambience::Fire => {
                let mut b = brown(4.5, &mut rng).lowpass(|_| 500.0).gain(0.4);
                for _ in 0..40 {
                    let pop = noise(0.01, &mut rng).highpass(2000.0).envelope(perc(0.0005, 0.002));
                    b.mix(&pop, rng.range(0.0, 4.0), rng.range(0.2, 1.0));
                }
                b.make_loop(0.5).normalize(0.5)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_sound_renders_audibly_and_within_range() {
        for s in Sfx::ALL {
            for v in 0..s.variants() {
                let b = s.render(v);
                // Thunder rolls on; everything else is a short one-shot.
                let max = if s == Sfx::Thunder { 7.0 } else { 4.0 };
                assert!(!b.is_empty() && b.duration() < max, "{s:?} duration {}", b.duration());
                let peak = b.0.iter().fold(0.0f32, |a, x| a.max(x.abs()));
                assert!(peak > 0.05 && peak <= 1.0, "{s:?} peak {peak}");
                assert!(b.0.iter().all(|x| x.is_finite()), "{s:?} has NaN");
            }
        }
        for a in Ambience::ALL {
            let b = a.render();
            assert!(b.duration() > 3.0, "{a:?} loop too short");
            assert!(b.0.iter().all(|x| x.is_finite()));
        }
    }

    #[test]
    fn recorded_sounds_decode_with_the_game_decoder() {
        use bevy::audio::{AudioSource, Decodable};
        // Samples the game's own decoder produces (panics if the file is broken).
        let samples = |b: &'static [u8]| AudioSource { bytes: std::sync::Arc::from(b) }.decoder().count();
        let mut n = 0;
        for s in Sfx::ALL {
            for b in super::super::recorded::sfx(s) {
                assert!(b.starts_with(b"OggS"), "{s:?} recording is not an OGG file");
                let len = samples(b);
                // 44.1 kHz mono one-shots: at least 5 ms, at most 9 s.
                assert!((220..44_100 * 9).contains(&len), "{s:?} decodes to {len} samples");
                n += 1;
            }
        }
        for a in Ambience::ALL {
            let b = super::super::recorded::ambience(a).unwrap_or_else(|| panic!("{a:?} has no recorded loop"));
            // Stereo loops of at least 10 s.
            assert!(samples(b) > 44_100 * 2 * 10, "{a:?} loop too short");
        }
        assert!(n >= 60, "only {n} recorded effects");
    }

    #[test]
    fn variants_differ() {
        assert_ne!(Sfx::StepGrass.render(0).0, Sfx::StepGrass.render(1).0);
    }
}
