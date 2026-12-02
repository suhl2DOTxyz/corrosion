"""Build detailed Blender LOD0 variants for every natural world object.

Rust keeps generating the cheaper LOD1/LOD2 meshes; this catalog replaces only
the close-range LOD0. Four authored variants per ObjectKind match the existing
per-instance random selection and are merged by the chunk renderer as before.
"""

from __future__ import annotations

import math
import os
import random

import bpy
from mathutils import Vector


ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../.."))
MODEL_DIR = os.path.join(ROOT, "assets", "models")
OBJ_PATH = os.path.join(MODEL_DIR, "world_objects.obj")
BLEND_PATH = os.path.join(MODEL_DIR, "world_objects_catalog.blend")
PREVIEW_PATH = os.path.join(ROOT, "target", "world_objects_catalog_preview.png")
KINDS = (
    "pine_tree", "oak_tree", "birch_tree", "dead_tree", "snow_pine", "swamp_tree", "cactus", "palm_tree",
    "bush", "berry_bush", "dry_shrub", "hemp", "boulder", "stone_node", "metal_node", "sulfur_node",
    "autumn_oak", "autumn_birch", "mushroom",
)
VARIANTS = range(4)


def build_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for collection in list(bpy.data.collections):
        bpy.data.collections.remove(collection)
    scene = bpy.context.scene
    assets = bpy.data.collections.new("CORROSION Natural LOD0 Models")
    scene.collection.children.link(assets)
    stage = bpy.data.collections.new("Natural Model Preview")
    scene.collection.children.link(stage)
    materials = {}

    def material(surface, color):
        color = tuple(max(0.0, min(1.0, c)) for c in color)
        rgb = tuple(round(c * 255) for c in color)
        name = f"{surface}_{rgb[0]:02x}{rgb[1]:02x}{rgb[2]:02x}"
        if name not in materials:
            mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
            mat.diffuse_color = (*color, 1.0)
            mat.use_nodes = True
            shader = mat.node_tree.nodes.get("Principled BSDF")
            shader.inputs["Base Color"].default_value = (*color, 1.0)
            shader.inputs["Roughness"].default_value = 0.9
            materials[name] = mat
        return materials[name]

    def finish(obj, surface, color):
        for owner in list(obj.users_collection):
            owner.objects.unlink(obj)
        assets.objects.link(obj)
        obj.data.materials.clear()
        obj.data.materials.append(material(surface, color))
        for face in obj.data.polygons:
            face.use_smooth = False
        return obj

    # Geometry helpers accept the game's X/Y-up/Z convention.
    def rod(name, start, end, r0, color, surface="bark", r1=None, sides=7):
        start, end = Vector(start), Vector(end)
        a, b = Vector((start.x, start.z, start.y)), Vector((end.x, end.z, end.y))
        axis = b - a
        bpy.ops.mesh.primitive_cone_add(
            vertices=sides,
            radius1=r0,
            radius2=r0 if r1 is None else r1,
            depth=axis.length,
            location=(a + b) * 0.5,
        )
        obj = bpy.context.object
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = Vector((0.0, 0.0, 1.0)).rotation_difference(axis.normalized())
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def cone(name, base, radius, height, color, surface="foliage", sides=8):
        base = Vector(base)
        bpy.ops.mesh.primitive_cone_add(
            vertices=sides,
            radius1=radius,
            radius2=0.0,
            depth=height,
            location=(base.x, base.z + height * 0.5, base.y),
        )
        obj = bpy.context.object
        obj.name = name
        return finish(obj, surface, color)

    def blob(name, center, radii, color, surface="foliage", subdivisions=2):
        center = Vector(center)
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=subdivisions, radius=1.0, location=(center.x, center.z, center.y))
        obj = bpy.context.object
        obj.scale = (radii[0], radii[2], radii[1])
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def leaf_blade(name, start, tip, width, color):
        start, tip = Vector(start), Vector(tip)
        direction = (tip - start).normalized()
        side = Vector((direction.z, 0.0, -direction.x)).normalized() * width * 0.5
        mid = start.lerp(tip, 0.48)
        points = (start, mid + side, tip, mid - side)
        vertices = [(point.x, point.z, point.y) for point in points]
        faces = [(0, 1, 2), (0, 2, 3), (2, 1, 0), (3, 2, 0)]
        mesh = bpy.data.meshes.new(name + "Mesh")
        mesh.from_pydata(vertices, [], faces)
        mesh.materials.append(material("foliage", color))
        obj = bpy.data.objects.new(name, mesh)
        assets.objects.link(obj)
        return obj

    def box(name, a, b, color, surface="bark"):
        a, b = Vector(a), Vector(b)
        d = b - a
        size = Vector(tuple(abs(v) for v in d))
        mid = (a + b) * 0.5
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=(mid.x, mid.z, mid.y))
        obj = bpy.context.object
        obj.dimensions = (size.x, size.z, size.y)
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def berry_leaf_tree(rng, kind):
        autumn = kind.startswith("autumn_")
        if kind.endswith("oak"):
            h = rng.uniform(3.0, 3.8)
            rod("Oak trunk", (0, 0, 0), (0, h, 0), 0.46, (0.28, 0.19, 0.12), "bark", 0.3, 8)
            for index in range(4):
                angle = math.tau * index / 4 + rng.uniform(-0.2, 0.2)
                end = (math.cos(angle) * 1.45, h + 0.7, math.sin(angle) * 1.45)
                rod("Heavy crown branch", (0, h * 0.68, 0), end, 0.17, (0.3, 0.21, 0.13), "bark", 0.065, 6)
            leaf = (rng.uniform(0.58, 0.78), rng.uniform(0.18, 0.36), rng.uniform(0.055, 0.12)) if autumn else (0.21, 0.35, 0.14)
            for i in range(6):
                angle = math.tau * i / 6 + rng.uniform(-0.18, 0.18)
                r = rng.uniform(1.45, 2.0)
                off = (math.cos(angle) * r * 0.62, h + rng.uniform(0.85, 1.35), math.sin(angle) * r * 0.62)
                blob("Faceted oak canopy", off, (r, r * 0.68, r), leaf, "foliage", 2)
            # A few darker leaf clusters create depth and break up the silhouette.
            for i in range(3):
                angle = math.tau * i / 3
                blob("Shadowed leaf pocket", (math.cos(angle) * 1.1, h + 0.55, math.sin(angle) * 1.1), (0.72, 0.62, 0.7), tuple(c * 0.7 for c in leaf), "foliage", 1)
        else:
            h = rng.uniform(6.0, 7.5)
            rod("Birch trunk", (0, 0, 0), (0, h, 0), 0.21, (0.82, 0.8, 0.73), "bark", 0.105, 8)
            for y in (0.65, 1.45, 2.4, 3.5, 4.7, 5.8):
                angle = rng.uniform(0.0, math.tau)
                center = (math.cos(angle) * 0.19, y, math.sin(angle) * 0.19)
                rod("Birch bark scar", (center[0]-0.06, y, center[2]), (center[0]+0.06, y+0.055, center[2]), 0.035, (0.25, 0.23, 0.21), "plain", 0.035, 5)
            leaf = (0.78, 0.55, 0.1) if kind == "autumn_birch" else (0.42, 0.53, 0.2)
            for i in range(5):
                angle = math.tau * i / 5 + rng.uniform(-0.25, 0.25)
                y = h * (0.6 + i * 0.07)
                off = (math.cos(angle) * rng.uniform(0.35, 0.75), y, math.sin(angle) * rng.uniform(0.35, 0.75))
                blob("Birch crown cluster", off, (1.25, 1.45, 1.25), leaf, "foliage", 2)

    def create(kind, rng):
        bark, dark_bark = (0.3, 0.21, 0.14), (0.19, 0.14, 0.1)
        if kind in ("oak_tree", "autumn_oak", "birch_tree", "autumn_birch"):
            berry_leaf_tree(rng, kind)
        elif kind in ("pine_tree", "snow_pine"):
            h = rng.uniform(8.0, 11.0)
            lean = rng.uniform(-0.18, 0.18)
            rod("Pine trunk", (0, 0, 0), (lean, h * 0.48, 0), 0.33, bark, "bark", 0.16, 8)
            for tier in range(5):
                f = tier / 5
                base_y = h * (0.18 + f * 0.58)
                rad = 2.75 * (1.0 - f * 0.68) * rng.uniform(0.88, 1.1)
                height = h * 0.32 * (1.0 - f * 0.18)
                green = (0.12 + f * 0.04, rng.uniform(0.22, 0.32), 0.12)
                cone("Layered evergreen boughs", (lean * base_y / h, base_y, 0), rad, height, green, "foliage", 8)
                if kind == "snow_pine":
                    cone("Snow-dusted crown", (lean * base_y / h, base_y + height * 0.74, 0), rad * 0.43, height * 0.28, (0.82, 0.87, 0.91), "foliage", 8)
            for tier in range(3):
                y = h * (0.32 + tier * 0.18)
                for side in (-1.0, 1.0):
                    angle = tier * 2.15 + side * 0.3
                    end = (math.cos(angle) * 1.7, y + 0.5, math.sin(angle) * 1.7)
                    rod("Pine branch", (lean * y / h, y, 0), end, 0.075, bark, "bark", 0.025, 5)
        elif kind == "dead_tree":
            h = rng.uniform(4.5, 6.0)
            rod("Dead trunk", (0, 0, 0), (0.1, h, 0), 0.31, (0.36, 0.32, 0.28), "bark", 0.1, 7)
            for i in range(6):
                angle = rng.uniform(0.0, math.tau)
                y = h * rng.uniform(0.32, 0.84)
                length = rng.uniform(1.0, 2.25)
                start = (0.1 * y / h, y, 0)
                elbow = (math.cos(angle) * length * 0.58, y + length * 0.24, math.sin(angle) * length * 0.58)
                tip = (elbow[0] + math.cos(angle) * length * 0.38, elbow[1] + length * 0.38, elbow[2] + math.sin(angle) * length * 0.38)
                rod("Broken deadwood branch", start, elbow, 0.11, (0.34, 0.29, 0.24), "bark", 0.055, 5)
                rod("Snapped branch tip", elbow, tip, 0.055, (0.31, 0.27, 0.23), "bark", 0.012, 4)
            for y in (0.8, 1.0, 1.2):
                box("Exposed split wood", (-0.08, y, -0.02), (0.08, y+0.035, 0.02), (0.63, 0.52, 0.38), "wood")
        elif kind == "swamp_tree":
            h = rng.uniform(3.5, 4.5)
            rod("Bog tree trunk", (0, 0, 0), (0, h, 0), 0.58, dark_bark, "bark", 0.34, 9)
            for i in range(7):
                angle = math.tau * i / 7
                foot = (math.cos(angle) * 1.3, -0.25, math.sin(angle) * 1.3)
                rod("Flared swamp root", (0, h * 0.22, 0), foot, 0.2, dark_bark, "bark", 0.07, 6)
            for i in range(5):
                angle = math.tau * i / 5
                start = (math.cos(angle) * 0.3, h * 0.72, math.sin(angle) * 0.3)
                end = (math.cos(angle) * 1.65, h + 0.5, math.sin(angle) * 1.65)
                rod("Low crown branch", start, end, 0.16, dark_bark, "bark", 0.06, 6)
                blob("Mossy canopy", (end[0], h + 0.65, end[2]), (1.35, 0.7, 1.35), (0.19, 0.27, 0.11), "foliage", 2)
        elif kind == "cactus":
            green = (0.22, 0.39, 0.17)
            h = rng.uniform(2.2, 3.2)
            rod("Cactus main column", (0, 0, 0), (0, h, 0), 0.3, green, "plain", 0.26, 10)
            for side in (-1.0, 1.0):
                y = h * rng.uniform(0.35, 0.6)
                elbow = (side * 0.78, y, 0.0)
                rod("Cactus arm", (side * 0.2, y, 0), elbow, 0.16, green, "plain", 0.14, 8)
                rod("Cactus arm tip", elbow, (side * 0.78, y + rng.uniform(0.65, 1.1), 0), 0.14, green, "plain", 0.12, 8)
            for i in range(14):
                angle = i * 2.4
                y = h * (0.12 + (i % 7) * 0.12)
                x, z = math.cos(angle) * 0.28, math.sin(angle) * 0.28
                rod("Pale cactus spine", (x, y, z), (x + math.cos(angle)*0.07, y+0.08, z + math.sin(angle)*0.07), 0.009, (0.8, 0.76, 0.59), "plain", 0.002, 4)
        elif kind == "palm_tree":
            h = rng.uniform(5.5, 7.0)
            lean = rng.uniform(0.5, 1.2)
            point = lambda t: (lean * t * t, h * t, 0)
            for i in range(7):
                t0, t1 = i / 7, (i + 1) / 7
                rod("Curved palm trunk", point(t0), point(t1), 0.27 - 0.1*t0, (0.43, 0.34, 0.23), "bark", 0.27 - 0.1*t1, 7)
            top = point(1.0)
            for i in range(7):
                angle = math.tau * i / 7
                direction = (math.cos(angle), 0, math.sin(angle))
                mid = (top[0] + direction[0]*1.45, h + 0.38, direction[2]*1.45)
                tip = (top[0] + direction[0]*3.0, h - 1.2, direction[2]*3.0)
                rod("Palm frond midrib", top, mid, 0.045, (0.36, 0.29, 0.17), "bark", 0.018, 5)
                for j in range(1, 5):
                    t = j / 5
                    center = (top[0] + direction[0]*(3.0*t), h + 0.38*(1-t) - 1.2*t*t, direction[2]*(3.0*t))
                    leaf_len = 0.6 * (1.0 - 0.35*t)
                    for side in (-1, 1):
                        across = (-direction[2]*side, 0, direction[0]*side)
                        end = (center[0] + across[0]*leaf_len - direction[0]*0.1, center[1] - leaf_len*0.35, center[2] + across[2]*leaf_len - direction[2]*0.1)
                        leaf_blade("Palm leaflet", center, end, leaf_len * 0.58, (0.22, 0.39, 0.12))
                rod("Drooping frond tip", mid, tip, 0.025, (0.22, 0.38, 0.12), "foliage", 0.004, 3)
        elif kind in ("bush", "berry_bush"):
            for i in range(7):
                angle = math.tau * i / 7
                r = rng.uniform(0.3, 0.62)
                center = (math.cos(angle)*0.38, rng.uniform(0.25, 0.65), math.sin(angle)*0.38)
                blob("Layered shrub foliage", center, (r, r*0.8, r), (rng.uniform(0.16,0.24), rng.uniform(0.28,0.4), 0.13), "foliage", 2)
                rod("Bush twig", (0, 0.05, 0), center, 0.045, bark, "bark", 0.02, 5)
                if kind == "berry_bush":
                    for j in range(2):
                        bcenter = (center[0] + rng.uniform(-0.18,0.18), center[1] - 0.08 + j*0.14, center[2] - 0.04)
                        blob("Clustered red berry", bcenter, (0.075,0.075,0.075), (0.61,0.07,0.12), "plain", 1)
        elif kind == "dry_shrub":
            for i in range(12):
                angle = rng.uniform(0.0, math.tau)
                radius, height = rng.uniform(0.35, 0.8), rng.uniform(0.5, 1.1)
                end = (math.cos(angle)*radius, height, math.sin(angle)*radius)
                elbow = (end[0]*0.45, height*0.55, end[2]*0.45)
                rod("Forked dry branch", (0,0,0), elbow, 0.045, (0.48,0.39,0.24), "bark", 0.025, 4)
                rod("Dry twig", elbow, end, 0.027, (0.55,0.44,0.27), "bark", 0.008, 4)
                for side in (-1, 1):
                    tip = (end[0] + side*0.12, end[1]+0.12, end[2])
                    rod("Twig fork", end, tip, 0.015, (0.5,0.4,0.25), "bark", 0.004, 4)
        elif kind == "hemp":
            for i in range(5):
                x, z = rng.uniform(-0.28,0.28), rng.uniform(-0.28,0.28)
                h = rng.uniform(1.0,1.55)
                top = (x+rng.uniform(-0.12,0.12), h, z+rng.uniform(-0.12,0.12))
                rod("Hemp stalk", (x,0,z), top, 0.035, (0.35,0.48,0.21), "bark", 0.02, 5)
                for j in range(3):
                    angle = i*1.7+j*math.pi/2
                    base = (x, h*(0.25+j*0.12), z)
                    end = (x+math.cos(angle)*0.42, base[1]+0.23, z+math.sin(angle)*0.42)
                    rod("Hemp leaf stem", base, end, 0.018, (0.32,0.48,0.19), "bark", 0.009, 4)
                    blob("Saw-edged hemp leaflet", end, (0.2,0.045,0.09), (0.27,0.5,0.16), "foliage", 1)
                cone("Hemp flower cluster", (top[0], top[1]-0.16, top[2]), 0.13, 0.3, (0.48,0.58,0.29), "foliage", 6)
        elif kind == "mushroom":
            for i in range(5):
                angle = i*2.4 + rng.uniform(-0.25,0.25)
                d = 0.0 if i == 0 else rng.uniform(0.1,0.28)
                base = (math.cos(angle)*d,0,math.sin(angle)*d)
                height = rng.uniform(0.12,0.24)
                rod("Pale mushroom stem", base, (base[0],height,base[2]), 0.028, (0.87,0.82,0.7), "plain", 0.02, 6)
                blob("Rust-brown mushroom cap", (base[0],height,base[2]), (0.12,0.055,0.12), (rng.uniform(0.48,0.7),0.34,0.19), "hide", 1)
                for j in range(2):
                    a = j*math.tau/2
                    blob("Cap fleck", (base[0]+math.cos(a)*0.045,height+0.034,base[2]+math.sin(a)*0.045), (0.012,0.006,0.012), (0.84,0.76,0.61), "plain", 1)
        elif kind in ("boulder", "stone_node", "metal_node", "sulfur_node"):
            radii = (1.8,1.3,1.65) if kind == "boulder" else (1.0,0.8,0.95)
            color = (0.43,0.42,0.4) if kind == "boulder" else (0.55,0.54,0.51)
            blob("Angular ore-bearing rock", (0,0.38 if kind == "boulder" else 0.25,0), radii, color, "stone", 2)
            if kind == "stone_node":
                for i in range(5):
                    angle = math.tau*i/5
                    blob("Broken stone shard", (math.cos(angle)*0.76,0.12,math.sin(angle)*0.76), (0.27,0.32,0.25), (0.5,0.49,0.46), "stone", 1)
            elif kind == "metal_node":
                for i in range(13):
                    angle = i*2.4
                    y = rng.uniform(0.12,0.95)
                    r = math.sqrt(max(0.01,1-(y-0.45)**2))*0.78
                    blob("Rusty exposed metal vein", (math.cos(angle)*r,y,math.sin(angle)*r), (0.15,0.1,0.12), (rng.uniform(0.46,0.64),0.24,0.12), "metal", 1)
            elif kind == "sulfur_node":
                for i in range(17):
                    angle = i*2.4
                    y = rng.uniform(0.08,0.95)
                    r = math.sqrt(max(0.01,1-(y-0.4)**2))*0.79
                    blob("Bright sulfur crystal", (math.cos(angle)*r,y,math.sin(angle)*r), (0.11,0.12,0.13), (0.86,0.72,0.14), "stone", 1)

    models = []
    for kind in KINDS:
        for variant in VARIANTS:
            before = set(scene.objects)
            create(kind, random.Random(0xC0FFEE + KINDS.index(kind)*31 + variant*997))
            parts = [obj for obj in scene.objects if obj not in before and obj.type == "MESH"]
            if not parts:
                raise RuntimeError(f"{kind} variant {variant} created no mesh")
            bpy.ops.object.select_all(action="DESELECT")
            for obj in parts:
                obj.select_set(True)
                bpy.context.view_layer.objects.active = obj
                bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)
            bpy.context.view_layer.objects.active = parts[0]
            if len(parts) > 1:
                bpy.ops.object.join()
                obj = bpy.context.object
            else:
                obj = parts[0]
            obj.name = f"world_{kind}_{variant}"
            obj.data.name = obj.name + "Mesh"
            models.append(obj)
            bpy.ops.object.select_all(action="DESELECT")

    columns, spacing = 6, 8.0
    rows = math.ceil(len(models)/columns)
    for index, obj in enumerate(models):
        obj.location = ((index%columns-(columns-1)*0.5)*spacing,(index//columns-(rows-1)*0.5)*spacing,0)
        label_data = bpy.data.curves.new(obj.name+"Label",type="FONT")
        label_data.body = obj.name.removeprefix("world_").replace("_"," ")
        label_data.size = 0.19
        label_data.align_x = "CENTER"
        label = bpy.data.objects.new(obj.name+" Label",label_data)
        stage.objects.link(label)
        label.location = (obj.location.x,obj.location.y-2.0,0.02)
        label.data.materials.append(material("plain",(0.9,0.87,0.8)))

    def aim(obj, point):
        obj.rotation_euler = (Vector(point)-obj.location).to_track_quat("-Z","Y").to_euler()
    bpy.ops.object.camera_add(location=(0,-54,74))
    camera=bpy.context.object
    for owner in list(camera.users_collection): owner.objects.unlink(camera)
    stage.objects.link(camera)
    camera.name="Natural model catalog camera"
    camera.data.type="ORTHO"
    camera.data.ortho_scale=96.0
    aim(camera,(0,0,0))
    scene.camera=camera
    bpy.ops.mesh.primitive_plane_add(size=120,location=(0,0,-0.65))
    ground=bpy.context.object
    for owner in list(ground.users_collection): owner.objects.unlink(ground)
    stage.objects.link(ground)
    ground.name="Preview ground"
    ground.data.materials.append(material("plain",(0.055,0.065,0.06)))
    for name,location,power,size in (("Key",(-22,-25,48),9500,24),("Fill",(28,-6,32),6500,20),("Rim",(0,30,40),8000,22)):
        bpy.ops.object.light_add(type="AREA",location=location)
        light=bpy.context.object
        for owner in list(light.users_collection): owner.objects.unlink(light)
        stage.objects.link(light)
        light.name=name
        light.data.energy=power
        light.data.shape="DISK"
        light.data.size=size
        aim(light,(0,0,0))
    scene.render.engine="BLENDER_EEVEE"
    scene.render.resolution_x=1800
    scene.render.resolution_y=1800
    scene.render.resolution_percentage=100
    scene.render.image_settings.file_format="PNG"
    scene.render.filepath=PREVIEW_PATH
    scene.world.color=(0.07,0.08,0.07)
    scene.view_settings.view_transform="AgX"
    return models,scene


def export_obj(models):
    lines=["# CORROSION Blender-authored natural-object LOD0 models; generated by tools/models/world_objects.py"]
    offset=triangles=0
    for obj in models:
        mesh=obj.data
        mesh.calc_loop_triangles()
        lines.append("o "+obj.name)
        for v in mesh.vertices:
            p=v.co
            lines.append("v %.6f %.6f %.6f"%(p.x,p.z,p.y))
        current=None
        for tri in mesh.loop_triangles:
            mat=mesh.materials[tri.material_index] if mesh.materials else None
            name=mat.name if mat else "plain_777777"
            if name!=current:
                lines.append("usemtl "+name)
                current=name
            a,b,c=(offset+i+1 for i in tri.vertices)
            lines.append(f"f {a} {c} {b}")
            triangles+=1
        offset+=len(mesh.vertices)
    os.makedirs(MODEL_DIR,exist_ok=True)
    with open(OBJ_PATH,"w",encoding="utf-8",newline="\n") as out:
        out.write("\n".join(lines)+"\n")
    return offset,triangles


def run():
    models,scene=build_scene()
    vertices,triangles=export_obj(models)
    bpy.context.preferences.filepaths.save_version=0
    scene.render.filepath="//../../target/world_objects_catalog_preview.png"
    bpy.ops.wm.save_as_mainfile(filepath=BLEND_PATH)
    scene.render.filepath=PREVIEW_PATH
    bpy.ops.render.render(write_still=True)
    return {"models":len(models),"vertices":vertices,"triangles":triangles,"blend":BLEND_PATH,"obj":OBJ_PATH,"preview":PREVIEW_PATH}


result=run()