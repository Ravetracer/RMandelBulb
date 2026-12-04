# SPDX-License-Identifier: LGPL-2.1-or-later
"""Exports one asset from a model file into a plain intermediate form that the
`make_assets` example of rmb-core turns into an embedded asset (.rmba).

Run by tools/assets/convert.py through Blender in background mode:
    blender -b [file.blend] --python blender_export.py -- job.json

The job names the source file (.blend, .obj, .fbx), the objects to take (all meshes when
empty), images by material name ("*": all) when the node tree does not hold them, an action and the number of poses to sample from it (animals), and the output path.
Writes <out>.json (triangles in Blender's Z-up world space: positions, texture coordinates,
material per triangle; materials with their color image; poses) and the images the
materials use as PNG files next to it.
"""
import bpy, bmesh, json, os, re, sys

job = json.load(open(sys.argv[sys.argv.index("--") + 1]))
src = job["source"]
out = job["out"]
os.makedirs(os.path.dirname(out), exist_ok=True)

ext = os.path.splitext(src)[1].lower()
if ext == ".obj":
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.wm.obj_import(filepath=src)
elif ext == ".fbx":
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.fbx(filepath=src)

names = job.get("objects") or []
objs = [o for o in bpy.data.objects if o.type == "MESH" and (not names or o.name in names)]
if not objs:
    raise SystemExit("no mesh objects in " + src)

# Animation: the action on the objects' armatures.
action = job.get("action")
poses = max(1, int(job.get("poses", 1)))
scene = bpy.context.scene
arms = {m.object for o in objs for m in o.modifiers if m.type == "ARMATURE" and m.object}
frames = [scene.frame_current]
if action:
    act = bpy.data.actions[action]
    for a in arms:
        if a.animation_data is None:
            a.animation_data_create()
        a.animation_data.action = act
        # Blender 4.4+: an action may need its slot.
        if hasattr(a.animation_data, "action_slot") and act.slots:
            a.animation_data.action_slot = act.slots[0]
    f0, f1 = act.frame_range
    # Poses evenly over one cycle (the last frame repeats the first in a loop).
    frames = [f0 + (f1 - f0) * k / poses for k in range(poses)]
elif job.get("rest"):
    for a in arms:
        a.data.pose_position = "REST"

images = {}


def image_file(img):
    """The image's file: its own when it exists on disk, else (packed images) a PNG written
    next to the output. Returns the path ("" when there is none)."""
    if img is None:
        return ""
    if img.name in images:
        return images[img.name]
    path = ""
    if img.packed_file is None:
        fp = os.path.abspath(bpy.path.abspath(img.filepath))
        if img.filepath and os.path.exists(fp):
            path = fp
    else:
        path = os.path.join(os.path.dirname(out), f"{os.path.basename(out)}_{len(images)}.png")
        try:
            scene = bpy.context.scene
            scene.view_settings.view_transform = "Standard"
            scene.render.image_settings.file_format = "PNG"
            scene.render.image_settings.color_mode = "RGBA"
            img.save_render(path, scene=scene)
        except Exception as e:
            print("image failed", img.name, e)
            path = ""
    images[img.name] = path
    return path


def base_image(mat):
    """The image feeding the material's base color (and alpha), if any."""
    if mat is None or not mat.use_nodes:
        return None, None
    nodes = mat.node_tree.nodes
    bsdf = next((n for n in nodes if n.type == "BSDF_PRINCIPLED"), None)
    def upstream_image(sock):
        seen = set()
        stack = [l.from_node for l in sock.links] if sock else []
        while stack:
            n = stack.pop()
            if n in seen:
                continue
            seen.add(n)
            if n.type == "TEX_IMAGE" and n.image:
                return n.image
            for i in n.inputs:
                stack.extend(l.from_node for l in i.links)
        return None
    if bsdf and bsdf.inputs["Base Color"].links:
        return upstream_image(bsdf.inputs["Base Color"]), upstream_image(bsdf.inputs["Alpha"])
    # No linked base color: the first image that is no normal, roughness, specular or
    # occlusion map.
    other = re.compile(r"norm|nrm|_n\.|rough|rgh|spec|_ao|_s\.|_r\.|bump|height", re.I)
    img = next((n.image for n in nodes if n.type == "TEX_IMAGE" and n.image and not other.search(n.image.name)), None)
    return img, None


materials = []
mat_index = {}


def material(mat):
    key = mat.name if mat else ""
    if key in mat_index:
        return mat_index[key]
    color, alpha = base_image(mat)
    # The job may name the image (old files keep it outside the node tree).
    named = job.get("images", {})
    pick = named.get(key) or named.get("*")
    if pick:
        color = bpy.data.images[pick]
    col = [1.0, 1.0, 1.0]
    if mat is not None:
        if mat.use_nodes:
            bsdf = next((n for n in mat.node_tree.nodes if n.type == "BSDF_PRINCIPLED"), None)
            if bsdf and not bsdf.inputs["Base Color"].links:
                col = list(bsdf.inputs["Base Color"].default_value)[:3]
        else:
            col = list(mat.diffuse_color)[:3]
    materials.append({"name": key, "color": col, "image": image_file(color), "alpha_image": image_file(alpha) if alpha and alpha != color else ""})
    mat_index[key] = len(materials) - 1
    return mat_index[key]


def triangles(frame):
    scene.frame_set(int(frame), subframe=frame - int(frame))
    dg = bpy.context.evaluated_depsgraph_get()
    pos, uv, mats = [], [], []
    for o in objs:
        ev = o.evaluated_get(dg)
        me = ev.to_mesh()
        bm = bmesh.new()
        bm.from_mesh(me)
        bmesh.ops.triangulate(bm, faces=bm.faces[:])
        layer = bm.loops.layers.uv.active
        mw = o.matrix_world
        for f in bm.faces:
            for l in f.loops:
                p = mw @ l.vert.co
                pos += [p.x, p.y, p.z]
                uv += list(l[layer].uv) if layer else [0.0, 0.0]
            slot = o.material_slots[f.material_index].material if f.material_index < len(o.material_slots) else None
            mats.append(material(slot))
        bm.free()
        ev.to_mesh_clear()
    return pos, uv, mats


pos, uv, mats = triangles(frames[0])
pose_pos = [pos]
for f in frames[1:]:
    p, _, _ = triangles(f)
    if len(p) != len(pos):
        raise SystemExit("pose changes the triangle count")
    pose_pos.append(p)
json.dump({"materials": materials, "uv": uv, "material": mats, "poses": pose_pos}, open(out + ".json", "w"))
print("EXPORTED", out, len(mats), "triangles", len(pose_pos), "poses", len(materials), "materials")
