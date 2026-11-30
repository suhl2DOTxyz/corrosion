//! Renders the world's ruins: one merged, textured mesh per site.

use bevy::prelude::*;
use corrosion_world::ruins::{Ruin, RuinMaterial};

use crate::AppState;
use crate::models::{MeshBuilder, Surface};
use crate::objects::{ObjectMaterial, to_mesh};
use crate::world::GameWorld;

pub struct RuinsViewPlugin;

impl Plugin for RuinsViewPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, spawn_ruins.run_if(in_state(AppState::InGame)));
    }
}

#[derive(Component)]
pub struct RuinView(pub u32);

/// Mesh of one ruin, relative to its centre.
pub fn ruin_mesh(ruin: &Ruin) -> MeshBuilder {
    let mut m = MeshBuilder::default();
    for (i, p) in ruin.pieces.iter().enumerate() {
        // Pieces are axis-aligned in world space (quarter turns are baked in).
        let c = p.center - ruin.center;
        let (min, max) = (c - p.half, c + p.half);
        // Neighbouring blocks differ slightly, like weathered patches.
        let k = 0.88 + 0.12 * ((i * 7919) % 13) as f32 / 12.0;
        let (surface, color) = match p.material {
            RuinMaterial::Concrete => (Surface::Stone, [0.56 * k, 0.55 * k, 0.51 * k]),
            RuinMaterial::Brick => (Surface::Stone, [0.5 * k, 0.29 * k, 0.21 * k]),
            RuinMaterial::RustedMetal => (Surface::Metal, [0.5 * k, 0.36 * k, 0.26 * k]),
        };
        m.with_surface(surface, |m| crate::structure_models::cuboid(m, min, max, color));
    }
    m
}

fn spawn_ruins(
    mut commands: Commands,
    world: Option<Res<GameWorld>>,
    material: Option<Res<ObjectMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    existing: Query<(), With<RuinView>>,
) {
    let (Some(world), Some(material)) = (world, material) else { return };
    if !existing.is_empty() {
        return;
    }
    let ruins = world.generator.ruins();
    for ruin in &ruins.sites {
        commands.spawn((
            RuinView(ruin.index),
            Mesh3d(meshes.add(to_mesh(ruin_mesh(ruin)))),
            MeshMaterial3d(material.0.clone()),
            Transform::from_translation(ruin.center),
            DespawnOnExit(AppState::InGame),
            Name::new(ruin.kind.display_name()),
        ));
    }
    info!("Spawned {} ruins", ruins.sites.len());
}

#[cfg(test)]
mod tests {
    use super::*;
    use corrosion_world::{WorldGen, WorldSettings};

    #[test]
    fn every_ruin_has_a_textured_mesh() {
        let wg = WorldGen::new(WorldSettings::default());
        for ruin in &wg.ruins().sites {
            let m = ruin_mesh(ruin);
            assert_eq!(m.vertex_count(), ruin.pieces.len() * 36);
            assert!(m.surfaces.iter().all(|s| s[0] > 0.0), "all ruin faces are textured");
        }
    }
}
