//! Window mode / resolution / vsync application and the optional FPS limiter.

use std::time::{Duration, Instant};

use bevy::prelude::*;
use bevy::window::{MonitorSelection, PresentMode, PrimaryWindow, WindowMode, WindowResolution};

use crate::settings::{ClientSettings, DisplaySettings, WindowModeSetting};

pub struct DisplayPlugin;

impl Plugin for DisplayPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, apply_display_settings).add_systems(Last, frame_limiter);
    }
}

pub fn present_mode(vsync: bool) -> PresentMode {
    if vsync { PresentMode::AutoVsync } else { PresentMode::AutoNoVsync }
}

pub fn window_mode(mode: WindowModeSetting) -> WindowMode {
    match mode {
        WindowModeSetting::Windowed => WindowMode::Windowed,
        WindowModeSetting::Borderless => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
        WindowModeSetting::Fullscreen => WindowMode::Fullscreen(MonitorSelection::Current, bevy::window::VideoModeSelection::Current),
    }
}

/// Builds the initial primary window from settings.
pub fn initial_window(settings: &ClientSettings) -> Window {
    let d = &settings.display;
    Window {
        title: "CORROSION".into(),
        name: Some("corrosion".into()),
        resolution: WindowResolution::new(d.resolution[0], d.resolution[1]),
        present_mode: present_mode(d.vsync),
        mode: window_mode(d.window_mode),
        ..default()
    }
}

fn apply_display_settings(
    settings: Res<ClientSettings>,
    mut applied: Local<Option<DisplaySettings>>,
    mut window: Query<&mut Window, With<PrimaryWindow>>,
) {
    let d = &settings.display;
    let Some(prev) = applied.as_ref() else {
        // The window was created from these settings already.
        *applied = Some(d.clone());
        return;
    };
    if prev == d {
        return;
    }
    let Ok(mut w) = window.single_mut() else { return };
    if prev.vsync != d.vsync {
        w.present_mode = present_mode(d.vsync);
    }
    if prev.window_mode != d.window_mode {
        w.mode = window_mode(d.window_mode);
    }
    if prev.resolution != d.resolution && d.window_mode == WindowModeSetting::Windowed {
        w.resolution.set(d.resolution[0] as f32, d.resolution[1] as f32);
    }
    *applied = Some(d.clone());
}

/// Sleeps at the end of the frame to honour `display.fps_limit`.
fn frame_limiter(settings: Res<ClientSettings>, mut last: Local<Option<Instant>>) {
    let limit = settings.display.fps_limit;
    let now = Instant::now();
    if limit > 0
        && let Some(prev) = *last
    {
        let target = Duration::from_secs_f64(1.0 / limit as f64);
        let elapsed = now - prev;
        if elapsed < target {
            std::thread::sleep(target - elapsed);
        }
    }
    *last = Some(Instant::now());
}
