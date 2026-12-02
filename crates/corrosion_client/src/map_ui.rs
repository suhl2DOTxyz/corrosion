//! Island map (M): the terrain rendered once per world in the background,
//! with roads, ruins (red), trading posts (green) and your position.

use std::sync::{Arc, Mutex};

use bevy::asset::RenderAssetUsages;
use bevy::prelude::*;
use bevy::render::render_resource::{Extent3d, TextureDimension, TextureFormat};
use corrosion_shared::WATER_LEVEL;
use corrosion_world::WorldGen;
use corrosion_world::ruins::RuinKind;

use crate::keys::{Action, Keybinds};
use crate::player::{LocalPlayer, Motor};
use crate::ui::{text, theme};
use crate::world::GameWorld;
use crate::{AppState, InGameMenu};

/// Map resolution in pixels (square).
pub const MAP_PX: usize = 512;

pub struct MapPlugin;

impl Plugin for MapPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<MapImage>()
            .add_systems(OnEnter(AppState::InGame), start_render)
            .add_systems(Update, (finish_render, update_map_loading.after(finish_render), toggle_map).run_if(in_state(AppState::InGame)))
            .add_systems(OnEnter(InGameMenu::Map), spawn_map)
            .add_systems(Update, move_marker.run_if(in_state(InGameMenu::Map)));
    }
}

#[derive(Resource, Default)]
pub struct MapImage {
    pub image: Option<Handle<Image>>,
    pending: Option<Arc<Mutex<Option<Vec<u8>>>>>,
}

const ROAD: [u8; 3] = [126, 88, 48];
const HOSTILE: [u8; 3] = [205, 45, 35];
const TRADER: [u8; 3] = [60, 200, 90];

/// Renders the island as RGBA pixels: shaded biomes, water by depth, roads and ruins.
pub fn render_map(wg: &WorldGen, px: usize) -> Vec<u8> {
    let size = wg.size();
    let scale = size / px as f32;
    let mut img = vec![255u8; px * px * 4];
    for y in 0..px {
        for x in 0..px {
            let (wx, wz) = ((x as f32 + 0.5) * scale, (y as f32 + 0.5) * scale);
            let s = wg.sample(wx, wz);
            let c = if s.height < WATER_LEVEL {
                let d = ((WATER_LEVEL - s.height) / 30.0).clamp(0.0, 1.0);
                [0.1 + 0.1 * (1.0 - d), 0.25 + 0.15 * (1.0 - d), 0.4 + 0.15 * (1.0 - d)]
            } else {
                let base = s.biome.ground_color();
                let n = wg.ground_normal(wx, wz);
                let shade = (0.75 + 0.5 * (-n.x * 0.6 - n.z * 0.6 + n.y * 0.5)).clamp(0.4, 1.3);
                [base[0] * shade, base[1] * shade, base[2] * shade]
            };
            let i = (y * px + x) * 4;
            for k in 0..3 {
                img[i + k] = (c[k].clamp(0.0, 1.0) * 255.0) as u8;
            }
        }
    }
    let mut plot = |wx: f32, wz: f32, rgb: [u8; 3]| {
        let (x, y) = ((wx / scale) as i64, (wz / scale) as i64);
        if x >= 0 && y >= 0 && (x as usize) < px && (y as usize) < px {
            let i = (y as usize * px + x as usize) * 4;
            img[i..i + 3].copy_from_slice(&rgb);
        }
    };
    let ruins = wg.ruins();
    for path in &ruins.roads.paths {
        for w in path.windows(2) {
            let steps = (w[0].distance(w[1]) / (scale * 0.5)).ceil().max(1.0) as usize;
            for k in 0..=steps {
                let p = w[0].lerp(w[1], k as f32 / steps as f32);
                plot(p.x, p.z, ROAD);
            }
        }
    }
    for r in &ruins.sites {
        let col = if r.kind == RuinKind::Village { TRADER } else { HOSTILE };
        for dx in -3i32..=3 {
            for dz in -3i32..=3 {
                // A square with a dark outline.
                let edge = dx.abs() == 3 || dz.abs() == 3;
                plot(r.center.x + dx as f32 * scale, r.center.z + dz as f32 * scale, if edge { [20, 20, 20] } else { col });
            }
        }
    }
    img
}

/// Renders the map on a background thread; `finish_render` picks it up.
fn spawn_render(map: &mut MapImage, world: &GameWorld) {
    let generator = Arc::clone(&world.generator);
    let slot = Arc::new(Mutex::new(None));
    map.pending = Some(Arc::clone(&slot));
    std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let pixels = render_map(&generator, MAP_PX);
        if let Ok(mut s) = slot.lock() {
            *s = Some(pixels);
            info!("Island map pixels rendered in {:.2}s", started.elapsed().as_secs_f32());
        }
    });
}

fn start_render(mut map: ResMut<MapImage>, world: Option<Res<GameWorld>>) {
    map.image = None;
    map.pending = None;
    if let Some(world) = world {
        spawn_render(&mut map, &world);
    }
}

fn finish_render(mut map: ResMut<MapImage>, mut images: ResMut<Assets<Image>>, world: Option<Res<GameWorld>>) {
    if map.image.is_none()
        && map.pending.is_none()
        && let Some(world) = world
    {
        // The world arrived after we entered the game: render now.
        spawn_render(&mut map, &world);
        return;
    }
    let Some(slot) = map.pending.as_ref() else { return };
    let Some(pixels) = slot.lock().ok().and_then(|mut s| s.take()) else { return };
    let image = Image::new(
        Extent3d { width: MAP_PX as u32, height: MAP_PX as u32, depth_or_array_layers: 1 },
        TextureDimension::D2,
        pixels,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::RENDER_WORLD,
    );
    map.image = Some(images.add(image));
    map.pending = None;
    info!("Island map image is ready");
}

fn toggle_map(binds: Res<Keybinds>, keys: Res<ButtonInput<KeyCode>>, state: Res<State<InGameMenu>>, mut next: ResMut<NextState<InGameMenu>>) {
    if !binds.just_pressed(Action::Map, &keys) {
        return;
    }
    match state.get() {
        InGameMenu::None => next.set(InGameMenu::Map),
        InGameMenu::Map => next.set(InGameMenu::None),
        _ => {}
    }
}

#[derive(Component)]
struct PlayerMarker;

#[derive(Component)]
struct MapRoot;

#[derive(Component)]
struct MapLoading;

fn spawn_map(mut commands: Commands, map: Res<MapImage>) {
    spawn_map_panel(&mut commands, map.image.clone());
}

fn spawn_map_panel(commands: &mut Commands, image: Option<Handle<Image>>) {
    commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                position_type: PositionType::Absolute,
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                row_gap: px(8),
                ..default()
            },
            BackgroundColor(Color::srgba(0.02, 0.02, 0.02, 0.75)),
            GlobalZIndex(40),
            MapRoot,
            DespawnOnExit(InGameMenu::Map),
        ))
        .with_children(|root| {
            let Some(image) = image else {
                root.spawn((text("Drawing the map…", 18.0, theme::TEXT_DIM), MapLoading));
                return;
            };
            root.spawn((
                ImageNode::new(image),
                Node { height: Val::Vh(82.0), aspect_ratio: Some(1.0), border: UiRect::all(px(2)), ..default() },
                BorderColor::all(theme::PANEL_BORDER),
            ))
            .with_children(|m| {
                m.spawn((
                    PlayerMarker,
                    Node {
                        position_type: PositionType::Absolute,
                        width: px(12),
                        height: px(12),
                        margin: UiRect::new(px(-6), px(0), px(-6), px(0)),
                        border: UiRect::all(px(2)),
                        border_radius: BorderRadius::MAX,
                        ..default()
                    },
                    BackgroundColor(Color::srgb(1.0, 0.85, 0.2)),
                    BorderColor::all(Color::BLACK),
                ));
            });
            root.spawn(text("Yellow: you  ·  Red: hostile ruins  ·  Green: trading posts  ·  Brown: roads  ·  M or Esc: close", 14.0, theme::TEXT_DIM));
        });
}

/// If the user opened the map while its background render was still running,
/// replace the loading panel as soon as the generated image becomes available.
fn update_map_loading(
    mut commands: Commands,
    map: Res<MapImage>,
    loading: Query<Entity, With<MapLoading>>,
    roots: Query<Entity, With<MapRoot>>,
) {
    let (Some(image), Ok(_), Ok(root)) = (map.image.clone(), loading.single(), roots.single()) else { return };
    commands.entity(root).despawn();
    spawn_map_panel(&mut commands, Some(image));
}

fn move_marker(world: Option<Res<GameWorld>>, player: Query<&Motor, With<LocalPlayer>>, mut marker: Query<&mut Node, With<PlayerMarker>>) {
    let (Some(world), Ok(motor), Ok(mut node)) = (world, player.single(), marker.single_mut()) else { return };
    let size = world.generator.size();
    let p = motor.state.position;
    node.left = percent((p.x / size * 100.0).clamp(0.0, 100.0));
    node.top = percent((p.z / size * 100.0).clamp(0.0, 100.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrosion_world::WorldSettings;

    #[test]
    fn map_shows_sea_land_and_marks_every_ruin() {
        let wg = WorldGen::new(WorldSettings::default());
        let px = 256;
        let img = render_map(&wg, px);
        assert_eq!(img.len(), px * px * 4);
        let at = |x: f32, z: f32| {
            let (ix, iy) = ((x / wg.size() * px as f32) as usize, (z / wg.size() * px as f32) as usize);
            let i = (iy * px + ix) * 4;
            [img[i], img[i + 1], img[i + 2]]
        };
        // The map corner is open sea (blue dominates).
        let sea = at(5.0, 5.0);
        assert!(sea[2] > sea[0], "corner is not water: {sea:?}");
        for r in &wg.ruins().sites {
            let want = if r.kind == RuinKind::Village { TRADER } else { HOSTILE };
            assert_eq!(at(r.center.x, r.center.z), want, "{:?} not marked", r.kind);
        }
    }
}
