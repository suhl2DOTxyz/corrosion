"""Build Blender-authored construction and deployable meshes for CORROSION.

Run inside Blender (including through the Blender MCP). The catalog covers
every PieceKind/Tier pair and every DeployableKind except ToolCupboard, whose
more detailed standalone Blender model remains its source of truth.
"""

from __future__ import annotations

import math
import os

import bpy
from mathutils import Vector


ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../.."))
MODEL_DIR = os.path.join(ROOT, "assets", "models")
OBJ_PATH = os.path.join(MODEL_DIR, "structures.obj")
BLEND_PATH = os.path.join(MODEL_DIR, "structures_catalog.blend")
PREVIEW_PATH = os.path.join(ROOT, "target", "structures_catalog_preview.png")
PIECES = ("foundation", "wall", "doorway", "window", "floor", "roof", "stairs", "pillar", "half_wall")
TIERS = ("twig", "wood", "stone", "metal")
DEPLOYABLES = (
    "storage_box", "workbench", "campfire", "furnace", "sleeping_bag", "wooden_door", "metal_door",
    "loot_bag", "loot_crate", "research_table", "rain_barrel", "large_box", "planter_box",
)


def build_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for collection in list(bpy.data.collections):
        bpy.data.collections.remove(collection)
    scene = bpy.context.scene
    assets = bpy.data.collections.new("CORROSION Structures and Deployables")
    scene.collection.children.link(assets)
    stage = bpy.data.collections.new("Structure Catalog Preview")
    scene.collection.children.link(stage)
    mats = {}

    def material(surface, color, metallic=0.0, roughness=0.85):
        color = tuple(max(0.0, min(1.0, c)) for c in color)
        rgb = tuple(round(c * 255) for c in color)
        name = f"{surface}_{rgb[0]:02x}{rgb[1]:02x}{rgb[2]:02x}"
        if name in mats:
            return mats[name]
        mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
        mat.diffuse_color = (*color, 1.0)
        mat.use_nodes = True
        shader = mat.node_tree.nodes.get("Principled BSDF")
        shader.inputs["Base Color"].default_value = (*color, 1.0)
        shader.inputs["Metallic"].default_value = metallic
        shader.inputs["Roughness"].default_value = roughness
        mats[name] = mat
        return mat

    def in_assets(obj):
        for owner in list(obj.users_collection):
            owner.objects.unlink(obj)
        assets.objects.link(obj)
        return obj

    def finish(obj, surface, color, bevel=0.0, metallic=0.0):
        in_assets(obj)
        obj.data.materials.clear()
        obj.data.materials.append(material(surface, color, metallic))
        if bevel > 0.0:
            mod = obj.modifiers.new("Softened worn edge", "BEVEL")
            mod.width = bevel
            mod.segments = 1
            bpy.context.view_layer.objects.active = obj
            bpy.ops.object.modifier_apply(modifier=mod.name)
        for face in obj.data.polygons:
            face.use_smooth = False
        return obj

    # Geometry helpers take CORROSION's (X, Y-up, Z) coordinates, then map to Blender.
    def box(name, a, b, surface, color, bevel=0.012, metallic=0.0):
        a, b = Vector(a), Vector(b)
        delta = b - a
        size = Vector(tuple(abs(value) for value in delta))
        mid = (a + b) * 0.5
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=(mid.x, mid.z, mid.y))
        obj = bpy.context.object
        obj.dimensions = (size.x, size.z, size.y)
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        smallest = min(size)
        return finish(obj, surface, color, min(bevel, smallest * 0.18), metallic)

    def rod(name, start, end, radius, surface, color, vertices=8, metallic=0.0):
        start, end = Vector(start), Vector(end)
        a = Vector((start.x, start.z, start.y))
        b = Vector((end.x, end.z, end.y))
        axis = b - a
        bpy.ops.mesh.primitive_cylinder_add(vertices=vertices, radius=radius, depth=axis.length, location=(a + b) * 0.5)
        obj = bpy.context.object
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = Vector((0.0, 0.0, 1.0)).rotation_difference(axis.normalized())
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        obj.name = name
        return finish(obj, surface, color, 0.0, metallic)

    def ico(name, center, size, surface, color):
        center = Vector(center)
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=1.0, location=(center.x, center.z, center.y))
        obj = bpy.context.object
        obj.scale = (size[0], size[2], size[1])
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    tier_colors = {
        "twig": ((0.48, 0.34, 0.2), (0.63, 0.47, 0.29), (0.31, 0.21, 0.12)),
        "wood": ((0.38, 0.25, 0.15), (0.54, 0.36, 0.22), (0.22, 0.14, 0.09)),
        "stone": ((0.43, 0.42, 0.4), (0.58, 0.56, 0.52), (0.29, 0.28, 0.27)),
        "metal": ((0.32, 0.34, 0.35), (0.46, 0.47, 0.47), (0.19, 0.2, 0.2)),
    }

    def panel(a, b, tier, horizontal=False):
        a, b = Vector(a), Vector(b)
        base, light, dark = tier_colors[tier]
        width, height, depth = b.x - a.x, b.y - a.y, b.z - a.z
        if tier == "twig":
            # Open twig framing with visible gaps, unlike the solid plank tiers.
            if horizontal:
                for i in range(7):
                    z = a.z + depth * (i + 0.5) / 7
                    box("Split twig deck", (a.x, a.y, z - depth * 0.035), (b.x, b.y, z + depth * 0.035), "wood", light, 0.006)
            else:
                frame = min(0.13, width * 0.12, height * 0.08)
                for x in (a.x, b.x - frame):
                    box("Twig side post", (x, a.y, a.z), (x + frame, b.y, b.z), "wood", dark, 0.006)
                for y in (a.y, b.y - frame):
                    box("Twig cross rail", (a.x, y, a.z), (b.x, y + frame, b.z), "wood", dark, 0.006)
                for i in range(1, 6):
                    x = a.x + width * i / 6
                    box("Woven vertical lath", (x - 0.022, a.y + frame, a.z), (x + 0.022, b.y - frame, b.z), "wood", light, 0.004)
                front = b.z + max(0.015, depth * 0.06)
                rod("Crossed twig brace", (a.x + frame, a.y + frame, front), (b.x - frame, b.y - frame, front), 0.028, "wood", dark, 5)
                rod("Crossed twig brace", (a.x + frame, b.y - frame, front), (b.x - frame, a.y + frame, front), 0.028, "wood", dark, 5)
        elif tier in ("wood", "metal"):
            surface = "wood" if tier == "wood" else "metal"
            box("Backing panel", a, b, surface, base, 0.006, 0.35 if tier == "metal" else 0.0)
            count = max(2, min(14, int((width if not horizontal else depth) / 0.25)))
            for i in range(1, count):
                t = i / count
                if horizontal:
                    z = a.z + depth * t
                    box("Raised seam", (a.x, a.y, z - 0.012), (b.x, b.y, z + 0.012), surface, dark, 0.003, 0.3 if tier == "metal" else 0.0)
                else:
                    x = a.x + width * t
                    box("Board seam", (x - 0.008, a.y, a.z), (x + 0.008, b.y, b.z), surface, dark, 0.002, 0.3 if tier == "metal" else 0.0)
            if tier == "metal":
                for x in (a.x + 0.12, b.x - 0.12):
                    for y in (a.y + 0.12, b.y - 0.12):
                        if y < a.y or y > b.y:
                            continue
                        ico("Sheet rivet", (x, y, a.z - 0.015), (0.025, 0.025, 0.025), "rust", (0.42, 0.22, 0.12))
        else:
            # Individually laid ashlar blocks, staggered by course.
            courses = max(1, int(height / 0.48))
            for course in range(courses):
                y0 = a.y + height * course / courses
                y1 = a.y + height * (course + 1) / courses - 0.025
                count = max(1, int(width / 0.68))
                offset = 0.5 if course % 2 else 0.0
                for i in range(count):
                    x0 = a.x + width * (i + offset * 0.5) / count
                    x1 = a.x + width * (i + 1 + offset * 0.5) / count - 0.025
                    x0 = max(a.x, x0)
                    x1 = min(b.x, x1)
                    if x1 > x0:
                        box("Ashlar block", (x0, y0, a.z), (x1, y1, b.z), "stone", light if (i + course) % 3 == 0 else base, 0.012)

    def piece(kind, tier):
        h, t = 1.5, 0.1
        if kind == "foundation":
            panel((-h, -0.3, -h), (h, 0.0, h), tier, True)
            if tier != "twig":
                box("Foundation plinth", (-1.42, -0.42, -1.42), (1.42, -0.28, 1.42), tier_surface(tier), tier_colors[tier][2])
            if tier in ("wood", "twig"):
                for x in (-1.3, 0.0, 1.3):
                    box("Underside bearer", (x - 0.07, -0.58, -1.42), (x + 0.07, -0.38, 1.42), "wood", tier_colors[tier][2])
        elif kind == "floor":
            panel((-h, -0.2, -h), (h, 0.0, h), tier, True)
            if tier in ("wood", "twig"):
                for z in (-1.2, 0.0, 1.2):
                    box("Floor joist", (-1.5, -0.3, z - 0.07), (1.5, -0.18, z + 0.07), "wood", tier_colors[tier][2])
        elif kind in ("wall", "half_wall"):
            top = 1.2 if kind == "half_wall" else 3.0
            panel((-h, 0.0, -t), (h, top, t), tier)
            for x in (-1.42, 1.42):
                box("Wall upright", (x - 0.08, 0.0, -0.14), (x + 0.08, top, 0.14), tier_surface(tier), tier_colors[tier][2])
            if kind == "half_wall":
                box("Top cap", (-1.53, 1.12, -0.17), (1.53, 1.2, 0.17), tier_surface(tier), tier_colors[tier][1])
            else:
                for y in (0.0, 2.88):
                    box("Wall cross-rail", (-1.5, y, -0.14), (1.5, y + 0.12, 0.14), tier_surface(tier), tier_colors[tier][2])
        elif kind == "doorway":
            panel((-1.5, 0.0, -t), (-0.62, 3.0, t), tier)
            panel((0.62, 0.0, -t), (1.5, 3.0, t), tier)
            panel((-0.62, 2.2, -t), (0.62, 3.0, t), tier)
            for x in (-0.66, 0.66):
                box("Doorway jamb", (x - 0.07, 0.0, -0.15), (x + 0.07, 2.25, 0.15), tier_surface(tier), tier_colors[tier][1])
            box("Lintel", (-0.68, 2.2, -0.15), (0.68, 2.36, 0.15), tier_surface(tier), tier_colors[tier][2])
        elif kind == "window":
            panel((-1.5, 0.0, -t), (1.5, 1.0, t), tier)
            panel((-1.5, 2.2, -t), (1.5, 3.0, t), tier)
            panel((-1.5, 1.0, -t), (-0.62, 2.2, t), tier)
            panel((0.62, 1.0, -t), (1.5, 2.2, t), tier)
            for x in (-0.3, 0.0, 0.3):
                box("Window bar", (x - 0.025, 1.0, -0.04), (x + 0.025, 2.2, 0.04), "metal", (0.33, 0.34, 0.34), 0.006, 0.45)
            box("Window sill", (-1.55, 0.94, -0.16), (1.55, 1.02, 0.16), tier_surface(tier), tier_colors[tier][1])
        elif kind == "roof":
            color = tier_colors[tier][0]
            for side in (-1, 1):
                edge_z = side * 1.65
                verts = [(-1.65, 0.0, edge_z), (1.65, 0.0, edge_z), (1.65, 1.5, 0.0), (-1.65, 1.5, 0.0)]
                mesh = bpy.data.meshes.new("RoofSlopeMesh")
                mesh.from_pydata([(x, z, y) for x, y, z in verts], [], [(0, 1, 2, 3)])
                mesh.materials.append(material(tier_surface(tier), color, 0.25 if tier == "metal" else 0.0))
                obj = bpy.data.objects.new("Roof slope", mesh)
                assets.objects.link(obj)
            for x in (-1.5, 1.5):
                rod("Ridge cap", (x, 1.48, -0.08), (x, 1.48, 0.08), 0.06, tier_surface(tier), tier_colors[tier][1], 6)
            for z in (-1.0, -0.5, 0.0, 0.5, 1.0):
                box("Roof standing seam", (-1.63, 0.05, z - 0.025), (1.63, 0.11, z + 0.025), tier_surface(tier), tier_colors[tier][2])
        elif kind == "stairs":
            for i in range(10):
                z0 = -1.5 + 3.0 * i / 10
                y1 = 3.0 * (i + 1) / 10
                panel((-0.9, y1 - 0.3, z0), (0.9, y1, z0 + 0.3), tier, True)
            for x in (-0.95, 0.95):
                box("Stair stringer", (x - 0.06, 0.0, -1.5), (x + 0.06, 3.0, 1.5), tier_surface(tier), tier_colors[tier][2])
        elif kind == "pillar":
            panel((-0.2, 0.0, -0.2), (0.2, 3.0, 0.2), tier)
            for y in (0.0, 0.75, 1.5, 2.25, 2.9):
                box("Pillar band", (-0.24, y, -0.24), (0.24, y + 0.04, 0.24), tier_surface(tier), tier_colors[tier][1])

    def tier_surface(tier):
        return "metal" if tier == "metal" else "stone" if tier == "stone" else "wood"

    def deployable(kind):
        wood, light, dark = (0.39, 0.26, 0.15), (0.55, 0.37, 0.22), (0.22, 0.14, 0.08)
        iron, rust = (0.34, 0.35, 0.35), (0.48, 0.2, 0.1)
        if kind in ("storage_box", "large_box", "loot_crate"):
            width, height, depth = (1.0, 0.7, 0.7) if kind != "large_box" else (1.6, 0.92, 0.94)
            if kind == "loot_crate":
                width, height, depth, wood = 1.1, 0.72, 0.8, (0.33, 0.36, 0.24)
            box("Chest carcass", (-width/2, 0.0, -depth/2), (width/2, height, depth/2), "wood", wood, 0.03)
            for y in (0.12, 0.3, 0.48, height - 0.08):
                if y < height:
                    box("Front chest plank", (-width/2 + 0.04, y, -depth/2 - 0.02), (width/2 - 0.04, y + 0.06, -depth/2 + 0.015), "wood", light if y < 0.4 else dark, 0.008)
            box("Chest lid", (-width/2 - 0.02, height - 0.01, -depth/2 - 0.02), (width/2 + 0.02, height + 0.08, depth/2 + 0.02), "wood", dark, 0.025)
            count = 3 if kind == "large_box" else 2
            for i in range(count):
                x = -width/2 + width * (i + 1) / (count + 1)
                box("Chest iron strap", (x - 0.035, 0.0, -depth/2 - 0.035), (x + 0.035, height + 0.09, -depth/2 + 0.015), "metal", iron, 0.006, 0.45)
            box("Chest latch", (-0.07, height * 0.55, -depth/2 - 0.055), (0.07, height * 0.55 + 0.12, -depth/2 - 0.01), "rust", rust, 0.012, 0.25)
        elif kind in ("workbench", "research_table"):
            tabletop = (0.36, 0.88, 0.9) if kind == "research_table" else (0.4, 0.9, 0.9)
            box("Workbench slab", (-0.9, tabletop[1]-0.12, -0.45), (0.9, tabletop[1], 0.45), "metal" if kind == "research_table" else "wood", iron if kind == "research_table" else wood, 0.02, 0.35 if kind == "research_table" else 0.0)
            for x in (-0.78, 0.78):
                for z in (-0.34, 0.34):
                    box("Workbench leg", (x-0.06, 0.0, z-0.06), (x+0.06, tabletop[1]-0.12, z+0.06), "wood", dark, 0.012)
            box("Lower stretcher", (-0.78, 0.28, -0.37), (0.78, 0.34, 0.37), "wood", light, 0.006)
            if kind == "workbench":
                box("Vice base", (0.47, tabletop[1], -0.18), (0.68, tabletop[1]+0.12, 0.06), "metal", iron, 0.01, 0.45)
                rod("Vice screw", (0.6, tabletop[1]+0.05, -0.06), (0.6, tabletop[1]+0.05, 0.18), 0.018, "metal", rust, 8, 0.3)
                box("Saw blade on bench", (-0.55, tabletop[1]+0.015, 0.08), (-0.12, tabletop[1]+0.03, 0.22), "metal", (0.64, 0.64, 0.61), 0.003, 0.4)
            else:
                rod("Research lamp stem", (0.58, tabletop[1], 0.2), (0.48, 1.38, 0.15), 0.025, "metal", iron, 8, 0.02)
                ico("Research lamp shade", (0.48, 1.36, 0.15), (0.13, 0.1, 0.09), "brass", (0.66, 0.49, 0.22))
                box("Open notebook", (-0.55, tabletop[1]+0.02, -0.12), (-0.15, tabletop[1]+0.04, 0.2), "paper", (0.78, 0.72, 0.55), 0.002)
        elif kind == "campfire":
            for i in range(8):
                angle = math.tau * i / 8
                x, z = math.cos(angle) * 0.42, math.sin(angle) * 0.42
                ico("Fire ring stone", (x, 0.1, z), (0.14, 0.12, 0.14), "stone", (0.45, 0.43, 0.4))
            for i in range(4):
                angle = i * math.pi / 4
                rod("Split firewood", (math.cos(angle)*0.25, 0.2, math.sin(angle)*0.25), (-math.cos(angle)*0.25, 0.25, -math.sin(angle)*0.25), 0.045, "wood", dark, 7)
            ico("Coal bed", (0.0, 0.21, 0.0), (0.19, 0.045, 0.16), "plain", (0.28, 0.1, 0.035))
        elif kind == "furnace":
            ico("Rough stone kiln", (0.0, 0.72, 0.0), (0.63, 0.75, 0.62), "stone", (0.46, 0.44, 0.41))
            box("Stone foot", (-0.65, 0.0, -0.65), (0.65, 0.2, 0.65), "stone", (0.38, 0.37, 0.35), 0.025)
            rod("Furnace chimney", (0.0, 1.35, 0.0), (0.0, 1.85, 0.0), 0.15, "stone", (0.36, 0.35, 0.33), 8, 0.12)
            box("Firebox recess", (-0.23, 0.26, -0.65), (0.23, 0.64, -0.5), "plain", (0.07, 0.045, 0.025), 0.015)
            ico("Embers", (0.0, 0.42, -0.61), (0.1, 0.025, 0.07), "rust", (0.79, 0.22, 0.035))
        elif kind == "sleeping_bag":
            box("Padded bedroll", (-0.38, 0.0, -0.95), (0.38, 0.16, 0.95), "cloth", (0.34, 0.43, 0.28), 0.06)
            box("Pillow", (-0.34, 0.1, 0.65), (0.34, 0.24, 0.92), "cloth", (0.52, 0.55, 0.4), 0.04)
            for z in (-0.65, 0.45):
                box("Bedroll strap", (-0.39, 0.13, z-0.045), (0.39, 0.17, z+0.045), "hide", (0.25, 0.17, 0.1), 0.01)
        elif kind in ("wooden_door", "metal_door"):
            surface = "wood" if kind == "wooden_door" else "metal"
            color = wood if kind == "wooden_door" else (0.39, 0.4, 0.4)
            for i in range(7):
                x0 = -0.58 + i * 0.166
                box("Door leaf plank", (x0, 0.0, -0.075), (x0+0.155, 3.0, 0.075), surface, color if i % 2 else light, 0.008, 0.35 if kind == "metal_door" else 0.0)
            for y in (0.35, 1.5, 2.65):
                box("Door cross brace", (-0.63, y, -0.11), (0.63, y+0.13, 0.11), "metal" if kind == "metal_door" else "wood", iron if kind == "metal_door" else dark, 0.012, 0.35)
            for y in (0.35, 1.5, 2.65):
                box("Door hinge", (-0.68, y, -0.15), (-0.55, y+0.2, -0.1), "rust", rust, 0.012, 0.25)
            box("Door handle", (0.42, 1.28, -0.17), (0.55, 1.42, -0.1), "metal", (0.6, 0.55, 0.42), 0.018, 0.5)
        elif kind == "loot_bag":
            ico("Canvas sack", (0.0, 0.24, 0.0), (0.37, 0.25, 0.3), "cloth", (0.4, 0.32, 0.23))
            rod("Sack neck", (0.0, 0.39, 0.0), (0.0, 0.52, 0.0), 0.08, "cloth", (0.3, 0.23, 0.16), 6, 0.04)
            torus_game((0.0, 0.41, 0.0), 0.09, 0.018, "hide", (0.24, 0.15, 0.09))
        elif kind == "rain_barrel":
            # Staves taper slightly at the ends; iron hoops and a drain tap are separate pieces.
            for i in range(12):
                angle = math.tau * i / 12
                x, z = math.cos(angle), math.sin(angle)
                rod("Barrel stave", (x*0.34, 0.05, z*0.34), (x*0.31, 1.0, z*0.31), 0.09, "wood", light if i % 3 == 0 else wood, 4)
            for y in (0.2, 0.78):
                torus_game((0.0, y, 0.0), 0.36, 0.035, "metal", iron, 0.4)
            box("Barrel bung", (-0.07, 0.97, -0.07), (0.07, 1.02, 0.07), "wood", dark, 0.01)
            rod("Barrel tap", (0.34, 0.3, 0.0), (0.55, 0.3, 0.0), 0.035, "metal", iron, 8)
            box("Tap handle", (0.5, 0.35, -0.04), (0.6, 0.39, 0.04), "metal", rust, 0.008)
        elif kind == "planter_box":
            box("Planter bottom", (-0.9, 0.08, -0.6), (0.9, 0.18, 0.6), "wood", dark)
            for x in (-0.88, 0.88):
                box("Long planter wall", (x-0.06, 0.0, -0.6), (x+0.06, 0.42, 0.6), "wood", wood)
            for z in (-0.54, 0.54):
                box("End planter wall", (-0.9, 0.0, z-0.06), (0.9, 0.42, z+0.06), "wood", light)
            box("Rich dark soil", (-0.76, 0.31, -0.44), (0.76, 0.38, 0.44), "plain", (0.18, 0.12, 0.07), 0.01)

    def torus_game(center, major, minor, surface, color, metallic=0.0):
        center = Vector(center)
        bpy.ops.mesh.primitive_torus_add(major_radius=major, minor_radius=minor, major_segments=16, minor_segments=5, location=(center.x, center.z, center.y))
        obj = bpy.context.object
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        obj.name = "Hoop"
        return finish(obj, surface, color, 0.0, metallic)

    models = []
    def collect_model(name, build):
        before = set(scene.objects)
        build()
        parts = [obj for obj in scene.objects if obj not in before and obj.type == "MESH"]
        if not parts:
            raise RuntimeError(f"{name} created no mesh")
        bpy.ops.object.select_all(action="DESELECT")
        for obj in parts:
            obj.select_set(True)
            bpy.context.view_layer.objects.active = obj
            bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
        bpy.context.view_layer.objects.active = parts[0]
        bpy.ops.object.join()
        obj = bpy.context.object
        obj.name = name
        obj.data.name = name + "Mesh"
        models.append(obj)
        bpy.ops.object.select_all(action="DESELECT")
        return obj

    for kind in PIECES:
        for tier in TIERS:
            collect_model(f"piece_{kind}_{tier}", lambda k=kind, t=tier: piece(k, t))
    for kind in DEPLOYABLES:
        collect_model(f"deployable_{kind}", lambda k=kind: deployable(k))

    # Catalog contact sheet, separated from the embedded/exported model collection.
    columns, spacing = 8, 3.7
    rows = math.ceil(len(models) / columns)
    for index, obj in enumerate(models):
        obj.location = ((index % columns - (columns - 1) * 0.5) * spacing, (index // columns - (rows - 1) * 0.5) * spacing, 0.0)
        data = bpy.data.curves.new(obj.name + "Label", type="FONT")
        data.body = obj.name.replace("_", " ")
        data.size = 0.16
        data.align_x = "CENTER"
        label = bpy.data.objects.new(obj.name + " Label", data)
        stage.objects.link(label)
        label.location = (obj.location.x, obj.location.y - 1.8, 0.015)
        label.data.materials.append(material("plain", (0.88, 0.85, 0.77)))

    def aim(obj, point):
        obj.rotation_euler = (Vector(point) - obj.location).to_track_quat("-Z", "Y").to_euler()

    bpy.ops.object.camera_add(location=(0.0, -19.0, 25.0))
    camera = bpy.context.object
    for owner in list(camera.users_collection):
        owner.objects.unlink(camera)
    stage.objects.link(camera)
    camera.name = "Structure catalog camera"
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = max(34.0, rows * spacing + 3.0)
    aim(camera, (0.0, 0.0, 0.0))
    scene.camera = camera

    bpy.ops.mesh.primitive_plane_add(size=45.0, location=(0.0, 0.0, -0.7))
    floor = bpy.context.object
    for owner in list(floor.users_collection):
        owner.objects.unlink(floor)
    stage.objects.link(floor)
    floor.name = "Preview ground"
    floor.data.materials.append(material("plain", (0.07, 0.08, 0.08)))
    for name, location, power, size in (
        ("Key softbox", (-9.0, -11.0, 18.0), 4500.0, 12.0),
        ("Fill softbox", (10.0, -1.0, 13.0), 2600.0, 10.0),
        ("Rim softbox", (0.0, 12.0, 16.0), 3600.0, 10.0),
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
    return models, scene


def export_obj(models):
    lines = ["# CORROSION Blender-authored building and deployable models; generated by tools/models/structures.py"]
    offset = 0
    triangles = 0
    for obj in models:
        mesh = obj.data
        mesh.calc_loop_triangles()
        lines.append("o " + obj.name)
        for v in mesh.vertices:
            p = v.co
            lines.append("v %.6f %.6f %.6f" % (p.x, p.z, p.y))
        current = None
        for tri in mesh.loop_triangles:
            mat = mesh.materials[tri.material_index] if mesh.materials else None
            name = mat.name if mat else "plain_777777"
            if name != current:
                lines.append("usemtl " + name)
                current = name
            a, b, c = (offset + i + 1 for i in tri.vertices)
            lines.append(f"f {a} {c} {b}")
            triangles += 1
        offset += len(mesh.vertices)
    os.makedirs(MODEL_DIR, exist_ok=True)
    with open(OBJ_PATH, "w", encoding="utf-8", newline="\n") as out:
        out.write("\n".join(lines) + "\n")
    return offset, triangles


def run():
    models, scene = build_scene()
    vertices, triangles = export_obj(models)
    bpy.context.preferences.filepaths.save_version = 0
    scene.render.filepath = "//../../target/structures_catalog_preview.png"
    bpy.ops.wm.save_as_mainfile(filepath=BLEND_PATH)
    scene.render.filepath = PREVIEW_PATH
    bpy.ops.render.render(write_still=True)
    return {"models": len(models), "vertices": vertices, "triangles": triangles, "blend": BLEND_PATH, "obj": OBJ_PATH, "preview": PREVIEW_PATH}


result = run()