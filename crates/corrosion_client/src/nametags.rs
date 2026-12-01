//! Name tags above other players: shown when they are near and in plain view
//! (not through walls, terrain or trees), fading out with distance.

use std::collections::HashMap;

use bevy::prelude::*;
use corrosion_network::anim;

use crate::AppState;
use crate::player::PlayerCamera;
use crate::remote::{RemoteEntity, RemotePlayerView};
use crate::structures::ClientStructures;
use crate::ui::text;
use crate::world::{GameWorld, RemovedObjects};

/// Tags are visible up to this distance (metres).
pub const TAG_RANGE: f32 = 28.0;

pub struct NameTagPlugin;

impl Plugin for NameTagPlugin {
    fn build(&self, app: &mut App) {
        // After the camera and remote players have moved this frame.
        app.add_systems(PostUpdate, update_tags.after(bevy::transform::TransformSystems::Propagate).run_if(in_state(AppState::InGame)));
    }
}

/// UI label following a remote player.
#[derive(Component)]
struct NameTag(Entity);

/// Line-of-sight results are refreshed a few times per second, not every frame.
#[derive(Default)]
struct SightCache(HashMap<Entity, (bool, f32)>);

#[allow(clippy::too_many_arguments)]
fn update_tags(
    mut commands: Commands,
    time: Res<Time>,
    world: Option<Res<GameWorld>>,
    removed: Res<RemovedObjects>,
    structures: Res<ClientStructures>,
    cam: Query<(&Camera, &GlobalTransform), With<PlayerCamera>>,
    players: Query<(Entity, &RemoteEntity, &RemotePlayerView, &GlobalTransform)>,
    mut tags: Query<(Entity, &NameTag, &mut Node, &mut TextColor, &mut Visibility)>,
    mut sight: Local<SightCache>,
) {
    let Ok((camera, cam_tf)) = cam.single() else { return };
    let eye = cam_tf.translation();
    let now = time.elapsed_secs();
    let mut tagged: HashMap<Entity, Entity> = HashMap::new();
    for (tag_entity, tag, ..) in &tags {
        if players.contains(tag.0) {
            tagged.insert(tag.0, tag_entity);
        } else {
            commands.entity(tag_entity).despawn();
        }
    }
    for (player, r, view, tf) in &players {
        if !tagged.contains_key(&player) {
            commands.spawn((
                text(view.name.clone(), 15.0, Color::WHITE),
                TextShadow { offset: Vec2::new(1.0, 1.0), color: Color::srgba(0.0, 0.0, 0.0, 0.85) },
                Node { position_type: PositionType::Absolute, ..default() },
                Visibility::Hidden,
                GlobalZIndex(5),
                NameTag(player),
                DespawnOnExit(AppState::InGame),
            ));
            continue;
        }
        let Ok((_, _, mut node, mut color, mut vis)) = tags.get_mut(tagged[&player]) else { continue };
        let head = tf.translation() + Vec3::Y * if r.flags & anim::CROUCH != 0 { 1.55 } else { 2.05 };
        let dist = head.distance(eye);
        let mut show = r.flags & anim::DEAD == 0 && dist < TAG_RANGE;
        if show {
            // Re-check line of sight four times a second.
            let entry = sight.0.entry(player).or_insert((false, -1.0));
            if now - entry.1 > 0.25 {
                let to = head - Vec3::Y * 0.3 - eye;
                let len = to.length();
                let blocked = world.as_ref().is_some_and(|w| {
                    w.with_collision(&removed, Some(&structures.index), |c| c.raycast(eye, to / len, len - 0.6)).is_some()
                });
                *entry = (!blocked, now);
            }
            show = entry.0;
        }
        let screen = show.then(|| camera.world_to_viewport(cam_tf, head).ok()).flatten();
        match screen {
            Some(p) => {
                // Centre the label over the head (approximate width from the name length).
                let width = view.name.chars().count() as f32 * 7.5;
                node.left = px(p.x - width / 2.0);
                node.top = px(p.y - 20.0);
                let fade = (1.0 - (dist - TAG_RANGE * 0.6) / (TAG_RANGE * 0.4)).clamp(0.0, 1.0);
                color.0 = Color::srgba(1.0, 1.0, 1.0, 0.25 + 0.7 * fade);
                *vis = Visibility::Inherited;
            }
            None => *vis = Visibility::Hidden,
        }
    }
    sight.0.retain(|e, _| players.contains(*e));
}
