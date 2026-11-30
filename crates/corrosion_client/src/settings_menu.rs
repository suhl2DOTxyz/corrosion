//! Settings overlay (from the main menu or pause menu). Changes apply
//! immediately and are saved when the panel is closed.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;

use crate::keys::{Action, bindable, key_name};
use crate::settings::{ClientSettings, Quality, ShadowQuality, WindowModeSetting};
use crate::ui::{ThemedButton, menu_button, small_button, text, theme};

pub struct SettingsMenuPlugin;

impl Plugin for SettingsMenuPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SettingsOpen>()
            .init_resource::<Rebinding>()
            .add_systems(Update, (open_close, refresh_values, capture_rebind).chain());
    }
}

/// Whether the settings panel is shown.
#[derive(Resource, Default)]
pub struct SettingsOpen(pub bool);

/// Action currently waiting for a key press.
#[derive(Resource, Default)]
struct Rebinding(Option<Action>);

#[derive(Component)]
struct SettingsRoot;

/// Adjustable setting rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Opt {
    Resolution,
    WindowMode,
    VSync,
    FpsLimit,
    Quality,
    RenderDistance,
    Shadows,
    Fov,
    HeadBob,
    Sensitivity,
    InvertY,
    Master,
    Effects,
    Ambient,
    UiVolume,
    HostFriends,
    HostEos,
}

const RESOLUTIONS: [[u32; 2]; 7] = [[1280, 720], [1366, 768], [1600, 900], [1920, 1080], [2560, 1080], [2560, 1440], [3840, 2160]];
const FPS_LIMITS: [u32; 7] = [0, 30, 60, 90, 120, 144, 240];

#[derive(Component)]
struct OptValue(Opt);

#[derive(Component)]
struct BindValue(Action);

fn cycle<T: PartialEq + Copy>(list: &[T], current: T, delta: i32) -> T {
    let i = list.iter().position(|v| *v == current).unwrap_or(0) as i32;
    list[(i + delta).rem_euclid(list.len() as i32) as usize]
}

fn adjust(opt: Opt, delta: i32, s: &mut ClientSettings) {
    let d = delta as f32;
    match opt {
        Opt::Resolution => s.display.resolution = cycle(&RESOLUTIONS, s.display.resolution, delta),
        Opt::WindowMode => {
            s.display.window_mode = cycle(&[WindowModeSetting::Windowed, WindowModeSetting::Borderless, WindowModeSetting::Fullscreen], s.display.window_mode, delta)
        }
        Opt::VSync => s.display.vsync = !s.display.vsync,
        Opt::FpsLimit => s.display.fps_limit = cycle(&FPS_LIMITS, s.display.fps_limit, delta),
        Opt::Quality => s.graphics.quality = cycle(&Quality::ALL, s.graphics.quality, delta),
        Opt::RenderDistance => s.graphics.render_distance = (s.graphics.render_distance + 64.0 * d).clamp(192.0, 2048.0),
        Opt::Shadows => s.graphics.shadows = cycle(&ShadowQuality::ALL, s.graphics.shadows, delta),
        Opt::Fov => s.graphics.fov_degrees = (s.graphics.fov_degrees + 5.0 * d).clamp(60.0, 110.0),
        Opt::HeadBob => s.graphics.head_bob = !s.graphics.head_bob,
        Opt::Sensitivity => s.controls.mouse_sensitivity = ((s.controls.mouse_sensitivity + 0.1 * d) * 10.0).round().clamp(1.0, 50.0) / 10.0,
        Opt::InvertY => s.controls.invert_y = !s.controls.invert_y,
        Opt::Master => s.audio.master_volume = ((s.audio.master_volume + 0.1 * d) * 10.0).round().clamp(0.0, 10.0) / 10.0,
        Opt::Effects => s.audio.effects_volume = ((s.audio.effects_volume + 0.1 * d) * 10.0).round().clamp(0.0, 10.0) / 10.0,
        Opt::Ambient => s.audio.ambient_volume = ((s.audio.ambient_volume + 0.1 * d) * 10.0).round().clamp(0.0, 10.0) / 10.0,
        Opt::UiVolume => s.audio.ui_volume = ((s.audio.ui_volume + 0.1 * d) * 10.0).round().clamp(0.0, 10.0) / 10.0,
        Opt::HostFriends => s.hosting.allow_friends = !s.hosting.allow_friends,
        Opt::HostEos => s.hosting.eos = !s.hosting.eos,
    }
}

fn value_text(opt: Opt, s: &ClientSettings) -> String {
    let on = |b: bool| if b { "On" } else { "Off" }.to_string();
    let pct = |v: f32| format!("{:.0}%", v * 100.0);
    match opt {
        Opt::Resolution => format!("{} x {}", s.display.resolution[0], s.display.resolution[1]),
        Opt::WindowMode => match s.display.window_mode {
            WindowModeSetting::Windowed => "Windowed",
            WindowModeSetting::Borderless => "Borderless",
            WindowModeSetting::Fullscreen => "Fullscreen",
        }
        .into(),
        Opt::VSync => on(s.display.vsync),
        Opt::FpsLimit => {
            if s.display.fps_limit == 0 {
                "Unlimited".into()
            } else {
                format!("{}", s.display.fps_limit)
            }
        }
        Opt::Quality => s.graphics.quality.label().into(),
        Opt::RenderDistance => format!("{:.0} m", s.graphics.render_distance),
        Opt::Shadows => s.graphics.shadows.label().into(),
        Opt::Fov => format!("{:.0}°", s.graphics.fov_degrees),
        Opt::HeadBob => on(s.graphics.head_bob),
        Opt::Sensitivity => format!("{:.1}", s.controls.mouse_sensitivity),
        Opt::InvertY => on(s.controls.invert_y),
        Opt::Master => pct(s.audio.master_volume),
        Opt::Effects => pct(s.audio.effects_volume),
        Opt::Ambient => pct(s.audio.ambient_volume),
        Opt::UiVolume => pct(s.audio.ui_volume),
        Opt::HostFriends => {
            if s.hosting.allow_friends {
                format!("On (UDP {})", s.hosting.port)
            } else {
                "Off".into()
            }
        }
        Opt::HostEos => match (s.hosting.eos, corrosion_eos::check_available()) {
            (false, _) => "Off".into(),
            (true, Ok(_)) => "On (join code)".into(),
            (true, Err(_)) => "On (EOS not set up)".into(),
        },
    }
}

fn label(opt: Opt) -> &'static str {
    match opt {
        Opt::Resolution => "Resolution",
        Opt::WindowMode => "Window mode",
        Opt::VSync => "VSync",
        Opt::FpsLimit => "FPS limit",
        Opt::Quality => "Graphics quality",
        Opt::RenderDistance => "Render distance",
        Opt::Shadows => "Shadow quality",
        Opt::Fov => "Field of view",
        Opt::HeadBob => "Head bob",
        Opt::Sensitivity => "Mouse sensitivity",
        Opt::InvertY => "Invert mouse Y",
        Opt::Master => "Master volume",
        Opt::Effects => "Effects volume",
        Opt::Ambient => "Ambient volume",
        Opt::UiVolume => "Interface volume",
        Opt::HostFriends => "Friends can join",
        Opt::HostEos => "Share over EOS",
    }
}

fn section(parent: &mut ChildSpawnerCommands, title: &str) {
    parent.spawn((text(title, 15.0, theme::ACCENT), Node { margin: UiRect::new(px(0), px(0), px(14), px(6)), ..default() }));
}

fn option_row(parent: &mut ChildSpawnerCommands, opt: Opt, s: &ClientSettings) {
    parent
        .spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, height: px(36), ..default() })
        .with_children(|row| {
            row.spawn((text(label(opt), 16.0, theme::TEXT), Node { width: px(200), ..default() }));
            row.spawn(small_button("<")).observe(move |_: On<Activate>, mut s: ResMut<ClientSettings>| adjust(opt, -1, &mut s));
            row.spawn((
                text(value_text(opt, s), 16.0, theme::TEXT),
                OptValue(opt),
                Node { width: px(150), justify_content: JustifyContent::Center, ..default() },
                TextLayout::justify(Justify::Center),
            ));
            row.spawn(small_button(">")).observe(move |_: On<Activate>, mut s: ResMut<ClientSettings>| adjust(opt, 1, &mut s));
        });
}

fn open_close(
    mut commands: Commands,
    open: Res<SettingsOpen>,
    settings: Res<ClientSettings>,
    roots: Query<Entity, With<SettingsRoot>>,
) {
    if !open.is_changed() {
        return;
    }
    for e in &roots {
        commands.entity(e).despawn();
    }
    if !open.0 {
        return;
    }
    let s = settings.clone();
    commands
        .spawn((
            SettingsRoot,
            Node {
                width: percent(100),
                height: percent(100),
                position_type: PositionType::Absolute,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            BackgroundColor(theme::BACKDROP),
            GlobalZIndex(90),
        ))
        .with_children(|root| {
            root.spawn((
                Node {
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(24)),
                    border: UiRect::all(px(1)),
                    max_height: percent(92),
                    ..default()
                },
                BackgroundColor(theme::PANEL),
                BorderColor::all(theme::PANEL_BORDER),
            ))
            .with_children(|panel| {
                panel.spawn(text("SETTINGS", 30.0, theme::ACCENT));
                panel
                    .spawn(Node { flex_direction: FlexDirection::Row, column_gap: px(36), overflow: Overflow::scroll_y(), ..default() })
                    .with_children(|cols| {
                        cols.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|c| {
                            section(c, "DISPLAY");
                            for o in [Opt::Resolution, Opt::WindowMode, Opt::VSync, Opt::FpsLimit] {
                                option_row(c, o, &s);
                            }
                            section(c, "GRAPHICS");
                            for o in [Opt::Quality, Opt::RenderDistance, Opt::Shadows, Opt::Fov, Opt::HeadBob] {
                                option_row(c, o, &s);
                            }
                            section(c, "AUDIO");
                            for o in [Opt::Master, Opt::Effects, Opt::Ambient, Opt::UiVolume] {
                                option_row(c, o, &s);
                            }
                        });
                        cols.spawn(Node { flex_direction: FlexDirection::Column, ..default() }).with_children(|c| {
                            section(c, "SINGLE PLAYER");
                            option_row(c, Opt::HostFriends, &s);
                            option_row(c, Opt::HostEos, &s);
                            c.spawn(text("Applies next time you press Play. See README: playit.gg", 12.0, theme::TEXT_DIM));
                            section(c, "MOUSE");
                            for o in [Opt::Sensitivity, Opt::InvertY] {
                                option_row(c, o, &s);
                            }
                            section(c, "KEY BINDINGS  (click, then press a key)");
                            let binds = crate::keys::Keybinds::from_settings(&s);
                            for a in Action::ALL {
                                c.spawn(Node { flex_direction: FlexDirection::Row, align_items: AlignItems::Center, height: px(32), ..default() })
                                    .with_children(|row| {
                                        row.spawn((text(a.label(), 15.0, theme::TEXT), Node { width: px(190), ..default() }));
                                        row.spawn(small_button(key_name(binds.key(a))))
                                            .insert(BindValue(a))
                                            .observe(move |_: On<Activate>, mut r: ResMut<Rebinding>| r.0 = Some(a));
                                    });
                            }
                            c.spawn(text("Fixed: 1-6 hotbar, mouse wheel, LMB/RMB, Esc, F3, F12", 13.0, theme::TEXT_DIM));
                        });
                    });
                panel
                    .spawn(Node { flex_direction: FlexDirection::Row, column_gap: px(12), margin: UiRect::top(px(16)), ..default() })
                    .with_children(|row| {
                        row.spawn(menu_button("Save and close")).observe(|_: On<Activate>, mut open: ResMut<SettingsOpen>, settings: Res<ClientSettings>| {
                            if let Err(e) = settings.save() {
                                warn!("Could not save settings: {e}");
                            } else {
                                info!("Settings saved");
                            }
                            open.0 = false;
                        });
                        row.spawn(menu_button("Reset to defaults")).observe(|_: On<Activate>, mut s: ResMut<ClientSettings>, mut open: ResMut<SettingsOpen>| {
                            let name = s.player.name.clone();
                            *s = ClientSettings::default();
                            s.player.name = name;
                            // Rebuild the panel so every value refreshes.
                            open.set_changed();
                        });
                    });
            });
        });
}

fn refresh_values(
    settings: Res<ClientSettings>,
    rebinding: Res<Rebinding>,
    mut values: Query<(&OptValue, &mut Text)>,
    mut binds: Query<(&BindValue, &Children, &mut ThemedButton)>,
    mut texts: Query<&mut Text, Without<OptValue>>,
) {
    if !settings.is_changed() && !rebinding.is_changed() {
        return;
    }
    for (v, mut t) in &mut values {
        t.0 = value_text(v.0, &settings);
    }
    let kb = crate::keys::Keybinds::from_settings(&settings);
    for (b, children, mut themed) in &mut binds {
        let waiting = rebinding.0 == Some(b.0);
        themed.selected = waiting;
        if let Some(&child) = children.first()
            && let Ok(mut t) = texts.get_mut(child)
        {
            t.0 = if waiting { "...".into() } else { key_name(kb.key(b.0)).into() };
        }
    }
}

fn capture_rebind(keys: Res<ButtonInput<KeyCode>>, mut rebinding: ResMut<Rebinding>, mut settings: ResMut<ClientSettings>) {
    let Some(action) = rebinding.0 else { return };
    if keys.just_pressed(KeyCode::Escape) {
        rebinding.0 = None;
        return;
    }
    if let Some(k) = keys.get_just_pressed().copied().find(|k| bindable(*k)) {
        settings.controls.keys.insert(action.id().into(), key_name(k).into());
        rebinding.0 = None;
    }
}
