"""Private Blender entry point used by the explicit forge_assets blender command."""
import sys
from pathlib import Path


def main():
    import bpy

    source, target, *selection = sys.argv[sys.argv.index("--") + 1:]
    if Path(target).exists():
        raise RuntimeError("Choose an unused export file")
    bpy.ops.wm.open_mainfile(filepath=source, load_ui=False, use_scripts=False)
    scene = bpy.context.scene
    if selection:
        body = scene.objects.get(selection[0])
        if body is None:
            raise RuntimeError(f"Unknown body object {selection[0]!r}")
        if any(obj != body and obj.name.casefold() == "body" for obj in scene.objects):
            raise RuntimeError("An unrelated body object already exists")
        body.name = "body"
    if not any(obj.name.casefold() == "body" for obj in scene.objects):
        raise RuntimeError("Name the hull body or pass --body OBJECT")
    for obj in scene.objects:
        if obj.type == "MESH" and (obj.find_armature() or obj.data.shape_keys):
            raise RuntimeError(f"Use rigid nodes instead of skin or shape keys on {obj.name}")
    result = bpy.ops.export_scene.gltf(
        filepath=target, check_existing=False, export_format="GLB", export_image_format="AUTO",
        use_active_scene=True, export_yup=True, export_animations=True, export_force_sampling=True,
        export_skins=False, export_morph=False, export_lights=False, export_cameras=False,
    )
    if "FINISHED" not in result:
        raise RuntimeError("GLB export failed")


if __name__ == "__main__":
    main()
