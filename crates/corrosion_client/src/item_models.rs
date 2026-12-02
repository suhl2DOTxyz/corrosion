//! Blender-authored low-poly models for built-in inventory items.
//!
//! The embedded OBJ is grouped by stable item ID. Each material tag carries a
//! shared texture surface and an sRGB tint, so the models use CORROSION's
//! existing object material rather than introducing per-item draw materials.

use std::collections::HashMap;
use std::sync::OnceLock;

use bevy::math::Vec3;

use crate::models::{MeshBuilder, Surface};

const ITEM_MODELS: &str = include_str!("../../../assets/models/items.obj");
static CATALOG: OnceLock<HashMap<String, MeshBuilder>> = OnceLock::new();

/// Blender-authored mesh for a built-in item ID, if the catalog contains it.
pub fn get(item_id: &str) -> Option<&'static MeshBuilder> {
    catalog().get(item_id)
}

fn catalog() -> &'static HashMap<String, MeshBuilder> {
    CATALOG.get_or_init(|| parse_catalog(ITEM_MODELS).unwrap_or_else(|error| panic!("invalid Blender item model catalog: {error}")))
}

fn parse_catalog(source: &str) -> Result<HashMap<String, MeshBuilder>, String> {
    let mut positions = Vec::new();
    let mut models = HashMap::new();
    let mut current_name: Option<String> = None;
    let mut mesh = MeshBuilder::default();
    let mut color = [0.55, 0.45, 0.34];

    for (line_index, line) in source.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split_whitespace();
        match fields.next() {
            Some("o") => {
                finish_model(&mut models, current_name.take(), std::mem::take(&mut mesh), line_index)?;
                let name = fields.next().ok_or_else(|| format!("line {} has no object name", line_index + 1))?;
                current_name = Some(name.strip_prefix("item_").ok_or_else(|| format!("line {} has an unexpected object name {name}", line_index + 1))?.to_owned());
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
                if current_name.is_none() {
                    return Err(format!("line {} has a face outside an item object", line_index + 1));
                }
                let face: Result<Vec<usize>, ()> = fields
                    .map(|field| {
                        let raw = field.split('/').next().unwrap_or_default().parse::<usize>().map_err(|_| ())?;
                        raw.checked_sub(1).ok_or(())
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
    finish_model(&mut models, current_name, mesh, source.lines().count())?;
    if models.is_empty() {
        return Err("the file contains no item models".into());
    }
    Ok(models)
}

fn finish_model(
    models: &mut HashMap<String, MeshBuilder>,
    name: Option<String>,
    mesh: MeshBuilder,
    line_index: usize,
) -> Result<(), String> {
    let Some(name) = name else { return Ok(()) };
    if mesh.indices.is_empty() {
        return Err(format!("item model {name} has no triangles near line {}", line_index + 1));
    }
    if models.insert(name.clone(), mesh).is_some() {
        return Err(format!("duplicate item model {name}"));
    }
    Ok(())
}

fn material(name: &str) -> Option<(Surface, [f32; 3])> {
    let prefixes = [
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
    for (prefix, surface) in prefixes {
        let Some(hex) = name.strip_prefix(prefix).and_then(|tail| tail.strip_prefix('_')) else { continue };
        if hex.len() != 6 {
            return None;
        }
        let mut channels = [0.0; 3];
        for (index, channel) in channels.iter_mut().enumerate() {
            *channel = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()? as f32 / 255.0;
        }
        return Some((surface, channels));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blender_catalog_covers_every_builtin_item_with_valid_meshes() {
        let models = parse_catalog(ITEM_MODELS).expect("Blender OBJ catalog parses");
        let registry = corrosion_items::ItemRegistry::builtin();
        assert_eq!(models.len(), registry.len());
        for (_, definition) in registry.iter() {
            let mesh = models.get(&definition.id).unwrap_or_else(|| panic!("missing Blender model for {}", definition.id));
            assert!(mesh.vertex_count() >= 3, "{} is empty", definition.id);
            assert_eq!(mesh.positions.len(), mesh.normals.len(), "{} normals", definition.id);
            assert_eq!(mesh.positions.len(), mesh.colors.len(), "{} colors", definition.id);
            assert_eq!(mesh.positions.len(), mesh.uvs.len(), "{} UVs", definition.id);
            assert_eq!(mesh.positions.len(), mesh.surfaces.len(), "{} surfaces", definition.id);
            assert!(mesh.positions.iter().flatten().all(|value| value.is_finite()), "{} has a non-finite vertex", definition.id);
            assert!(mesh.indices.iter().all(|&index| (index as usize) < mesh.vertex_count()), "{} has an invalid index", definition.id);
        }
        assert_ne!(models["stone_hatchet"].positions, models["metal_hatchet"].positions);
        assert_ne!(models["stone_pickaxe"].positions, models["metal_pickaxe"].positions);
        assert_ne!(models["stone"].positions, models["torch"].positions);
    }

    #[test]
    fn parser_rejects_bad_materials_indices_and_duplicate_ids() {
        assert!(parse_catalog("o item_test\nv 0 0 0\nusemtl mystery_123456\nf 1 1 1\n").is_err());
        assert!(parse_catalog("o item_test\nv 0 0 0\nusemtl stone_888888\nf 0 1 1\n").is_err());
        assert!(parse_catalog("o item_test\nv 0 0 0\nusemtl stone_888888\nf 1 1 1\no item_test\n").is_err());
    }
}