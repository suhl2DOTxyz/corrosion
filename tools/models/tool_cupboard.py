"""Build and export CORROSION's low-poly tool cupboard with Blender.

Run from Blender's Python console or via the Blender MCP scripting tool.
The saved blend is the editable source; the OBJ is embedded by the client and
uses material names as surface tags for CORROSION's shared object shader.
"""

from __future__ import annotations

import math
import os

import bpy
from mathutils import Vector


ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../.."))
MODEL_DIR = os.path.join(ROOT, "assets", "models")
OBJ_PATH = os.path.join(MODEL_DIR, "tool_cupboard.obj")
BLEND_PATH = os.path.join(MODEL_DIR, "tool_cupboard.blend")
PREVIEW_PATH = os.path.join(ROOT, "target", "tool_cupboard_preview.png")


def build_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for collection in list(bpy.data.collections):
        bpy.data.collections.remove(collection)
    model = bpy.data.collections.new("Tool Cupboard Model")
    bpy.context.scene.collection.children.link(model)
    studio = bpy.data.collections.new("Studio Preview")
    bpy.context.scene.collection.children.link(studio)

    def material(name, color, roughness=0.82, metallic=0.0):
        mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
        mat.diffuse_color = (*color, 1.0)
        mat.use_nodes = True
        bsdf = mat.node_tree.nodes.get("Principled BSDF")
        bsdf.inputs["Base Color"].default_value = (*color, 1.0)
        bsdf.inputs["Roughness"].default_value = roughness
        bsdf.inputs["Metallic"].default_value = metallic
        return mat

    mats = {
        "wood": material("wood", (0.38, 0.25, 0.15)),
        "wood_light": material("wood_light", (0.57, 0.38, 0.22)),
        "wood_dark": material("wood_dark", (0.20, 0.12, 0.07)),
        "iron": material("iron", (0.25, 0.27, 0.28), metallic=0.55),
        "rust": material("rust", (0.45, 0.18, 0.08), metallic=0.28),
        "brass": material("brass", (0.58, 0.39, 0.13), metallic=0.5),
        "leather": material("leather", (0.27, 0.16, 0.09)),
        "plain": material("plain", (0.045, 0.035, 0.028)),
        "ground": material("Ground preview", (0.055, 0.07, 0.075)),
    }

    def move_to(obj, collection=model):
        for owner in list(obj.users_collection):
            owner.objects.unlink(obj)
        collection.objects.link(obj)
        return obj

    def finish(obj, name, mat, bevel=0.0):
        obj.name = name
        move_to(obj)
        obj.data.materials.clear()
        obj.data.materials.append(mats[mat])
        if bevel > 0.0:
            mod = obj.modifiers.new("Worn softened edges", "BEVEL")
            mod.width = bevel
            mod.segments = 1
            bpy.context.view_layer.objects.active = obj
            bpy.ops.object.modifier_apply(modifier=mod.name)
        for face in obj.data.polygons:
            face.use_smooth = False
        return obj

    def box(name, loc, size, mat, bevel=0.012):
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=loc)
        obj = bpy.context.object
        obj.dimensions = size
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        return finish(obj, name, mat, min(bevel, min(size) * 0.2))

    def cylinder(name, start, end, radius, mat, vertices=8):
        start, end = Vector(start), Vector(end)
        axis = end - start
        bpy.ops.mesh.primitive_cylinder_add(vertices=vertices, radius=radius, depth=axis.length, location=(start + end) * 0.5)
        obj = bpy.context.object
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = Vector((0.0, 0.0, 1.0)).rotation_difference(axis.normalized())
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        return finish(obj, name, mat, 0.0)

    def ico(name, loc, scale, mat):
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=1, radius=1.0, location=loc)
        obj = bpy.context.object
        obj.scale = scale
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        return finish(obj, name, mat, 0.0)

    def polygon_xz(name, points, front_y, thickness, mat):
        # Counter-clockwise in X/Z gives the visible face a -Y normal.
        n = len(points)
        verts = [(x, front_y, z) for x, z in points] + [(x, front_y + thickness, z) for x, z in points]
        faces = []
        for i in range(1, n - 1):
            faces.append((0, i, i + 1))
            faces.append((n, n + i + 1, n + i))
        for i in range(n):
            j = (i + 1) % n
            faces.append((i, j, n + j, n + i))
        mesh = bpy.data.meshes.new(name + "Mesh")
        mesh.from_pydata(verts, [], faces)
        mesh.materials.append(mats[mat])
        obj = bpy.data.objects.new(name, mesh)
        model.objects.link(obj)
        return obj

    # Heavy carcass and raised plinth: dimensions are under 1 x 0.7 x 1.9 m.
    box("Recessed carcass", (0.0, 0.02, 0.92), (0.78, 0.54, 1.62), "wood_dark", 0.025)
    box("Bottom plinth", (0.0, 0.0, 0.12), (0.98, 0.68, 0.20), "wood_dark", 0.025)
    box("Top cap", (0.0, 0.0, 1.79), (1.02, 0.70, 0.13), "wood", 0.025)
    box("Cap front lip", (0.0, -0.365, 1.73), (1.04, 0.055, 0.07), "wood_light", 0.012)

    # Side stiles, back boards, and feet.
    for side in (-1.0, 1.0):
        box("Side upright", (side * 0.405, 0.0, 0.96), (0.10, 0.62, 1.55), "wood", 0.018)
        box("Side inset plank", (side * 0.458, 0.0, 0.95), (0.015, 0.43, 1.32), "wood_light", 0.008)
        box("Foot", (side * 0.36, 0.02, 0.035), (0.16, 0.45, 0.07), "wood_dark", 0.012)
    for z in (0.30, 0.78, 1.25, 1.58):
        box("Back board", (0.0, 0.286, z), (0.70, 0.045, 0.44), "wood", 0.008)

    # Door frame and six distinct vertical planks with narrow dark seams.
    for x in (-0.365, 0.365):
        box("Door frame stile", (x, -0.345, 0.96), (0.075, 0.075, 1.48), "wood_light", 0.012)
    for z in (0.22, 1.70):
        box("Door frame rail", (0.0, -0.345, z), (0.78, 0.075, 0.09), "wood_light", 0.012)
    plank_width = 0.104
    for i in range(6):
        x = (i - 2.5) * 0.112
        tone = "wood_light" if i in (0, 3, 5) else "wood"
        box("Door plank %02d" % (i + 1), (x, -0.333, 0.96), (plank_width, 0.042, 1.36), tone, 0.008)
        # A few darker grain scars keep the face from reading as a flat box.
        if i in (1, 4):
            box("Plank grain mark", (x - 0.018, -0.356, 0.59 if i == 1 else 1.30), (0.008, 0.004, 0.22), "wood_dark", 0.001)

    # Three iron straps, forged hinges and visible rivets.
    for z in (0.32, 0.98, 1.60):
        box("Door iron strap", (0.0, -0.376, z), (0.68, 0.025, 0.035), "iron", 0.006)
    for z in (0.42, 0.98, 1.53):
        box("Hinge leaf", (-0.355, -0.397, z), (0.105, 0.035, 0.105), "rust", 0.012)
        cylinder("Hinge pin", (-0.355, -0.423, z - 0.08), (-0.355, -0.423, z + 0.08), 0.018, "iron", 8)
        for dz in (-0.033, 0.033):
            ico("Hinge rivet", (-0.355, -0.422, z + dz), (0.012, 0.008, 0.012), "brass")

    # A stamped maker plate and legible raised TOOLS label.
    box("Maker plate", (0.0, -0.397, 1.46), (0.32, 0.025, 0.12), "iron", 0.012)
    text = bpy.data.curves.new("TOOLS lettering", type="FONT")
    text.body = "TOOLS"
    text.align_x = "CENTER"
    text.align_y = "CENTER"
    text.size = 0.072
    text.extrude = 0.001
    label = bpy.data.objects.new("Raised TOOLS lettering", text)
    model.objects.link(label)
    label.location = (0.0, -0.416, 1.46)
    label.rotation_euler = (math.pi / 2.0, 0.0, 0.0)
    label.data.materials.append(mats["brass"])
    bpy.context.view_layer.objects.active = label
    label.select_set(True)
    bpy.ops.object.convert(target="MESH")
    label = bpy.context.object
    label.select_set(False)

    # A real hasp and a chunky old padlock on the right-hand door edge.
    box("Lock hasp", (0.31, -0.417, 1.04), (0.13, 0.035, 0.19), "rust", 0.018)
    box("Padlock body", (0.31, -0.448, 1.00), (0.115, 0.075, 0.12), "iron", 0.018)
    cylinder("Padlock shackle left", (0.275, -0.45, 1.055), (0.275, -0.45, 1.115), 0.012, "iron", 8)
    cylinder("Padlock shackle crown", (0.275, -0.45, 1.115), (0.345, -0.45, 1.115), 0.012, "iron", 8)
    cylinder("Padlock shackle right", (0.345, -0.45, 1.115), (0.345, -0.45, 1.055), 0.012, "iron", 8)
    box("Keyhole plate", (0.31, -0.49, 1.00), (0.034, 0.008, 0.055), "brass", 0.008)
    ico("Keyhole", (0.31, -0.496, 1.003), (0.008, 0.005, 0.015), "plain")

    # Hanging hand tools: a hammer and a toothed saw, secured by small leather loops.
    cylinder("Hammer handle", (-0.20, -0.425, 0.60), (-0.13, -0.425, 1.19), 0.026, "wood_light", 8)
    box("Hammer grip", (-0.20, -0.43, 0.66), (0.075, 0.055, 0.20), "leather", 0.018)
    box("Hammer steel head", (-0.105, -0.435, 1.21), (0.25, 0.10, 0.095), "iron", 0.025)
    box("Hammer peen", (0.04, -0.435, 1.21), (0.075, 0.11, 0.075), "rust", 0.015)

    saw_points = [
        (0.07, 0.72), (0.34, 0.83), (0.37, 0.80), (0.40, 0.85),
        (0.405, 0.78), (0.44, 0.82), (0.43, 0.74), (0.47, 0.77),
        (0.45, 0.68), (0.48, 0.71), (0.43, 0.63), (0.12, 0.55),
    ]
    polygon_xz("Saw blade", saw_points, -0.423, 0.025, "iron")
    polygon_xz("Saw wooden handle", [(-0.02, 0.69), (0.09, 0.74), (0.02, 0.56), (-0.09, 0.52)], -0.449, 0.07, "wood_light")
    for x, z in ((0.005, 0.665), (0.025, 0.60)):
        ico("Saw handle pin", (x, -0.489, z), (0.013, 0.007, 0.013), "brass")
    # Leather loops visibly retain both tools.
    for x, z in ((-0.18, 0.86), (0.39, 0.88)):
        box("Tool retaining loop", (x, -0.442, z), (0.10, 0.028, 0.045), "leather", 0.012)
        box("Loop buckle", (x, -0.461, z), (0.035, 0.012, 0.025), "brass", 0.006)

    # Slotted vents and small cabinet fasteners on the visible side face.
    for z in (1.57, 1.49, 1.41):
        box("Side vent", (0.466, -0.02, z), (0.018, 0.25, 0.018), "wood_dark", 0.004)
    for x in (-0.29, -0.08, 0.12, 0.29):
        for z in (0.28, 1.63):
            ico("Door nail", (x, -0.371, z), (0.012, 0.007, 0.012), "rust")

    # Convert the lettering to a mesh in case this script is run more than once.
    for obj in list(model.objects):
        if obj.type == "FONT":
            bpy.context.view_layer.objects.active = obj
            obj.select_set(True)
            bpy.ops.object.convert(target="MESH")
            bpy.context.object.select_set(False)

    # Separate studio-only ground, camera, and softboxes from the exported model.
    bpy.ops.mesh.primitive_plane_add(size=200.0, location=(0.0, 0.0, -0.035))
    ground = move_to(bpy.context.object, studio)
    ground.name = "Studio ground"
    ground.data.materials.append(mats["ground"])

    def aim(obj, point):
        obj.rotation_euler = (Vector(point) - obj.location).to_track_quat("-Z", "Y").to_euler()

    bpy.ops.object.camera_add(location=(2.65, -4.5, 2.35))
    camera = move_to(bpy.context.object, studio)
    camera.name = "Cupboard preview camera"
    camera.data.type = "ORTHO"
    camera.data.ortho_scale = 3.0
    aim(camera, (0.0, -0.02, 0.96))
    bpy.context.scene.camera = camera

    for name, loc, power, size in (
        ("Key softbox", (-3.0, -4.0, 4.2), 480.0, 3.2),
        ("Fill softbox", (3.0, -2.0, 2.7), 280.0, 2.4),
        ("Rim softbox", (0.5, 2.0, 3.4), 550.0, 2.2),
    ):
        bpy.ops.object.light_add(type="AREA", location=loc)
        light = move_to(bpy.context.object, studio)
        light.name = name
        light.data.energy = power
        light.data.shape = "DISK"
        light.data.size = size
        aim(light, (0.0, 0.0, 0.9))

    scene = bpy.context.scene
    scene.render.engine = "BLENDER_EEVEE"
    scene.render.resolution_x = 900
    scene.render.resolution_y = 900
    scene.render.resolution_percentage = 100
    scene.render.image_settings.file_format = "PNG"
    scene.render.filepath = PREVIEW_PATH
    scene.world.color = (0.08, 0.08, 0.08)
    scene.view_settings.view_transform = "AgX"
    scene.camera.data.lens = 55.0
    return model, scene


def export_obj(model):
    os.makedirs(MODEL_DIR, exist_ok=True)
    depsgraph = bpy.context.evaluated_depsgraph_get()
    lines = ["# CORROSION tool cupboard; authored in Blender, exported by tools/models/tool_cupboard.py"]
    vertex_offset = 0
    current_material = None
    for obj in model.objects:
        if obj.type != "MESH":
            continue
        evaluated = obj.evaluated_get(depsgraph)
        mesh = evaluated.to_mesh()
        mesh.calc_loop_triangles()
        matrix = obj.matrix_world
        lines.append("o " + obj.name.replace(" ", "_"))
        for vertex in mesh.vertices:
            p = matrix @ vertex.co
            # Blender Z-up, front -Y -> CORROSION Y-up, front -Z.
            lines.append("v %.6f %.6f %.6f" % (p.x, p.z, p.y))
        for tri in mesh.loop_triangles:
            mat = mesh.materials[tri.material_index] if mesh.materials else None
            name = mat.name.split(".", 1)[0] if mat else "wood"
            if name != current_material:
                lines.append("usemtl " + name)
                current_material = name
            a, b, c = (vertex_offset + index + 1 for index in tri.vertices)
            # The Blender-to-game axis swap mirrors the winding, so reverse it.
            lines.append("f %d %d %d" % (a, c, b))
        vertex_offset += len(mesh.vertices)
        evaluated.to_mesh_clear()
    with open(OBJ_PATH, "w", encoding="utf-8", newline="\n") as out:
        out.write("\n".join(lines) + "\n")
    return vertex_offset, sum(line.startswith("f ") for line in lines)


def run():
    model, scene = build_scene()
    vertices, triangles = export_obj(model)
    os.makedirs(MODEL_DIR, exist_ok=True)
    bpy.context.preferences.filepaths.save_version = 0
    scene.render.filepath = "//../../target/tool_cupboard_preview.png"
    bpy.ops.wm.save_as_mainfile(filepath=BLEND_PATH)
    scene.render.filepath = PREVIEW_PATH
    bpy.ops.render.render(write_still=True)
    return {
        "blend": BLEND_PATH,
        "obj": OBJ_PATH,
        "preview": PREVIEW_PATH,
        "vertices": vertices,
        "triangles": triangles,
        "model_objects": len([obj for obj in model.objects if obj.type == "MESH"]),
    }


result = run()