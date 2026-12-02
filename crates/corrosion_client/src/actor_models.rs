//! Blender-authored mesh parts for animated wildlife, NPCs and survivors.
//!
//! The OBJ groups independently animated parts by a stable key; the remote
//! actor code attaches these meshes to the same body and limb transforms.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::math::Vec3;

use crate::models::{MeshBuilder, Surface};

const ACTORS: &str = include_str!("../../../assets/models/actors.obj");
static CATALOG: OnceLock<HashMap<String, MeshBuilder>> = OnceLock::new();

pub fn get(name: &str) -> Option<&'static MeshBuilder> {
    CATALOG.get_or_init(|| parse(ACTORS).unwrap_or_else(|error| panic!("invalid Blender actor catalog: {error}"))).get(name)
}

fn parse(source: &str) -> Result<HashMap<String, MeshBuilder>, String> {
    let mut positions = Vec::new();
    let mut models = HashMap::new();
    let mut current: Option<String> = None;
    let mut mesh = MeshBuilder::default();
    let mut color = [0.5, 0.4, 0.3];

    for (line_index, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("o") => {
                finish(&mut models, current.take(), std::mem::take(&mut mesh), line_index)?;
                current = Some(fields.next().ok_or_else(|| format!("line {} has no object name", line_index + 1))?.to_owned());
                mesh = MeshBuilder::default();
            }
            Some("v") => {
                let values: Result<Vec<f32>, _> = fields.map(str::parse).collect();
                let values = values.map_err(|_| format!("line {} has an invalid vertex", line_index + 1))?;
                if values.len() != 3 || values.iter().any(|value| !value.is_finite()) {
                    return Err(format!("line {} must have three finite vertex coordinates", line_index + 1));
                }
                positions.push(Vec3::new(values[0], values[1], values[2]));
            }
            Some("usemtl") => {
                let name = fields.next().ok_or_else(|| format!("line {} has no material name", line_index + 1))?;
                let (surface, tint) = material(name).ok_or_else(|| format!("line {} uses unknown material {name}", line_index + 1))?;
                mesh.surface = surface;
                color = tint;
            }
            Some("f") => {
                if current.is_none() {
                    return Err(format!("line {} has a face outside a model", line_index + 1));
                }
                let face: Result<Vec<usize>, ()> = fields
                    .map(|field| {
                        field
                            .split('/')
                            .next()
                            .unwrap_or_default()
                            .parse::<usize>()
                            .map_err(|_| ())?
                            .checked_sub(1)
                            .ok_or(())
                    })
                    .collect();
                let face = face.map_err(|_| format!("line {} has an invalid face index", line_index + 1))?;
                if face.len() < 3 || face.iter().any(|index| *index >= positions.len()) {
                    return Err(format!("line {} references an invalid face", line_index + 1));
                }
                for index in 1..face.len() - 1 {
                    mesh.tri(positions[face[0]], positions[face[index]], positions[face[index + 1]], color);
                }
            }
            Some("vt" | "vn" | "s" | "g" | "mtllib") | None => {}
            Some(_) => {}
        }
    }
    finish(&mut models, current, mesh, source.lines().count())?;
    if models.is_empty() {
        return Err("the file contains no actor models".into());
    }
    Ok(models)
}

fn finish(models: &mut HashMap<String, MeshBuilder>, name: Option<String>, mesh: MeshBuilder, line: usize) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    if mesh.indices.is_empty() {
        return Err(format!("actor part {name} has no triangles near line {}", line + 1));
    }
    if models.insert(name.clone(), mesh).is_some() {
        return Err(format!("duplicate actor part {name}"));
    }
    Ok(())
}

fn material(name: &str) -> Option<(Surface, [f32; 3])> {
    let tags = [
        ("wood_light", Surface::Wood),
        ("wood_dark", Surface::Wood),
        ("foliage", Surface::Foliage),
        ("metal", Surface::Metal),
        ("brass", Surface::Metal),
        ("rust", Surface::Metal),
        ("stone", Surface::Stone),
        ("cloth", Surface::Cloth),
        ("leather", Surface::Hide),
        ("hide", Surface::Hide),
        ("bone", Surface::Hide),
        ("paper", Surface::Plain),
        ("plain", Surface::Plain),
        ("wood", Surface::Wood),
    ];
    for (tag, surface) in tags {
        let Some(hex) = name.strip_prefix(tag).and_then(|tail| tail.strip_prefix('_')) else { continue };
        if hex.len() != 6 {
            return None;
        }
        let mut color = [0.0; 3];
        for (index, channel) in color.iter_mut().enumerate() {
            *channel = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()? as f32 / 255.0;
        }
        return Some((surface, color));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blender_actor_catalog_covers_all_animals_npcs_and_survivor_parts() {
        let models = parse(ACTORS).expect("Blender actor OBJ parses");
        let expected = [
            "animal_deer_body", "animal_deer_limb", "animal_rabbit_body", "animal_rabbit_limb",
            "animal_wolf_body", "animal_wolf_limb", "animal_bear_body", "animal_bear_limb",
            "animal_trader_body", "animal_trader_limb", "animal_scavenger_body", "animal_scavenger_limb",
            "human_torso", "human_head", "human_leg", "human_arm", "human_bag",
        ];
        assert_eq!(models.len(), expected.len());
        for name in expected {
            let mesh = models.get(name).unwrap_or_else(|| panic!("missing actor mesh {name}"));
            assert!(mesh.vertex_count() > 0, "{name} is empty");
            assert!(mesh.vertex_count() < 5_000, "{name} exceeds the 5,000-vertex part budget");
            assert_eq!(mesh.positions.len(), mesh.normals.len());
            assert_eq!(mesh.positions.len(), mesh.colors.len());
            assert_eq!(mesh.positions.len(), mesh.uvs.len());
            assert_eq!(mesh.positions.len(), mesh.surfaces.len());
            assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()), "{name} contains a non-finite vertex");
            assert!(mesh.indices.iter().all(|&index| (index as usize) < mesh.vertex_count()), "{name} has an invalid index");
        }
        assert_ne!(models["animal_deer_body"].positions, models["animal_wolf_body"].positions);
        assert_ne!(models["human_torso"].positions, models["human_head"].positions);
    }

    #[test]
    fn actor_catalog_parser_rejects_bad_materials_and_indices() {
        assert!(parse("o human_head\nv 0 0 0\nusemtl mystery_123456\nf 1 1 1\n").is_err());
        assert!(parse("o human_head\nv 0 0 0\nusemtl hide_888888\nf 0 1 1\n").is_err());
    }
}