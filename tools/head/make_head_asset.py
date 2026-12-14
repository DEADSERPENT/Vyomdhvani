"""Prepare the listener head model for the app (run with Blender, headless).

    blender -b --python tools/head/make_head_asset.py -- <input.glb> <output.glb>

Input is Lee Perry-Smith's "Infinite" 3D head scan (CC BY 3.0, www.triplegangers.com), the model that
three.js ships in its examples. This script turns it into the asset the listening field draws:

* crops it to the head and neck (the scan is a bust with shoulders),
* scales it to real size (ear to ear about 15.5 cm),
* moves the origin to the middle of the ears, so y = 0 is ear level and x = 0 is the centre line,
* turns the face to the scene's front (-z in glTF / three.js),
* applies every transform and strips materials, normals and UVs: geometry only, a few hundred KB.

The listening field turns the mesh into contour lines and a point cloud at run time.
"""

import sys

import bpy
import bmesh
from mathutils import Matrix, Vector

EAR_TO_EAR_M = 0.155      # adult head width across the ears
CUT_BELOW_EAR_M = 0.15    # keep the neck down to this far below ear level (about 6 cm under the chin)


def main() -> None:
    src, dst = sys.argv[sys.argv.index("--") + 1 : sys.argv.index("--") + 3]
    bpy.ops.wm.read_factory_settings(use_empty=True)
    bpy.ops.import_scene.gltf(filepath=src)
    meshes = [o for o in bpy.data.objects if o.type == "MESH"]
    if len(meshes) != 1:
        raise SystemExit(f"expected one mesh, found {len(meshes)}")
    obj = meshes[0]
    for o in list(bpy.data.objects):
        if o is not obj:
            bpy.data.objects.remove(o)
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.transform_apply(location=True, rotation=True, scale=True)

    # Blender is Z-up; the scan's face looks toward -Y. Find the ears: the widest part of the head
    # above the shoulders.
    verts = [v.co.copy() for v in obj.data.vertices]
    head = [v for v in verts if v.z > -0.4]
    x_max = max(abs(v.x) for v in head)
    ears = [v for v in head if abs(v.x) > 0.85 * x_max and v.z < 2.5]
    ear_c = sum(ears, Vector()) / len(ears)
    centre_x = (max(v.x for v in head) + min(v.x for v in head)) / 2
    origin = Vector((centre_x, ear_c.y, ear_c.z))
    scale = EAR_TO_EAR_M / (2 * x_max)
    print(f"SCAN ear centre {tuple(round(c, 3) for c in ear_c)} x_max {x_max:.3f} -> scale {scale:.5f}")

    obj.data.transform(Matrix.Scale(scale, 4) @ Matrix.Translation(-origin))
    # Face toward +Y in Blender is -Z in glTF, which is the scene's front.
    obj.data.transform(Matrix.Rotation(3.141592653589793, 4, "Z"))

    # Crop below the neck.
    bm = bmesh.new()
    bm.from_mesh(obj.data)
    geom = bm.verts[:] + bm.edges[:] + bm.faces[:]
    bmesh.ops.bisect_plane(bm, geom=geom, plane_co=(0, 0, -CUT_BELOW_EAR_M), plane_no=(0, 0, 1), clear_inner=True)
    loose = [v for v in bm.verts if not v.link_faces]
    bmesh.ops.delete(bm, geom=loose, context="VERTS")
    bm.to_mesh(obj.data)
    bm.free()

    # Strip everything the app does not use.
    obj.data.materials.clear()
    while obj.data.uv_layers:
        obj.data.uv_layers.remove(obj.data.uv_layers[0])
    for a in list(obj.data.attributes):
        if a.name not in {"position", ".edge_verts", ".corner_vert", ".corner_edge"} and not a.name.startswith("."):
            try:
                obj.data.attributes.remove(a)
            except RuntimeError:
                pass
    obj.name = "head"
    obj.data.name = "head"

    vs = [v.co for v in obj.data.vertices]
    print(
        "RESULT verts", len(vs), "polys", len(obj.data.polygons),
        "x", round(min(v.x for v in vs), 4), round(max(v.x for v in vs), 4),
        "y", round(min(v.y for v in vs), 4), round(max(v.y for v in vs), 4),
        "z", round(min(v.z for v in vs), 4), round(max(v.z for v in vs), 4),
    )
    bpy.ops.export_scene.gltf(
        filepath=dst, export_format="GLB", use_selection=True, export_apply=True, export_materials="NONE",
        export_normals=False, export_texcoords=False, export_cameras=False, export_lights=False, export_yup=True,
    )
    print("EXPORTED", dst)


main()
