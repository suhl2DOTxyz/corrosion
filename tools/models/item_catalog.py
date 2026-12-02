"""Author the built-in inventory's low-poly 3D models in Blender.

Run with Blender's Python console/MCP. The item IDs and icon colours are read
from assets/data/items.ron so the exported model catalog stays aligned with
the shipped data. OBJ object names are ``item_<id>`` and material names encode
the shared surface tag plus an sRGB tint (for example ``wood_8c6138``).
"""

from __future__ import annotations

import math
import os
import re

import bpy
from mathutils import Vector


ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../.."))
ITEMS_PATH = os.path.join(ROOT, "assets", "data", "items.ron")
MODEL_DIR = os.path.join(ROOT, "assets", "models")
OBJ_PATH = os.path.join(MODEL_DIR, "items.obj")
BLEND_PATH = os.path.join(MODEL_DIR, "item_catalog.blend")
PREVIEW_PATH = os.path.join(ROOT, "target", "item_catalog_preview.png")
GRID_COLUMNS = 8
GRID_SPACING = 1.65


def item_definitions():
    source = open(ITEMS_PATH, encoding="utf-8").read()
    records = re.findall(r'\(id:\s*"([^\"]+)"(.*?)(?=\n\s*\(id:|\n\])', source, re.S)
    result = []
    for item_id, body in records:
        category = re.search(r"category:\s*(\w+)", body)
        icon = re.search(r'icon:\s*\(shape:\s*"([^\"]+)"', body)
        if not category or not icon:
            raise RuntimeError(f"cannot read category/icon for {item_id}")
        primary = re.search(r"primary:\s*\(([^)]*)\)", body)
        secondary = re.search(r"secondary:\s*\(([^)]*)\)", body)
        rgb = lambda m, fallback: tuple(float(v.strip()) for v in m.group(1).split(",")) if m else fallback
        p = rgb(primary, (0.55, 0.45, 0.34))
        s = rgb(secondary, (0.55, 0.5, 0.45))
        result.append({"id": item_id, "category": category.group(1), "shape": icon.group(1), "primary": p, "secondary": s})
    if not result:
        raise RuntimeError("no item definitions were read")
    return result


def build_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for collection in list(bpy.data.collections):
        bpy.data.collections.remove(collection)
    scene = bpy.context.scene
    assets = bpy.data.collections.new("CORROSION Item Models")
    scene.collection.children.link(assets)
    stage = bpy.data.collections.new("Item Catalog Preview")
    scene.collection.children.link(stage)
    material_cache = {}

    def material(surface, color, roughness=0.82, metallic=0.0):
        color = tuple(max(0.0, min(1.0, c)) for c in color[:3])
        rgb = tuple(round(c * 255) for c in color)
        name = f"{surface}_{rgb[0]:02x}{rgb[1]:02x}{rgb[2]:02x}"
        if name in material_cache:
            return material_cache[name]
        mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
        mat.diffuse_color = (*color, 1.0)
        mat.use_nodes = True
        bsdf = mat.node_tree.nodes.get("Principled BSDF")
        bsdf.inputs["Base Color"].default_value = (*color, 1.0)
        bsdf.inputs["Roughness"].default_value = roughness
        bsdf.inputs["Metallic"].default_value = metallic
        material_cache[name] = mat
        return mat

    def move_to_model(obj):
        for owner in list(obj.users_collection):
            owner.objects.unlink(obj)
        assets.objects.link(obj)
        return obj

    def finish(obj, surface, color, bevel=0.0, roughness=0.82, metallic=0.0):
        move_to_model(obj)
        obj.data.materials.clear()
        obj.data.materials.append(material(surface, color, roughness, metallic))
        if bevel > 0.0:
            mod = obj.modifiers.new("Small worn edge", "BEVEL")
            mod.width = bevel
            mod.segments = 1
            bpy.context.view_layer.objects.active = obj
            bpy.ops.object.modifier_apply(modifier=mod.name)
        for face in obj.data.polygons:
            face.use_smooth = False
        return obj

    def box(name, loc, size, surface, color, bevel=0.006, roughness=0.82, metallic=0.0):
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=loc)
        obj = bpy.context.object
        obj.dimensions = size
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        return finish(obj, surface, color, min(bevel, min(size) * 0.2), roughness, metallic)

    def rod(name, start, end, radius, surface, color, vertices=8, radius_end=None):
        start, end = Vector(start), Vector(end)
        axis = end - start
        bpy.ops.mesh.primitive_cone_add(
            vertices=vertices,
            radius1=radius if radius_end is None else radius_end,
            radius2=radius,
            depth=axis.length,
            location=(start + end) * 0.5,
        )
        obj = bpy.context.object
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = Vector((0.0, 0.0, 1.0)).rotation_difference(axis.normalized())
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        obj.name = name
        return finish(obj, surface, color, 0.0, 0.78, 0.0 if surface != "metal" else 0.35)

    def ico(name, loc, scale, surface, color, subdivisions=1):
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=subdivisions, radius=1.0, location=loc)
        obj = bpy.context.object
        obj.scale = scale
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def sphere(name, loc, scale, surface, color):
        bpy.ops.mesh.primitive_uv_sphere_add(segments=8, ring_count=4, radius=1.0, location=loc)
        obj = bpy.context.object
        obj.scale = scale
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def torus(name, loc, major, minor, surface, color, rotation=None):
        bpy.ops.mesh.primitive_torus_add(major_radius=major, minor_radius=minor, major_segments=12, minor_segments=4, location=loc)
        obj = bpy.context.object
        if rotation:
            obj.rotation_euler = rotation
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def polygon_xz(name, points, front_y, thickness, surface, color):
        n = len(points)
        vertices = [(x, front_y, z) for x, z in points] + [(x, front_y + thickness, z) for x, z in points]
        faces = []
        for i in range(1, n - 1):
            faces.extend(((0, i, i + 1), (n, n + i + 1, n + i)))
        for i in range(n):
            j = (i + 1) % n
            faces.append((i, j, n + j, n + i))
        mesh = bpy.data.meshes.new(name + "Mesh")
        mesh.from_pydata(vertices, [], faces)
        mesh.materials.append(material(surface, color, 0.78, 0.25 if surface == "metal" else 0.0))
        obj = bpy.data.objects.new(name, mesh)
        assets.objects.link(obj)
        return obj

    def blade(name, center_z, points, thickness, color, surface="metal"):
        return polygon_xz(name, [(x, z + center_z) for x, z in points], -0.045, thickness, surface, color)

    def wrap_grip(color):
        for i in range(5):
            z = -0.17 + i * 0.045
            rod("Cross-wrapped grip", (-0.024, -0.014, z), (0.024, 0.014, z + 0.026), 0.028, "leather", color, 6)

    def make_hatchet(item_id, p, s, metal):
        wood = p if not metal else (0.32, 0.22, 0.14)
        head_surface = "metal" if metal else "stone"
        head_color = s if metal else (0.54, 0.53, 0.49)
        rod("Ash handle", (0.0, 0.0, -0.31), (0.0, 0.0, 0.2), 0.035, "wood", wood, 8, 0.026)
        wrap_grip((0.27, 0.18, 0.11))
        if metal:
            blade("Forged axe cheek", 0.19, [(-0.02, -0.11), (-0.14, -0.16), (-0.22, -0.08), (-0.20, 0.06), (-0.12, 0.16), (-0.02, 0.10)], 0.09, head_color)
            box("Eye collar", (0.0, -0.01, 0.18), (0.12, 0.11, 0.09), "metal", (0.32, 0.34, 0.35), 0.012, metallic=0.55)
            ico("Axe rivet", (-0.075, -0.099, 0.18), (0.018, 0.009, 0.018), "metal", (0.72, 0.73, 0.72))
        else:
            blade("Knapped stone axe", 0.2, [(-0.01, -0.09), (-0.12, -0.13), (-0.22, -0.04), (-0.18, 0.09), (-0.09, 0.14), (-0.01, 0.08)], 0.12, head_color, "stone")
            for z in (0.14, 0.23):
                rod("Rawhide binding", (-0.05, -0.07, z), (0.05, -0.07, z), 0.012, "leather", (0.47, 0.32, 0.18), 6)

    def make_pickaxe(p, s, metal):
        wood = (0.32, 0.22, 0.14) if metal else p
        rod("Pick handle", (0.0, 0.0, -0.32), (0.0, 0.0, 0.19), 0.033, "wood", wood, 8, 0.025)
        wrap_grip((0.25, 0.17, 0.11))
        if metal:
            blade("Forged pick head", 0.22, [(-0.25, 0.02), (-0.16, 0.08), (-0.04, 0.03), (0.0, -0.01), (0.04, 0.03), (0.16, 0.08), (0.25, 0.02), (0.18, -0.04), (0.03, -0.03), (-0.03, -0.03), (-0.18, -0.04)], 0.07, s)
            box("Pick eye", (0.0, -0.012, 0.2), (0.09, 0.1, 0.09), "metal", (0.34, 0.35, 0.36), 0.01, metallic=0.5)
        else:
            blade("Stone pick head", 0.22, [(-0.25, 0.01), (-0.12, 0.06), (-0.03, 0.03), (0.04, 0.09), (0.2, 0.08), (0.28, 0.02), (0.17, -0.05), (0.03, -0.03), (-0.04, -0.06), (-0.19, -0.04)], 0.11, s, "stone")
            rod("Fiber binding", (-0.05, -0.07, 0.17), (0.05, -0.07, 0.17), 0.014, "leather", (0.52, 0.35, 0.19), 6)

    def make_torch(p):
        rod("Torch stave", (0.0, 0.0, -0.31), (0.0, 0.0, 0.22), 0.027, "wood", p, 7, 0.02)
        for i in range(6):
            z = 0.06 + i * 0.035
            rod("Oil-soaked rag wrap", (-0.035, -0.015, z), (0.035, 0.015, z + 0.045), 0.034, "cloth", (0.29, 0.23, 0.16), 6)
        ico("Coal bed", (0.0, 0.0, 0.31), (0.065, 0.06, 0.05), "plain", (0.16, 0.1, 0.07))
        polygon_xz("Outer flame", [(-0.055, 0.28), (-0.08, 0.36), (-0.025, 0.34), (0.0, 0.47), (0.035, 0.37), (0.07, 0.34), (0.04, 0.28)], -0.025, 0.05, "plain", (0.95, 0.25, 0.045))
        polygon_xz("Inner flame", [(-0.025, 0.29), (-0.03, 0.35), (0.0, 0.42), (0.025, 0.35), (0.02, 0.29)], -0.055, 0.02, "plain", (1.0, 0.72, 0.18))

    def make_knife(p, s, cleaver=False):
        grip = (0.28, 0.18, 0.1)
        rod("Knife grip", (0.0, 0.0, -0.23), (0.0, 0.0, -0.02), 0.035, "wood", grip, 7, 0.03)
        for z in (-0.16, -0.08):
            ico("Grip rivet", (0.0, -0.036, z), (0.014, 0.008, 0.014), "metal", (0.6, 0.58, 0.5))
        if cleaver:
            blade("Salvaged cleaver", 0.08, [(-0.02, -0.04), (-0.02, 0.20), (0.04, 0.24), (0.17, 0.24), (0.21, 0.18), (0.18, 0.02), (0.08, -0.04)], 0.045, s)
            box("Cleaver spine patch", (0.11, -0.071, 0.2), (0.09, 0.012, 0.035), "rust", (0.42, 0.2, 0.1), 0.002)
        else:
            blade("Bone knife blade", 0.035, [(-0.025, -0.02), (-0.03, 0.16), (0.0, 0.25), (0.04, 0.14), (0.035, -0.02)], 0.04, s, "bone")
            box("Bone knife guard", (0.0, -0.025, -0.01), (0.11, 0.07, 0.025), "bone", (0.74, 0.69, 0.55), 0.004)

    def make_spear(p, s, stone):
        # A long thrusting weapon points away from the hand along local -Y.
        rod("Spear shaft", (0.0, 0.42, 0.0), (0.0, -0.48, 0.0), 0.022, "wood", p, 7, 0.012)
        for i in range(4):
            y = -0.15 + i * 0.045
            rod("Shaft grip wrap", (-0.02, y, 0.0), (0.02, y - 0.025, 0.0), 0.014, "leather", (0.4, 0.27, 0.15), 5)
        if stone:
            blade("Stone spearhead", 0.0, [(-0.04, -0.04), (-0.09, 0.04), (0.0, 0.25), (0.09, 0.04), (0.04, -0.04)], 0.065, s, "stone")
        else:
            rod("Fire-hardened point", (0.0, -0.55, 0.0), (0.0, -0.37, 0.0), 0.009, "wood_dark", (0.2, 0.13, 0.08), 5, 0.025)

    def make_bow(p, s, crossbow=False):
        if crossbow:
            box("Crossbow stock", (0.0, -0.04, -0.035), (0.1, 0.55, 0.085), "wood", p, 0.01)
            for side in (-1.0, 1.0):
                rod("Crossbow prod", (0.0, -0.06, 0.02), (side * 0.27, -0.06, 0.02), 0.035, "wood", p, 7, 0.018)
                rod("Prod limb tip", (side * 0.18, -0.06, 0.02), (side * 0.28, -0.06, 0.02), 0.024, "metal", s, 6)
            rod("Crossbow string", (-0.27, -0.06, 0.02), (0.27, -0.06, 0.02), 0.006, "plain", (0.82, 0.76, 0.63), 4)
            box("Trigger block", (0.0, 0.1, -0.08), (0.1, 0.12, 0.1), "metal", (0.34, 0.32, 0.29), 0.008)
            return
        points = [(0.0, -0.34, 0.0), (-0.1, -0.26, 0.0), (-0.17, -0.1, 0.0), (-0.19, 0.1, 0.0), (-0.13, 0.27, 0.0), (0.0, 0.34, 0.0)]
        for a, b in zip(points, points[1:]):
            rod("Laminated bow limb", a, b, 0.025, "wood", p, 6, 0.018)
        rod("Bow string", points[0], points[-1], 0.005, "plain", s, 4)
        box("Bow grip", (0.0, 0.0, -0.005), (0.06, 0.1, 0.07), "leather", (0.31, 0.2, 0.12), 0.008)

    def make_gun(p, s, shotgun=False):
        box("Receiver", (0.0, -0.09, 0.12), (0.13, 0.23, 0.12), "metal", p, 0.012, metallic=0.45)
        if shotgun:
            for x in (-0.035, 0.035):
                rod("Twin barrel", (x, -0.42, 0.15), (x, -0.15, 0.15), 0.027, "metal", s, 8)
                torus("Muzzle rim", (x, -0.42, 0.15), 0.021, 0.005, "metal", (0.72, 0.7, 0.64), (math.pi / 2, 0.0, 0.0))
            box("Shotgun foregrip", (0.0, -0.25, 0.08), (0.11, 0.15, 0.065), "wood", (0.36, 0.23, 0.14), 0.008)
        else:
            rod("Pistol barrel", (0.0, -0.36, 0.16), (0.0, -0.13, 0.16), 0.027, "metal", s, 8)
            torus("Muzzle rim", (0.0, -0.36, 0.16), 0.022, 0.005, "metal", (0.68, 0.67, 0.62), (math.pi / 2, 0.0, 0.0))
            box("Crude front sight", (0.0, -0.29, 0.195), (0.025, 0.035, 0.025), "metal", (0.42, 0.4, 0.35), 0.003)
        box("Pistol grip", (0.0, 0.02, -0.035), (0.105, 0.12, 0.24), "wood", (0.31, 0.2, 0.12), 0.012)
        box("Trigger guard", (0.0, -0.075, 0.035), (0.07, 0.015, 0.09), "metal", (0.38, 0.36, 0.32), 0.004)
        rod("Trigger", (0.0, -0.09, 0.04), (0.0, -0.09, 0.0), 0.008, "metal", (0.65, 0.62, 0.55), 5)
        box("Receiver pin", (0.068, -0.11, 0.13), (0.012, 0.015, 0.012), "rust", (0.54, 0.24, 0.12), 0.002)

    def make_rock(p, s, ore=False):
        ico("Uneven fieldstone", (0.0, 0.0, 0.0), (0.19, 0.15, 0.13), "stone", p, 2)
        ico("Fresh fracture face", (-0.035, -0.09, 0.04), (0.09, 0.025, 0.065), "stone", tuple(min(1.0, c * 1.24) for c in p), 1)
        if ore:
            for loc in ((0.07, -0.105, 0.025), (-0.075, -0.08, -0.035), (0.04, -0.09, -0.06)):
                ico("Exposed ore seam", loc, (0.025, 0.012, 0.018), "metal", s, 1)

    def make_item(item, index):
        item_id, category, shape = item["id"], item["category"], item["shape"]
        p, s = item["primary"], item["secondary"]
        if item_id == "hand_rock":
            make_rock(p, s)
        elif "hatchet" in item_id:
            make_hatchet(item_id, p, s, item_id.startswith("metal_"))
        elif "pickaxe" in item_id:
            make_pickaxe(p, s, item_id.startswith("metal_"))
        elif item_id == "torch":
            make_torch(p)
        elif item_id == "bone_knife":
            make_knife(p, s)
        elif item_id == "salvaged_cleaver":
            make_knife(p, s, True)
        elif item_id in ("wooden_spear", "stone_spear"):
            make_spear(p, s, item_id == "stone_spear")
        elif item_id in ("hunting_bow", "crossbow"):
            make_bow(p, s, item_id == "crossbow")
        elif item_id in ("scrap_pistol", "pipe_shotgun"):
            make_gun(p, s, item_id == "pipe_shotgun")
        elif item_id == "wooden_arrow":
            rod("Arrow shaft", (0.0, 0.25, 0.0), (0.0, -0.29, 0.0), 0.009, "wood", p, 5)
            blade("Arrow point", 0.0, [(-0.018, -0.02), (-0.04, 0.04), (0.0, 0.13), (0.04, 0.04), (0.018, -0.02)], 0.03, (0.58, 0.57, 0.54), "metal")
            for x in (-0.025, 0.025):
                polygon_xz("Arrow fletching", [(0.0, 0.0), (x, 0.07), (0.0, 0.12)], -0.015, 0.012, "cloth", s)
        elif item_id in ("pistol_round", "handmade_shell"):
            rod("Cartridge case", (0.0, 0.0, -0.11), (0.0, 0.0, 0.08), 0.035, "metal", p, 10, 0.027)
            rod("Bullet tip", (0.0, 0.0, 0.08), (0.0, 0.0, 0.16), 0.027, "metal", s, 8, 0.0)
            box("Primer", (0.0, -0.035, -0.09), (0.03, 0.008, 0.02), "brass", (0.72, 0.52, 0.22), 0.003)
        elif item_id in ("metal_ore", "sulfur_ore"):
            make_rock(p, s, True)
        elif item_id == "stone":
            make_rock(p, s)
        elif item_id == "wood":
            for i in range(3):
                y = (i - 1) * 0.08
                rod("Split timber", (-0.18, y, -0.06 + i * 0.035), (0.18, y, 0.06 + i * 0.035), 0.065, "wood", p, 7, 0.057)
                torus("Log cut end", (0.18, y, 0.06 + i * 0.035), 0.041, 0.005, "wood_light", s, (0.0, math.pi / 2, 0.0))
        elif item_id in ("metal_fragments", "charcoal", "scrap", "sulfur", "gunpowder", "bone_fragments"):
            material_tag = "bone" if item_id == "bone_fragments" else "metal" if item_id in ("metal_fragments", "scrap") else "plain"
            for i in range(4 if item_id in ("metal_fragments", "scrap", "bone_fragments") else 3):
                x = (-0.09, 0.0, 0.09, 0.025)[i]
                z = (-0.025, 0.035, -0.01, 0.09)[i]
                ico("Scattered fragments", (x, -0.015 * (i % 2), z), (0.075, 0.055, 0.035), material_tag, p if i % 2 else s, 1)
        elif item_id == "cloth":
            box("Folded cloth", (0.0, 0.0, 0.0), (0.34, 0.24, 0.12), "cloth", p, 0.025)
            box("Overfold", (0.0, -0.015, 0.066), (0.24, 0.25, 0.035), "cloth", tuple(c * 0.85 for c in p), 0.012)
            for z in (-0.02, 0.0, 0.02):
                box("Cloth stitch", (0.0, -0.145, z), (0.21, 0.008, 0.006), "plain", (0.48, 0.4, 0.27), 0.001)
        elif item_id == "animal_fat":
            for loc, size in [((-0.07, 0.0, 0.0), (0.11, 0.1, 0.08)), ((0.055, -0.01, 0.025), (0.13, 0.09, 0.09))]:
                ico("Rendered fat", loc, size, "hide", p, 2)
        elif item_id == "leather":
            box("Rolled hide", (0.0, 0.0, 0.0), (0.31, 0.22, 0.15), "hide", p, 0.025)
            torus("Hide roll", (0.0, -0.12, 0.0), 0.055, 0.018, "hide", tuple(c * 0.72 for c in p), (math.pi / 2, 0.0, 0.0))
        elif item_id in ("low_grade_fuel", "herbal_salve", "explosive_charge"):
            if item_id == "explosive_charge":
                box("Charge tin", (0.0, 0.0, 0.0), (0.23, 0.2, 0.29), "metal", p, 0.025)
                box("Red warning band", (0.0, -0.105, 0.0), (0.24, 0.015, 0.08), "plain", s, 0.004)
                torus("Fuse loop", (0.0, 0.0, 0.16), 0.045, 0.009, "cloth", (0.54, 0.38, 0.2))
            else:
                ico("Glass bottle body", (0.0, 0.0, -0.005), (0.13, 0.11, 0.17), "metal", p, 2)
                rod("Bottle neck", (0.0, 0.0, 0.12), (0.0, 0.0, 0.22), 0.04, "metal", s, 8, 0.05)
                box("Bottle stopper", (0.0, 0.0, 0.235), (0.07, 0.07, 0.035), "wood", (0.29, 0.2, 0.12), 0.006)
                box("Bottle label", (0.0, -0.112, 0.0), (0.12, 0.008, 0.075), "paper", (0.78, 0.7, 0.51), 0.003)
        elif item_id in ("red_berries", "berry_seed", "mushroom", "mushroom_spore", "hemp_seed"):
            if item_id == "mushroom":
                rod("Mushroom stem", (0.0, 0.0, -0.12), (0.0, 0.0, 0.03), 0.035, "plain", (0.86, 0.81, 0.69), 7, 0.025)
                ico("Mushroom cap", (0.0, 0.0, 0.07), (0.12, 0.11, 0.065), "hide", p, 2)
                for x in (-0.05, 0.05):
                    ico("Cap fleck", (x, -0.082, 0.09), (0.014, 0.009, 0.009), "plain", s)
            elif "seed" in item_id or "spore" in item_id:
                box("Seed packet", (0.0, 0.0, 0.0), (0.24, 0.08, 0.27), "paper", (0.72, 0.64, 0.47), 0.014)
                box("Packet label", (0.0, -0.045, 0.0), (0.16, 0.009, 0.11), "plain", p, 0.003)
                for i in range(3):
                    ico("Seed illustration", ((i - 1) * 0.035, -0.052, 0.0), (0.018, 0.008, 0.025), "foliage", s)
            else:
                for i in range(5):
                    angle = i * math.tau / 5
                    ico("Wild berry", (math.cos(angle) * 0.075, -0.035, math.sin(angle) * 0.055), (0.055, 0.05, 0.055), "plain", p, 2)
                rod("Berry stem", (0.0, 0.0, 0.04), (0.0, 0.0, 0.15), 0.012, "foliage", s, 5)
        elif item_id in ("raw_meat", "cooked_meat"):
            ico("Meat cut", (0.0, 0.0, 0.0), (0.2, 0.14, 0.11), "hide", p, 2)
            rod("Bone end", (-0.17, 0.0, 0.0), (-0.24, 0.0, 0.0), 0.025, "bone", s, 6, 0.017)
            for side in (-1.0, 1.0):
                ico("Bone knob", (-0.24, side * 0.018, 0.0), (0.03, 0.025, 0.03), "bone", s)
            if item_id == "cooked_meat":
                for x in (-0.07, 0.04):
                    box("Char marks", (x, -0.137, 0.025), (0.025, 0.008, 0.06), "plain", (0.16, 0.1, 0.06), 0.002)
        elif item_id in ("bandage",):
            box("Rolled gauze", (0.0, 0.0, 0.0), (0.27, 0.18, 0.13), "cloth", p, 0.025)
            torus("Bandage roll", (0.0, -0.1, 0.0), 0.044, 0.014, "cloth", tuple(c * 0.82 for c in p), (math.pi / 2, 0.0, 0.0))
            box("Red bandage mark", (0.0, -0.096, 0.0), (0.07, 0.012, 0.014), "plain", s, 0.002)
        elif item_id in ("burlap_hood", "burlap_shirt", "burlap_trousers", "burlap_boots", "burlap_gloves", "hide_vest", "hide_trousers", "hide_boots", "bone_helmet", "scrap_chestplate"):
            surface = "metal" if item_id == "scrap_chestplate" else "bone" if item_id == "bone_helmet" else "hide" if item_id.startswith("hide_") else "cloth"
            if "hood" in item_id or "helmet" in item_id:
                ico("Helmet shell", (0.0, 0.0, 0.02), (0.18, 0.15, 0.15), surface, p, 2)
                box("Face opening", (0.0, -0.14, -0.045), (0.13, 0.025, 0.07), "plain", (0.12, 0.1, 0.08), 0.012)
                if item_id == "bone_helmet":
                    for x in (-0.11, 0.11):
                        rod("Bone horn", (x * 0.7, 0.0, 0.05), (x, 0.0, 0.2), 0.03, "bone", p, 5, 0.002)
            elif "trousers" in item_id:
                box("Waistband", (0.0, 0.0, 0.08), (0.25, 0.17, 0.1), surface, p, 0.018)
                for x in (-0.07, 0.07):
                    box("Trouser leg", (x, 0.0, -0.08), (0.105, 0.17, 0.25), surface, p, 0.02)
                    box("Knee patch", (x, -0.09, -0.06), (0.06, 0.012, 0.07), surface, s, 0.004)
            elif "boots" in item_id:
                for x in (-0.075, 0.075):
                    box("Boot upper", (x, 0.0, 0.02), (0.12, 0.22, 0.17), surface, p, 0.025)
                    box("Boot sole", (x, -0.02, -0.08), (0.14, 0.27, 0.04), "plain", (0.18, 0.15, 0.11), 0.008)
            elif "gloves" in item_id:
                for x in (-0.07, 0.0, 0.07):
                    ico("Finger", (x, -0.025, -0.035), (0.035, 0.09, 0.055), surface, p)
                box("Palm", (0.0, 0.0, 0.035), (0.2, 0.16, 0.11), surface, p, 0.025)
            else:
                box("Protective vest", (0.0, 0.0, 0.0), (0.3, 0.19, 0.32), surface, p, 0.03)
                for x in (-0.11, 0.11):
                    box("Shoulder strap", (x, -0.09, 0.15), (0.055, 0.03, 0.1), surface, s, 0.008)
                    if item_id == "scrap_chestplate":
                        box("Scrap plate", (x, -0.105, 0.0), (0.09, 0.025, 0.14), "metal", s, 0.008, metallic=0.45)
        elif item_id in ("rope",):
            torus("Coiled rope", (0.0, 0.0, 0.0), 0.14, 0.035, "hide", p)
            torus("Inner rope coil", (0.0, 0.0, 0.0), 0.075, 0.025, "hide", s)
            for y in (-0.04, 0.04):
                rod("Rope tail", (0.12, y, 0.0), (0.23, y, 0.035), 0.018, "hide", p, 5)
        elif item_id in ("metal_blade",):
            blade("Spare metal blade", 0.0, [(-0.03, -0.12), (-0.05, 0.06), (-0.01, 0.2), (0.05, 0.17), (0.04, -0.11)], 0.045, p)
            box("Blade tang", (0.0, 0.0, -0.16), (0.05, 0.04, 0.1), "metal", s, 0.004)
        elif item_id == "building_plan":
            box("Rolled blueprints", (0.0, 0.0, 0.0), (0.26, 0.12, 0.34), "paper", (0.78, 0.78, 0.7), 0.008)
            for x in (-0.13, 0.13):
                rod("Blueprint roller", (x, 0.0, -0.2), (x, 0.0, 0.2), 0.018, "wood", (0.44, 0.3, 0.17), 6)
            for z in (-0.06, 0.0, 0.06):
                box("Blueprint lines", (0.0, -0.066, z), (0.14, 0.006, 0.008), "plain", p, 0.001)
        elif item_id == "hammer":
            rod("Hammer haft", (0.0, 0.0, -0.3), (0.0, 0.0, 0.19), 0.027, "wood", p, 7)
            wrap_grip((0.28, 0.19, 0.12))
            box("Hammer head", (0.0, 0.0, 0.22), (0.23, 0.12, 0.1), "metal", s, 0.02, metallic=0.4)
            box("Hammer face", (-0.12, 0.0, 0.22), (0.035, 0.13, 0.11), "metal", (0.68, 0.68, 0.65), 0.01, metallic=0.55)
        elif category == "Deployable":
            if item_id.endswith("door"):
                for z in (-0.15, -0.05, 0.05, 0.15):
                    box("Packed door slat", (0.0, 0.0, z), (0.32, 0.12, 0.075), "metal" if item_id == "metal_door" else "wood", p, 0.008)
                box("Door latch", (0.14, -0.07, 0.0), (0.035, 0.025, 0.06), "metal", s, 0.005)
            elif "box" in item_id or item_id in ("tool_cupboard", "planter_box"):
                size = (0.34, 0.28, 0.28) if item_id != "planter_box" else (0.38, 0.26, 0.2)
                box("Crate body", (0.0, 0.0, 0.0), size, "wood", p, 0.018)
                for z in (-size[2] * 0.3, 0.0, size[2] * 0.3):
                    box("Crate slat", (0.0, -size[1] * 0.52, z), (size[0] * 0.92, 0.015, 0.025), "wood_light", s, 0.004)
                for x in (-size[0] * 0.38, size[0] * 0.38):
                    box("Crate strap", (x, -size[1] * 0.53, 0.0), (0.025, 0.018, size[2] * 0.9), "metal", (0.32, 0.31, 0.29), 0.003)
                if item_id == "tool_cupboard":
                    box("Cupboard miniature handle", (0.1, -0.16, 0.0), (0.04, 0.018, 0.06), "metal", s, 0.004)
            elif item_id in ("workbench", "research_table"):
                box("Workbench top", (0.0, 0.0, 0.08), (0.4, 0.25, 0.08), "wood", p, 0.015)
                for x in (-0.15, 0.15):
                    for y in (-0.08, 0.08):
                        box("Bench leg", (x, y, -0.09), (0.04, 0.04, 0.28), "wood", p, 0.006)
                box("Tool tray", (0.0, -0.07, 0.14), (0.18, 0.08, 0.03), "metal", s, 0.005)
            elif item_id == "campfire":
                for i in range(3):
                    angle = i * math.pi / 3
                    rod("Firewood", (-0.16 * math.cos(angle), -0.16 * math.sin(angle), 0.0), (0.16 * math.cos(angle), 0.16 * math.sin(angle), 0.035), 0.035, "wood", s, 6)
                ico("Ember", (0.0, 0.0, 0.045), (0.08, 0.07, 0.035), "plain", (0.95, 0.24, 0.04))
            elif item_id == "furnace":
                ico("Rough furnace stone", (0.0, 0.0, -0.02), (0.2, 0.18, 0.22), "stone", p, 2)
                box("Furnace mouth", (0.0, -0.17, -0.05), (0.12, 0.025, 0.1), "plain", (0.12, 0.08, 0.05), 0.01)
                ico("Hot coals", (0.0, -0.195, -0.05), (0.04, 0.01, 0.025), "plain", s)
            elif item_id == "sleeping_bag":
                box("Rolled sleeping bag", (0.0, 0.0, 0.0), (0.36, 0.2, 0.17), "cloth", p, 0.035)
                for y in (-0.11, 0.11):
                    torus("Bag strap", (0.0, y, 0.0), 0.085, 0.014, "hide", s, (math.pi / 2, 0.0, 0.0))
            elif item_id == "rain_barrel":
                for z in (-0.12, 0.0, 0.12):
                    torus("Barrel hoop", (0.0, 0.0, z), 0.12, 0.012, "metal", (0.3, 0.29, 0.27))
                rod("Rain barrel", (0.0, 0.0, -0.2), (0.0, 0.0, 0.2), 0.13, "wood", p, 10)
                box("Barrel tap", (0.14, -0.02, -0.07), (0.06, 0.055, 0.04), "metal", s, 0.006)
            else:
                box("Packed deployable", (0.0, 0.0, 0.0), (0.3, 0.25, 0.25), "wood", p, 0.015)
        else:
            # Category-aware, individually tinted fallback for uncommon item types.
            if category in ("Resource", "Component"):
                if shape in ("rock", "ore", "nugget", "powder", "bone"):
                    make_rock(p, s, shape == "ore")
                elif shape in ("log", "blade"):
                    rod("Material bundle", (-0.22, 0.0, 0.0), (0.22, 0.0, 0.0), 0.055, "wood" if shape == "log" else "metal", p, 7)
                elif shape in ("rope",):
                    torus("Coil", (0.0, 0.0, 0.0), 0.13, 0.03, "hide", p)
                else:
                    box("Resource packet", (0.0, 0.0, 0.0), (0.25, 0.18, 0.12), "plain", p, 0.015)
            elif category == "Food":
                ico("Food portion", (0.0, 0.0, 0.0), (0.16, 0.12, 0.1), "hide", p, 2)
            elif shape in ("pistol", "gun"):
                make_gun(p, s)
            elif shape in ("axe", "pickaxe", "hammer"):
                make_hatchet(item_id, p, s, True)
            elif shape in ("spear", "bow"):
                make_spear(p, s, False)
            else:
                box("Survival kit item", (0.0, 0.0, 0.0), (0.26, 0.16, 0.16), "plain", p, 0.012)

    definitions = item_definitions()
    if len({d["id"] for d in definitions}) != len(definitions):
        raise RuntimeError("duplicate item ID in items.ron")
    models = []
    for index, item in enumerate(definitions):
        before = set(bpy.context.scene.objects)
        make_item(item, index)
        parts = [obj for obj in bpy.context.scene.objects if obj not in before and obj.type == "MESH"]
        if not parts:
            raise RuntimeError(f"{item['id']} produced no mesh")
        bpy.ops.object.select_all(action="DESELECT")
        for obj in parts:
            bpy.context.view_layer.objects.active = obj
            obj.select_set(True)
            bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        bpy.context.view_layer.objects.active = parts[0]
        bpy.ops.object.join()
        model = bpy.context.object
        model.name = f"item_{item['id']}"
        model.data.name = model.name + "Mesh"
        model["corrosion_item_id"] = item["id"]
        col, row = index % GRID_COLUMNS, index // GRID_COLUMNS
        model.location = ((col - (GRID_COLUMNS - 1) * 0.5) * GRID_SPACING, (row - (math.ceil(len(definitions) / GRID_COLUMNS) - 1) * 0.5) * GRID_SPACING, 0.0)
        models.append(model)
        bpy.ops.object.select_all(action="DESELECT")

    # Stage-only ID labels make the saved Blender file a browsable contact sheet.
    for model in models:
        label_data = bpy.data.curves.new(model.name + "Label", type="FONT")
        label_data.body = model.name.removeprefix("item_").replace("_", " ")
        label_data.size = 0.13
        label_data.align_x = "CENTER"
        label_data.extrude = 0.0
        label = bpy.data.objects.new(model.name + " Label", label_data)
        stage.objects.link(label)
        label.location = (model.location.x, model.location.y - 0.36, 0.015)
        label.data.materials.append(material("plain", (0.84, 0.82, 0.76)))

    def aim(obj, point):
        obj.rotation_euler = (Vector(point) - obj.location).to_track_quat("-Z", "Y").to_euler()

    bpy.ops.object.camera_add(location=(0.0, -13.5, 18.0))
    camera = bpy.context.object
    for owner in list(camera.users_collection):
        owner.objects.unlink(camera)
    stage.objects.link(camera)
    camera.name = "Item catalog camera"
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = max(15.6, math.ceil(len(definitions) / GRID_COLUMNS) * GRID_SPACING + 2.0)
    aim(camera, (0.0, 0.0, 0.0))
    scene.camera = camera

    bpy.ops.mesh.primitive_plane_add(size=30.0, location=(0.0, 0.0, -0.18))
    floor = bpy.context.object
    for owner in list(floor.users_collection):
        owner.objects.unlink(floor)
    stage.objects.link(floor)
    floor.name = "Catalog floor"
    floor.data.materials.append(material("plain", (0.07, 0.08, 0.08)))

    for name, location, power, size in (
        ("Key softbox", (-6.0, -7.0, 13.0), 1900.0, 9.0),
        ("Fill softbox", (7.0, -2.0, 9.0), 1100.0, 7.0),
        ("Rim softbox", (0.0, 7.0, 11.0), 1500.0, 6.0),
    ):
        bpy.ops.object.light_add(type="AREA", location=location)
        light = bpy.context.object
        for owner in list(light.users_collection):
            owner.objects.unlink(light)
        stage.objects.link(light)
        light.name = name
        light.data.energy = power
        light.data.shape = "DISK"
        light.data.size = size
        aim(light, (0.0, 0.0, 0.0))

    scene.render.engine = "BLENDER_EEVEE"
    scene.render.resolution_x = 1600
    scene.render.resolution_y = 1600
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = PREVIEW_PATH
    scene.world.color = (0.08, 0.08, 0.08)
    scene.view_settings.view_transform = "AgX"
    return models, definitions, scene


def export_obj(models):
    os.makedirs(MODEL_DIR, exist_ok=True)
    lines = ["# CORROSION built-in item models; authored with Blender by tools/models/item_catalog.py"]
    vertex_offset = 0
    triangle_count = 0
    for obj in models:
        mesh = obj.data
        mesh.calc_loop_triangles()
        lines.append("o " + obj.name)
        for vertex in mesh.vertices:
            p = vertex.co
            # Blender Z-up to CORROSION Y-up; reversing winding compensates for the axis swap.
            lines.append("v %.6f %.6f %.6f" % (p.x, p.z, p.y))
        current_material = None
        for tri in mesh.loop_triangles:
            mat = mesh.materials[tri.material_index] if mesh.materials else None
            name = mat.name if mat else "plain_8c7260"
            if name != current_material:
                lines.append("usemtl " + name)
                current_material = name
            a, b, c = (vertex_offset + index + 1 for index in tri.vertices)
            lines.append("f %d %d %d" % (a, c, b))
            triangle_count += 1
        vertex_offset += len(mesh.vertices)
    with open(OBJ_PATH, "w", encoding="utf-8", newline="\n") as out:
        out.write("\n".join(lines) + "\n")
    return vertex_offset, triangle_count


def run():
    models, definitions, scene = build_scene()
    vertices, triangles = export_obj(models)
    bpy.context.preferences.filepaths.save_version = 0
    scene.render.filepath = "//../../target/item_catalog_preview.png"
    bpy.ops.wm.save_as_mainfile(filepath=BLEND_PATH)
    scene.render.filepath = PREVIEW_PATH
    bpy.ops.render.render(write_still=True)
    return {
        "items": len(definitions),
        "objects": len(models),
        "vertices": vertices,
        "triangles": triangles,
        "blend": BLEND_PATH,
        "obj": OBJ_PATH,
        "preview": PREVIEW_PATH,
    }


result = run()