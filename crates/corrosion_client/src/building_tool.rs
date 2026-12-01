//! Building plan (place pieces), deployable placement and the hammer menu.

use bevy::prelude::*;
use bevy::ui_widgets::Activate;
use bevy_renet::RenetClient;
use corrosion_gameplay::building::{BuildEnvironment, Building, PieceId, PieceKind, Placement, Tier};
use corrosion_gameplay::deployables::DeployableKind;
use corrosion_gameplay::structures::{StructureHit, obstructed_by};
use corrosion_network::ClientMessage;

use crate::game_state::LocalState;
use crate::net::{Data, send};
use crate::player::{LocalPlayer, Look, Motor, PlayerCamera};
use crate::remote::{RemoteEntity, RemotePlayerView};
use crate::structure_models::{deployable_mesh, piece_mesh};
use crate::structures::{ClientStructures, piece_transform};
use crate::ui::{backdrop, menu_button, panel, text, theme};
use crate::world::{GameWorld, RemovedObjects};
use crate::{AppState, InGameMenu};

pub struct BuildingToolPlugin;

impl Plugin for BuildingToolPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<BuildTool>()
            .init_resource::<ToolMode>()
            .add_systems(Startup, setup_ghost_assets)
            .add_systems(Update, (update_tool, tool_input).chain().run_if(in_state(InGameMenu::None)))
            .add_systems(OnExit(InGameMenu::None), hide_ghost)
            .add_systems(OnEnter(InGameMenu::BuildMenu), spawn_build_menu)
            .add_systems(OnEnter(InGameMenu::Hammer), spawn_hammer_menu)
            .add_systems(OnExit(AppState::InGame), |mut tool: ResMut<BuildTool>| tool.ghost = None);
    }
}

/// What the held item does with the primary button.
#[derive(Resource, Default, Clone, Copy, Debug, PartialEq)]
pub enum ToolMode {
    #[default]
    Swing,
    Build,
    Deploy(DeployableKind),
    /// Hammer while looking at a building piece.
    Hammer(PieceId),
}

impl ToolMode {
    pub fn allows_swing(self) -> bool {
        matches!(self, ToolMode::Swing)
    }
}

#[derive(Resource)]
pub struct BuildTool {
    pub kind: PieceKind,
    pub rotation: u8,
    ghost: Option<Entity>,
    ghost_key: Option<GhostKey>,
    pub valid: bool,
    aim: Vec3,
    pub hammer_target: Option<PieceId>,
    pub message: Option<String>,
}

impl BuildTool {
    pub fn aim(&self) -> Vec3 {
        self.aim
    }
}

impl Default for BuildTool {
    fn default() -> Self {
        Self { kind: PieceKind::Foundation, rotation: 0, ghost: None, ghost_key: None, valid: false, aim: Vec3::ZERO, hammer_target: None, message: None }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum GhostKey {
    Piece(PieceKind),
    Deployable(DeployableKind),
}

#[derive(Resource)]
struct GhostAssets {
    ok: Handle<StandardMaterial>,
    bad: Handle<StandardMaterial>,
}

#[derive(Component)]
struct Ghost;

fn setup_ghost_assets(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    let mk = |c: Color| StandardMaterial { base_color: c, alpha_mode: AlphaMode::Blend, unlit: true, ..default() };
    commands.insert_resource(GhostAssets {
        ok: materials.add(mk(Color::srgba(0.3, 0.9, 0.4, 0.38))),
        bad: materials.add(mk(Color::srgba(0.95, 0.25, 0.2, 0.38))),
    });
}

struct ClientEnv<'a> {
    world: &'a GameWorld,
    removed: &'a RemovedObjects,
    structures: &'a ClientStructures,
    players: &'a [Vec3],
}

impl BuildEnvironment for ClientEnv<'_> {
    fn ground_height(&self, x: f32, z: f32) -> f32 {
        self.world.generator.ground_height(x, z)
    }

    fn obstructed(&self, center: Vec3, half: Vec3, yaw: f32) -> bool {
        let removed = self.removed;
        obstructed_by(&self.world.objects, &|id| removed.contains(id), self.players, &mut self.structures.deployables.values(), center, half, yaw)
    }
}

/// Where deployables land: the floor or ground under the aim point.
fn deploy_surface(world: &GameWorld, structures: &ClientStructures, aim: Vec3) -> f32 {
    let ground = world.generator.ground_height(aim.x, aim.z);
    let floor = structures.index.raycast(aim + Vec3::Y * 0.8, -Vec3::Y, 1.6).map(|(h, _)| h.point.y);
    floor.map_or(ground, |f| f.max(ground))
}

fn nearest_doorway(structures: &ClientStructures, aim: Vec3) -> Option<(&Building, PieceId, Transform)> {
    let mut best: Option<(f32, &Building, PieceId, Transform)> = None;
    for b in structures.buildings.near(aim, 4.0) {
        for p in &b.pieces {
            if p.kind == PieceKind::Doorway {
                let d = b.to_world(p.slot.local_base() + Vec3::Y * 1.1).distance(aim);
                if d < 2.0 && best.as_ref().is_none_or(|x| d < x.0) {
                    best = Some((d, b, p.id, piece_transform(b, p.slot, 0, p.kind)));
                }
            }
        }
    }
    best.map(|(_, b, id, t)| (b, id, t))
}

fn update_tool(
    mut commands: Commands,
    mut tool: ResMut<BuildTool>,
    mut mode: ResMut<ToolMode>,
    local: Res<LocalState>,
    data: Res<Data>,
    world: Option<Res<GameWorld>>,
    removed: Res<RemovedObjects>,
    structures: Res<ClientStructures>,
    assets: Option<Res<GhostAssets>>,
    mut meshes: ResMut<Assets<Mesh>>,
    cam: Query<&GlobalTransform, With<PlayerCamera>>,
    player: Query<(&Motor, &Look), With<LocalPlayer>>,
    remotes: Query<&RemoteEntity, With<RemotePlayerView>>,
    mut ghosts: Query<(&mut Transform, &mut MeshMaterial3d<StandardMaterial>, &mut Visibility), With<Ghost>>,
) {
    let (Some(world), Some(assets)) = (world, assets) else { return };
    let (Ok(cam), Ok((motor, look))) = (cam.single(), player.single()) else { return };
    let origin = cam.translation();
    let dir = cam.forward().as_vec3();
    let held = local.active_item().map(|s| data.0.items.get(s.item));
    let deploy_kind = held.and_then(|d| d.deploys.as_deref()).and_then(DeployableKind::from_item);
    *mode = match held.map(|d| d.id.as_str()) {
        _ if local.dead.is_some() => ToolMode::Swing,
        Some("building_plan") => ToolMode::Build,
        Some("hammer") => match structures.index.raycast(origin, dir, 4.0) {
            Some((_, StructureHit::Piece(_, id))) => ToolMode::Hammer(id),
            _ => ToolMode::Swing,
        },
        _ => match deploy_kind {
            Some(k) => ToolMode::Deploy(k),
            None => ToolMode::Swing,
        },
    };
    let key = match *mode {
        ToolMode::Build => Some(GhostKey::Piece(tool.kind)),
        ToolMode::Deploy(k) => Some(GhostKey::Deployable(k)),
        _ => None,
    };
    if key.is_none() {
        if let Some(g) = tool.ghost.take() {
            commands.entity(g).try_despawn();
        }
        tool.ghost_key = None;
        return;
    }
    // (Re)create the ghost mesh when the tool changes.
    if tool.ghost_key != key || tool.ghost.is_none() {
        if let Some(g) = tool.ghost.take() {
            commands.entity(g).try_despawn();
        }
        let mesh = match key {
            Some(GhostKey::Piece(k)) => piece_mesh(k, Tier::Twig),
            Some(GhostKey::Deployable(k)) => deployable_mesh(k),
            None => unreachable!(),
        };
        let e = commands
            .spawn((
                Mesh3d(meshes.add(crate::objects::to_mesh(mesh))),
                MeshMaterial3d(assets.ok.clone()),
                Transform::default(),
                Visibility::Hidden,
                bevy::light::NotShadowCaster,
                Ghost,
                DespawnOnExit(AppState::InGame),
            ))
            .id();
        tool.ghost = Some(e);
        tool.ghost_key = key;
        return;
    }
    let Some(ghost) = tool.ghost else { return };
    let Ok((mut tf, mut mat, mut vis)) = ghosts.get_mut(ghost) else { return };

    // Aim point: where the view ray hits the world, or the end of the reach.
    let reach = 5.0;
    let hit = world.with_collision(&removed, Some(&structures.index), |col| col.raycast(origin, dir, reach));
    let aim = hit.map_or(origin + dir * reach, |(h, _)| h.point);
    tool.aim = aim;
    let mut players: Vec<Vec3> = remotes.iter().map(|r| r.position).collect();
    players.push(motor.state.position);
    let env = ClientEnv { world: &world, removed: &removed, structures: &structures, players: &players };

    match *mode {
        ToolMode::Build => {
            let placement: Placement = structures.buildings.resolve(&env, tool.kind, aim, look.yaw, tool.rotation);
            let result = structures.buildings.validate(&env, &placement, &|b: &Building| structures.is_mine(b.id));
            tool.valid = result.is_ok();
            tool.message = result.err().map(|e| e.to_string());
            *tf = match placement.building.and_then(|id| structures.buildings.get(id)) {
                Some(b) => piece_transform(b, placement.slot, placement.rotation, placement.kind),
                None => Transform::from_translation(placement.origin).with_rotation(Quat::from_rotation_y(placement.yaw)),
            };
        }
        ToolMode::Deploy(kind) => {
            if kind.is_door() {
                match nearest_doorway(&structures, aim) {
                    Some((b, _, t)) => {
                        tool.valid = structures.is_mine(b.id);
                        tool.message = (!tool.valid).then(|| "You are not authorised to build here".into());
                        *tf = Transform::from_translation(t.translation + t.rotation * Vec3::new(0.0, 0.0, 0.0)).with_rotation(t.rotation);
                    }
                    None => {
                        tool.valid = false;
                        tool.message = Some("Place doors in a doorway".into());
                        *tf = Transform::from_translation(aim).with_rotation(Quat::from_rotation_y(look.yaw));
                    }
                }
            } else {
                let y = deploy_surface(&world, &structures, aim);
                let pos = Vec3::new(aim.x, y, aim.z);
                let yaw = look.yaw + std::f32::consts::PI;
                let half = kind.half_extents();
                let blocked = env.obstructed(pos + Vec3::Y * (half.y + 0.05), half, yaw);
                tool.valid = !blocked && (aim.y - y).abs() <= 1.2;
                tool.message = blocked.then(|| "Something is in the way".into());
                *tf = Transform::from_translation(pos).with_rotation(Quat::from_rotation_y(yaw));
            }
        }
        _ => {}
    }
    mat.0 = if tool.valid { assets.ok.clone() } else { assets.bad.clone() };
    *vis = Visibility::Inherited;
}

fn tool_input(
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    mut tool: ResMut<BuildTool>,
    mode: Res<ToolMode>,
    player: Query<&Look, With<LocalPlayer>>,
    client: Option<ResMut<RenetClient>>,
    mut next: ResMut<NextState<InGameMenu>>,
) {
    let Some(mut client) = client else { return };
    let Ok(look) = player.single() else { return };
    match *mode {
        ToolMode::Build => {
            if keys.just_pressed(KeyCode::KeyR) {
                tool.rotation = (tool.rotation + 1) % 4;
            }
            if mouse.just_pressed(MouseButton::Right) {
                next.set(InGameMenu::BuildMenu);
            }
            if mouse.just_pressed(MouseButton::Left) {
                send(&mut client, &ClientMessage::Build { kind: tool.kind, aim: tool.aim, yaw: look.yaw, rotation: tool.rotation });
            }
        }
        ToolMode::Deploy(_) => {
            if mouse.just_pressed(MouseButton::Left) {
                send(&mut client, &ClientMessage::Deploy { aim: tool.aim, yaw: look.yaw + std::f32::consts::PI });
            }
        }
        ToolMode::Hammer(piece) => {
            if mouse.just_pressed(MouseButton::Left) {
                tool.hammer_target = Some(piece);
                next.set(InGameMenu::Hammer);
            }
        }
        ToolMode::Swing => {}
    }
}

fn hide_ghost(tool: Res<BuildTool>, mut q: Query<&mut Visibility, With<Ghost>>) {
    if let Some(g) = tool.ghost
        && let Ok(mut v) = q.get_mut(g)
    {
        *v = Visibility::Hidden;
    }
}

fn spawn_build_menu(mut commands: Commands, tool: Res<BuildTool>) {
    let current = tool.kind;
    commands.spawn((backdrop(), DespawnOnExit(InGameMenu::BuildMenu))).with_children(|root| {
        root.spawn(panel()).with_children(|p| {
            p.spawn((text("BUILDING PLAN", 26.0, theme::ACCENT), Node { margin: UiRect::bottom(px(12)), ..default() }));
            for kind in PieceKind::ALL {
                let (item, n) = Tier::Twig.cost_for(kind);
                let label = format!("{}   ({n} {item})", kind.label());
                let mut b = p.spawn(menu_button(&label));
                if kind == current {
                    b.insert(crate::ui::ThemedButton { selected: true });
                }
                b.observe(move |_: On<Activate>, mut tool: ResMut<BuildTool>, mut next: ResMut<NextState<InGameMenu>>| {
                    tool.kind = kind;
                    next.set(InGameMenu::None);
                });
            }
            p.spawn((text("R rotates · LMB places · pieces start as twig; upgrade them with a hammer", 13.0, theme::TEXT_DIM), Node { margin: UiRect::top(px(10)), ..default() }));
        });
    });
}

fn spawn_hammer_menu(mut commands: Commands, tool: Res<BuildTool>, structures: Res<ClientStructures>, local: Res<LocalState>, data: Res<Data>) {
    let Some(piece_id) = tool.hammer_target else { return };
    let Some((b, piece)) = structures.buildings.find_piece(piece_id) else { return };
    let mine = structures.is_mine(b.id);
    let piece = piece.clone();
    commands.spawn((backdrop(), DespawnOnExit(InGameMenu::Hammer))).with_children(|root| {
        root.spawn(panel()).with_children(|p| {
            p.spawn(text(format!("{} {}", piece.tier.label().to_uppercase(), piece.kind.label().to_uppercase()), 24.0, theme::ACCENT));
            p.spawn((
                text(format!("Health {:.0} / {:.0}   ·   Stability {:.0}%", piece.health, piece.tier.max_health(), piece.stability), 14.0, theme::TEXT_DIM),
                Node { margin: UiRect::bottom(px(12)), ..default() },
            ));
            if !mine {
                p.spawn(text("You are not authorised on this building.", 15.0, theme::BAD));
            } else {
                for tier in Tier::ALL.into_iter().filter(|t| *t > piece.tier) {
                    let (item, n) = tier.cost_for(piece.kind);
                    let have = data.0.items.id(item).map_or(0, |i| local.inventory.count(i));
                    let name = data.0.items.id(item).map_or(item.to_string(), |i| data.0.items.get(i).name.clone());
                    let label = format!("Upgrade to {}   ({n} {name}, have {have})", tier.label());
                    p.spawn(menu_button(&label)).observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>, mut next: ResMut<NextState<InGameMenu>>| {
                        if let Some(mut c) = client {
                            send(&mut c, &ClientMessage::Upgrade { piece: piece_id, tier });
                        }
                        next.set(InGameMenu::None);
                    });
                }
                if piece.kind == PieceKind::Stairs {
                    p.spawn(menu_button("Rotate")).observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>, mut next: ResMut<NextState<InGameMenu>>| {
                        if let Some(mut c) = client {
                            send(&mut c, &ClientMessage::Rotate { piece: piece_id });
                        }
                        next.set(InGameMenu::None);
                    });
                }
                p.spawn(menu_button("Demolish")).observe(move |_: On<Activate>, client: Option<ResMut<RenetClient>>, mut next: ResMut<NextState<InGameMenu>>| {
                    if let Some(mut c) = client {
                        send(&mut c, &ClientMessage::Demolish { piece: piece_id });
                    }
                    next.set(InGameMenu::None);
                });
            }
            p.spawn(menu_button("Close")).observe(|_: On<Activate>, mut next: ResMut<NextState<InGameMenu>>| next.set(InGameMenu::None));
        });
    });
}
