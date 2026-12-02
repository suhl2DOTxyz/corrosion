"""Author Blender models for wildlife, NPCs and remote survivors.

Exports separate body and animated-limb meshes in the same local coordinates
used by `remote.rs`, plus the five reusable survivor body parts. Keeping these
pieces separate lets the client preserve its existing gait and held-item logic.
"""

from __future__ import annotations

import math
import os

import bpy
from mathutils import Vector


ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "../.."))
MODEL_DIR = os.path.join(ROOT, "assets", "models")
OBJ_PATH = os.path.join(MODEL_DIR, "actors.obj")
BLEND_PATH = os.path.join(MODEL_DIR, "actor_catalog.blend")
PREVIEW_PATH = os.path.join(ROOT, "target", "actor_catalog_preview.png")
SPECIES = ("deer", "rabbit", "wolf", "bear", "trader", "scavenger")


def build_scene():
    bpy.ops.object.select_all(action="SELECT")
    bpy.ops.object.delete(use_global=False)
    for collection in list(bpy.data.collections):
        bpy.data.collections.remove(collection)
    scene = bpy.context.scene
    assets = bpy.data.collections.new("CORROSION Actor Models")
    scene.collection.children.link(assets)
    stage = bpy.data.collections.new("Actor Catalog Preview")
    scene.collection.children.link(stage)
    materials = {}

    def material(surface, color):
        color = tuple(max(0.0, min(1.0, channel)) for channel in color)
        rgb = tuple(round(channel * 255) for channel in color)
        name = f"{surface}_{rgb[0]:02x}{rgb[1]:02x}{rgb[2]:02x}"
        if name not in materials:
            mat = bpy.data.materials.get(name) or bpy.data.materials.new(name)
            mat.diffuse_color = (*color, 1.0)
            mat.use_nodes = True
            shader = mat.node_tree.nodes.get("Principled BSDF")
            shader.inputs["Base Color"].default_value = (*color, 1.0)
            shader.inputs["Roughness"].default_value = 0.86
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

    def blob(name, center, radii, surface, color, subdivisions=2):
        center = Vector(center)
        bpy.ops.mesh.primitive_ico_sphere_add(subdivisions=subdivisions, radius=1.0, location=(center.x, center.z, center.y))
        obj = bpy.context.object
        obj.scale = (radii[0], radii[2], radii[1])
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def rod(name, start, end, r0, r1, surface, color, sides=7):
        start, end = Vector(start), Vector(end)
        a = Vector((start.x, start.z, start.y))
        b = Vector((end.x, end.z, end.y))
        axis = b - a
        bpy.ops.mesh.primitive_cone_add(vertices=sides, radius1=r0, radius2=r1, depth=axis.length, location=(a+b)*0.5)
        obj = bpy.context.object
        obj.rotation_mode = "QUATERNION"
        obj.rotation_quaternion = Vector((0.0, 0.0, 1.0)).rotation_difference(axis.normalized())
        bpy.ops.object.transform_apply(location=False, rotation=True, scale=True)
        obj.name = name
        return finish(obj, surface, color)

    def box(name, a, b, surface, color, bevel=0.01):
        a, b = Vector(a), Vector(b)
        d = b - a
        size = Vector(tuple(abs(value) for value in d))
        mid = (a+b)*0.5
        bpy.ops.mesh.primitive_cube_add(size=1.0, location=(mid.x, mid.z, mid.y))
        obj = bpy.context.object
        obj.dimensions = (size.x, size.z, size.y)
        bpy.ops.object.transform_apply(location=False, rotation=False, scale=True)
        obj.name = name
        obj.data.materials.append(material(surface, color))
        mod = obj.modifiers.new("Soft low-poly edges", "BEVEL")
        mod.width = min(bevel, min(size)*0.18)
        mod.segments = 1
        bpy.context.view_layer.objects.active = obj
        bpy.ops.object.modifier_apply(modifier=mod.name)
        return finish(obj, surface, color)


    def make_deer(part):
        hide=(0.55,0.4,0.25)
        if part=="body":
            blob("Warm russet barrel",(0,0.96,0.12),(0.24,0.31,0.55),"hide",hide,2)
            blob("Strong shoulder",(0,1.0,-0.27),(0.23,0.29,0.3),"hide",(0.53,0.39,0.24),2)
            blob("Cream belly",(0,0.78,0.08),(0.19,0.12,0.42),"hide",(0.76,0.68,0.56),2)
            blob("White tail",(0,1.1,0.61),(0.1,0.15,0.12),"hide",(0.83,0.79,0.68),1)
            rod("Tapered neck",(0,1.04,-0.4),(0,1.52,-0.66),0.15,0.095,"hide",hide,7)
            blob("Deer head",(0,1.57,-0.7),(0.15,0.16,0.2),"hide",(0.55,0.4,0.25),2)
            blob("Velvet muzzle",(0,1.51,-0.87),(0.1,0.075,0.16),"hide",(0.69,0.53,0.37),2)
            blob("Dark nose",(0,1.54,-1.0),(0.05,0.045,0.05),"plain",(0.15,0.11,0.08),1)
            for side in (-1.0,1.0):
                blob("Bright eye",(side*0.126,1.61,-0.79),(0.025,0.03,0.022),"plain",(0.08,0.055,0.035),1)
                rod("Ear",(side*0.1,1.63,-0.65),(side*0.3,1.78,-0.53),0.055,0.018,"hide",(0.58,0.4,0.25),5)
                base=(side*0.06,1.68,-0.65)
                crown=(side*0.27,1.91,-0.63)
                rod("Antler beam",base,crown,0.026,0.012,"bone",(0.72,0.62,0.43),5)
                rod("Antler tine",(side*0.2,1.82,-0.64),(side*0.39,1.99,-0.62),0.017,0.008,"bone",(0.72,0.62,0.43),5)
                rod("Antler tip",(side*0.26,1.9,-0.63),(side*0.25,2.08,-0.62),0.014,0.006,"bone",(0.72,0.62,0.43),5)
        else:
            rod("Long lower leg",(0,-0.78,0),(0,-0.03,0),0.028,0.05,"hide",(0.45,0.32,0.2),5)
            rod("Upper leg",(0,-0.38,0),(0,-0.04,0),0.05,0.07,"hide",hide,6)
            box("Split hoof",(-0.045,-0.81,-0.055),(0.045,-0.68,0.055),"plain",(0.16,0.12,0.09),0.008)

    def make_rabbit(part):
        fur=(0.5,0.45,0.38)
        if part=="body":
            blob("Compact rabbit body",(0,0.2,0.05),(0.13,0.13,0.19),"hide",fur,2)
            blob("Round rabbit head",(0,0.3,-0.15),(0.09,0.09,0.1),"hide",fur,2)
            blob("Soft muzzle",(0,0.27,-0.24),(0.055,0.045,0.065),"hide",(0.84,0.78,0.7),1)
            blob("Cotton tail",(0,0.22,0.24),(0.045,0.045,0.045),"hide",(0.9,0.9,0.88),1)
            for side in (-1.0,1.0):
                rod("Tall ear",(side*0.04,0.36,-0.16),(side*0.055,0.57,-0.16),0.028,0.018,"hide",fur,6)
                rod("Ear inner",(side*0.04,0.39,-0.19),(side*0.055,0.54,-0.19),0.012,0.008,"plain",(0.72,0.39,0.38),5)
                blob("Glossy eye",(side*0.078,0.34,-0.19),(0.015,0.017,0.014),"plain",(0.07,0.05,0.04),1)
            for side in (-1.0,1.0):
                rod("Whisker",(side*0.025,0.26,-0.25),(side*0.12,0.27,-0.31),0.004,0.003,"plain",(0.54,0.5,0.43),4)
        else:
            blob("Hind haunch",(0,-0.035,0.02),(0.075,0.085,0.105),"hide",fur,1)
            rod("Rabbit shank",(0,-0.12,0),(0,-0.035,0),0.025,0.035,"hide",fur,5)
            box("Rabbit foot",(-0.04,-0.13,-0.08),(0.04,-0.095,0.07),"hide",(0.55,0.48,0.41),0.01)

    def make_wolf(part):
        fur=(0.46,0.45,0.43)
        if part=="body":
            blob("Lean wolf torso",(0,0.63,0.02),(0.23,0.29,0.58),"hide",fur,2)
            blob("Powerful shoulders",(0,0.64,-0.34),(0.24,0.32,0.32),"hide",(0.42,0.41,0.4),2)
            blob("Pale throat",(0,0.61,-0.45),(0.19,0.21,0.23),"hide",(0.7,0.68,0.62),2)
            rod("Wolf neck",(0,0.72,-0.45),(0,0.87,-0.75),0.19,0.14,"hide",fur,7)
            blob("Wolf head",(0,0.9,-0.78),(0.19,0.19,0.23),"hide",fur,2)
            blob("Long muzzle",(0,0.82,-0.98),(0.12,0.095,0.2),"hide",(0.38,0.36,0.34),2)
            blob("Black nose",(0,0.84,-1.14),(0.07,0.055,0.06),"plain",(0.1,0.09,0.08),1)
            for side in (-1.0,1.0):
                blob("Wolf eye",(side*0.17,0.91,-0.88),(0.028,0.035,0.025),"plain",(0.06,0.055,0.05),1)
                rod("Pointed ear",(side*0.1,1.02,-0.69),(side*0.14,1.23,-0.74),0.09,0.012,"hide",(0.38,0.36,0.33),5)
                blob("Ear inner",(side*0.105,1.05,-0.71),(0.035,0.08,0.022),"plain",(0.28,0.19,0.17),1)
            rod("Bushy tail",(0,0.69,0.48),(0,0.49,0.88),0.075,0.035,"hide",fur,6)
        else:
            rod("Wolf upper leg",(0,-0.48,0),(0,-0.18,0),0.075,0.08,"hide",fur,6)
            rod("Wolf lower leg",(0,-0.48,0),(0,-0.05,0),0.045,0.065,"hide",(0.4,0.39,0.37),5)
            blob("Wolf paw",(0,-0.46,-0.025),(0.085,0.07,0.12),"hide",(0.35,0.34,0.32),1)
            for side in (-1,1):
                rod("Dark claw",(side*0.045,-0.48,-0.09),(side*0.045,-0.46,-0.14),0.014,0.005,"plain",(0.12,0.1,0.08),4)

    def make_bear(part):
        fur=(0.25,0.19,0.14)
        if part=="body":
            blob("Massive bear barrel",(0,0.95,0.05),(0.48,0.45,0.85),"hide",fur,2)
            blob("Raised shoulder hump",(0,1.2,0.18),(0.42,0.42,0.5),"hide",(0.29,0.22,0.16),2)
            blob("Bear head",(0,1.06,-0.42),(0.4,0.48,0.43),"hide",(0.23,0.17,0.13),2)
            blob("Muzzle",(0,0.93,-0.73),(0.28,0.23,0.29),"hide",(0.42,0.34,0.27),2)
            blob("Wet nose",(0,0.98,-0.99),(0.13,0.11,0.1),"plain",(0.08,0.07,0.06),1)
            for side in (-1.0,1.0):
                blob("Round ear",(side*0.32,1.39,-0.43),(0.13,0.14,0.12),"hide",fur,1)
                blob("Bear eye",(side*0.28,1.16,-0.75),(0.035,0.04,0.03),"plain",(0.07,0.055,0.04),1)
                for j in range(3):
                    x=side*(0.1+j*0.08)
                    rod("Chest fur strand",(x,1.2,-0.1),(x,0.72,-0.5),0.04,0.015,"hide",(0.55,0.44,0.32),5)
        else:
            rod("Heavy foreleg",(0,-0.62,0),(0,-0.05,0),0.13,0.18,"hide",fur,7)
            blob("Broad paw",(0,-0.57,-0.035),(0.16,0.1,0.19),"hide",(0.19,0.14,0.1),1)
            for side in (-1,0,1):
                rod("Bear claw",(side*0.09,-0.59,-0.13),(side*0.09,-0.56,-0.22),0.026,0.008,"bone",(0.74,0.68,0.55),5)

    def make_trader(part):
        if part=="body":
            box("Long green coat",(-0.25,0.88,-0.14),(0.25,1.54,0.14),"cloth",(0.24,0.32,0.22),0.055)
            box("Leather backpack",(-0.23,0.96,0.13),(0.23,1.58,0.42),"hide",(0.42,0.3,0.19),0.045)
            for side in (-1.0,1.0):
                box("Pack strap",(side*0.12,1.02,-0.17),(side*0.16,1.52,-0.12),"hide",(0.19,0.14,0.09),0.015)
            box("Wide belt",(-0.25,0.94,-0.16),(0.25,1.02,-0.12),"hide",(0.2,0.16,0.11),0.01)
            box("Belt buckle",(-0.035,0.94,-0.18),(0.035,1.02,-0.14),"metal",(0.65,0.5,0.22),0.006)
            blob("Weathered face",(0,1.68,0),(0.15,0.17,0.16),"hide",(0.55,0.42,0.33),2)
            blob("Broad hat brim",(0,1.79,0),(0.32,0.035,0.3),"hide",(0.3,0.22,0.15),1)
            rod("Hat crown",(0,1.79,0),(0,1.95,0),0.17,0.12,"hide",(0.3,0.22,0.15),8)
            box("Trader scarf",(-0.19,1.48,-0.16),(0.19,1.56,-0.08),"cloth",(0.64,0.42,0.19),0.014)
        elif part=="limb":
            box("Trader trouser leg",(-0.085,-0.82,-0.075),(0.085,0.0,0.075),"cloth",(0.26,0.24,0.2),0.025)
            box("Trader boot",(-0.09,-0.86,-0.12),(0.09,-0.73,0.1),"hide",(0.16,0.12,0.08),0.018)

    def make_scavenger(part):
        if part=="body":
            box("Patchwork coat",(-0.23,0.88,-0.13),(0.23,1.5,0.13),"cloth",(0.25,0.25,0.21),0.04)
            box("Armoured chest patch",(-0.2,1.0,-0.16),(0.2,1.42,-0.1),"hide",(0.21,0.19,0.15),0.012)
            blob("Covered face",(0,1.68,0),(0.14,0.16,0.15),"hide",(0.5,0.39,0.32),2)
            blob("Hood",(0,1.74,0.03),(0.18,0.16,0.17),"cloth",(0.19,0.18,0.16),2)
            box("Face wrap",(-0.11,1.57,-0.14),(0.11,1.67,-0.08),"cloth",(0.4,0.34,0.26),0.01)
            for x in (-0.065,0.065):
                blob("Hood eye slit",(x,1.69,-0.13),(0.025,0.018,0.008),"plain",(0.04,0.035,0.03),1)
            box("Rusted backpack",(-0.21,0.95,0.13),(0.21,1.45,0.36),"hide",(0.23,0.19,0.13),0.035)
            rod("Pipe weapon",(0.3,0.75,-0.15),(0.32,1.25,-0.45),0.03,0.03,"metal",(0.45,0.3,0.2),5)
            box("Ragged coat patch",(-0.22,1.08,-0.17),(-0.1,1.24,-0.13),"cloth",(0.53,0.38,0.22),0.006)
        else:
            box("Burlap trouser limb",(-0.08,-0.82,-0.08),(0.08,0.0,0.08),"cloth",(0.17,0.17,0.18),0.022)
            box("Wrapped boot",(-0.09,-0.86,-0.13),(0.09,-0.73,0.1),"hide",(0.18,0.14,0.1),0.014)

    def human(part):
        shirt=(0.36,0.33,0.27)
        if part=="torso":
            blob("Heavy canvas shirt",(0,1.2,0),(0.25,0.33,0.17),"cloth",shirt,2)
            box("Front chest panel",(-0.18,1.06,-0.17),(0.18,1.34,-0.12),"cloth",(0.28,0.26,0.21),0.016)
            for x in (-0.13,0.13):
                box("Utility pocket",(x-0.065,1.12,-0.19),(x+0.065,1.23,-0.15),"hide",(0.28,0.23,0.16),0.012)
            for x in (-0.15,0.15):
                rod("Shoulder strap",(x,1.45,-0.1),(x*0.7,1.02,-0.17),0.025,0.025,"hide",(0.25,0.18,0.11),5)
        elif part=="head":
            blob("Survivor head",(0,1.7,0),(0.15,0.17,0.16),"hide",(0.72,0.55,0.43),2)
            for side in (-1.0,1.0):
                blob("Ear",(side*0.148,1.69,-0.005),(0.035,0.055,0.045),"hide",(0.67,0.49,0.37),1)
                blob("Eye",(side*0.06,1.73,-0.145),(0.018,0.024,0.014),"plain",(0.08,0.055,0.04),1)
            blob("Nose",(0,1.67,-0.16),(0.035,0.04,0.035),"hide",(0.55,0.37,0.29),1)
            blob("Stubble",(0,1.62,-0.13),(0.105,0.065,0.07),"hide",(0.25,0.18,0.12),1)
        elif part=="leg":
            rod("Canvas trouser leg",(0,-0.86,0),(0,0,0),0.065,0.105,"cloth",(0.2,0.2,0.22),6)
            box("Scuffed boot",(-0.085,-0.86,-0.14),(0.085,-0.72,0.07),"hide",(0.16,0.14,0.12),0.018)
            box("Knee reinforcement",(-0.073,-0.48,-0.08),(0.073,-0.34,-0.03),"hide",(0.27,0.22,0.15),0.01)
        elif part=="arm":
            rod("Canvas sleeve",(0,-0.66,0),(0,0,0),0.052,0.08,"cloth",shirt,6)
            blob("Bare hand",(0,-0.63,-0.02),(0.057,0.06,0.06),"hide",(0.72,0.55,0.43),1)
            box("Wrist wrap",(-0.06,-0.54,-0.055),(0.06,-0.48,0.055),"cloth",(0.31,0.28,0.22),0.006)
        else:
            blob("Overloaded field pack",(0,0.14,0.02),(0.18,0.15,0.14),"hide",(0.5,0.42,0.3),2)
            box("Pack flap",(-0.12,0.13,-0.13),(0.12,0.23,-0.08),"cloth",(0.4,0.33,0.24),0.014)
            for x in (-0.13,0.13):
                rod("Pack strap",(x,0.25,-0.08),(x*0.8,-0.01,-0.1),0.018,0.018,"hide",(0.24,0.17,0.1),5)
            rod("Bedroll on pack",(-0.15,0.23,0.0),(0.15,0.23,0.0),0.045,0.045,"cloth",(0.42,0.36,0.25),7)

    models=[]
    def collect(name, builder):
        before=set(scene.objects)
        builder()
        parts=[obj for obj in scene.objects if obj not in before and obj.type=="MESH"]
        if not parts: raise RuntimeError(f"{name} created no geometry")
        bpy.ops.object.select_all(action="DESELECT")
        for obj in parts:
            obj.select_set(True)
            bpy.context.view_layer.objects.active=obj
            bpy.ops.object.transform_apply(location=True,rotation=True,scale=True)
        if len(parts)>1:
            bpy.context.view_layer.objects.active=parts[0]
            bpy.ops.object.join()
            model=bpy.context.object
        else:
            model=parts[0]
        model.name=name
        model.data.name=name+"Mesh"
        models.append(model)
        bpy.ops.object.select_all(action="DESELECT")

    builders={"deer":make_deer,"rabbit":make_rabbit,"wolf":make_wolf,"bear":make_bear,"trader":make_trader,"scavenger":make_scavenger}
    for species in SPECIES:
        build=builders[species]
        collect(f"animal_{species}_body",lambda fn=build: fn("body"))
        collect(f"animal_{species}_limb",lambda fn=build: fn("limb"))
    for part in ("torso","head","leg","arm","bag"):
        collect(f"human_{part}",lambda p=part: human(p))

    columns,spacing=5,4.0
    rows=math.ceil(len(models)/columns)
    for index,obj in enumerate(models):
        obj.location=((index%columns-(columns-1)*0.5)*spacing,(index//columns-(rows-1)*0.5)*spacing,0)
        text=bpy.data.curves.new(obj.name+"Label",type="FONT")
        text.body=obj.name.replace("_"," ")
        text.size=0.17
        text.align_x="CENTER"
        label=bpy.data.objects.new(obj.name+" Label",text)
        stage.objects.link(label)
        label.location=(obj.location.x,obj.location.y-1.6,0.015)
        label.data.materials.append(material("plain",(0.88,0.85,0.77)))
    def aim(obj, point):
        obj.rotation_euler=(Vector(point)-obj.location).to_track_quat("-Z","Y").to_euler()
    bpy.ops.object.camera_add(location=(0,-16,23))
    camera=bpy.context.object
    for owner in list(camera.users_collection): owner.objects.unlink(camera)
    stage.objects.link(camera)
    camera.name="Actor catalog camera"
    camera.data.type="ORTHO"
    camera.data.ortho_scale=25.0
    aim(camera,(0,0,0))
    scene.camera=camera
    bpy.ops.mesh.primitive_plane_add(size=35,location=(0,0,-0.4))
    ground=bpy.context.object
    for owner in list(ground.users_collection): owner.objects.unlink(ground)
    stage.objects.link(ground)
    ground.name="Preview ground"
    ground.data.materials.append(material("plain",(0.06,0.07,0.07)))
    for name,location,power,size in (("Key",(-7,-8,13),1800,8),("Fill",(9,-2,9),1100,7),("Rim",(0,8,12),1500,7)):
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
    scene.render.resolution_x=1600
    scene.render.resolution_y=1600
    scene.render.resolution_percentage=100
    scene.render.image_settings.file_format="PNG"
    scene.render.filepath=PREVIEW_PATH
    scene.world.color=(0.07,0.08,0.08)
    scene.view_settings.view_transform="AgX"
    return models,scene


def export_obj(models):
    lines=["# CORROSION Blender-authored animated actor parts; generated by tools/models/actors.py"]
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
    scene.render.filepath="//../../target/actor_catalog_preview.png"
    bpy.ops.wm.save_as_mainfile(filepath=BLEND_PATH)
    scene.render.filepath=PREVIEW_PATH
    bpy.ops.render.render(write_still=True)
    return {"models":len(models),"vertices":vertices,"triangles":triangles,"blend":BLEND_PATH,"obj":OBJ_PATH,"preview":PREVIEW_PATH}


result=run()