#!/usr/bin/env python3
"""Regression tests for USD geometry conversion."""

from __future__ import annotations

import json
import struct
import sys
import unittest
from collections import defaultdict
from pathlib import Path

from pxr import Gf, Sdf, Usd, UsdGeom, UsdPhysics, UsdShade

sys.path.insert(0, str(Path(__file__).resolve().parent))
import import_usd


TOOLS_DIR = Path(__file__).resolve().parent
FIXTURE = TOOLS_DIR / "fixtures" / "geometry_features.usda"
NO_PHYSICS_FIXTURE = TOOLS_DIR / "fixtures" / "no_physics_no_default.usda"


def read_container(path: Path) -> tuple[dict, bytes]:
    data = path.read_bytes()
    if data[:8] != import_usd.MAGIC:
        raise AssertionError("invalid test container magic")
    header_length = struct.unpack_from("<Q", data, 8)[0]
    header_end = 16 + header_length
    return json.loads(data[16:header_end]), data[header_end:]


def read_floats(payload: bytes, offset: int, count: int) -> tuple[float, ...]:
    return struct.unpack_from(f"<{count}f", payload, offset)


class GeometryImportTests(unittest.TestCase):
    def test_geometry_only_stage_without_default_prim_uses_synthetic_root(self) -> None:
        output = TOOLS_DIR / "no_physics_no_default.test.bevyusd"
        try:
            import_usd.compile_stage(NO_PHYSICS_FIXTURE, output)
            header, _ = read_container(output)
        finally:
            output.unlink(missing_ok=True)

        self.assertEqual(header["root_path"], "/__BevyUsdRoot")
        self.assertEqual(header["physics_summary"], {"rigid_bodies": 0, "colliders": 0, "joints": 0})
        self.assertEqual(header["validation_summary"]["mesh_parts"], 1)
        self.assertEqual(header["validation_summary"]["triangles"], 1)
        self.assertEqual(header["mesh_parts"][0]["owner_path"], "/VisualRoot/Triangle")
        self.assertEqual(header["mesh_parts"][0]["parent_path"], "/VisualRoot")
        self.assertTrue(
            any("no defaultPrim" in diagnostic for diagnostic in header["diagnostics"])
        )

    def test_non_direct_output_extension_is_rejected(self) -> None:
        with self.assertRaisesRegex(ValueError, "must use the .bevyusd extension"):
            import_usd.compile_stage(FIXTURE, TOOLS_DIR / "unsupported.glb")

    def test_static_meshes_are_kept_when_the_stage_also_has_rigid_bodies(self) -> None:
        stage = Usd.Stage.CreateInMemory()
        root = UsdGeom.Xform.Define(stage, "/Root")
        stage.SetDefaultPrim(root.GetPrim())
        body = UsdGeom.Xform.Define(stage, "/Root/Body")
        UsdPhysics.RigidBodyAPI.Apply(body.GetPrim())
        body_mesh = UsdGeom.Mesh.Define(stage, "/Root/Body/visuals/BodyMesh")
        static_mesh = UsdGeom.Mesh.Define(stage, "/Root/StaticMesh")
        for mesh in (body_mesh, static_mesh):
            mesh.CreatePointsAttr(
                [Gf.Vec3f(0.0, 0.0, 0.0), Gf.Vec3f(1.0, 0.0, 0.0), Gf.Vec3f(0.0, 1.0, 0.0)]
            )
            mesh.CreateFaceVertexCountsAttr([3])
            mesh.CreateFaceVertexIndicesAttr([0, 1, 2])

        body_prims, _ = import_usd.extract_rigid_bodies(root.GetPrim())
        parts = import_usd.extract_mesh_parts(
            root.GetPrim(),
            "/Root",
            body_prims,
            bytearray(),
            [],
            defaultdict(int),
        )

        self.assertEqual(len(parts), 2)
        owners = {part["path"]: part["owner_path"] for part in parts}
        self.assertEqual(owners["/Root/Body/visuals/BodyMesh#part0"], "/Root/Body")
        self.assertEqual(owners["/Root/StaticMesh#part0"], "/Root/StaticMesh")

    def test_concave_polygon_uses_ear_clipping(self) -> None:
        points = [
            Gf.Vec3f(0, 0, 0),
            Gf.Vec3f(2, 0, 0),
            Gf.Vec3f(2, 2, 0),
            Gf.Vec3f(1, 1, 0),
            Gf.Vec3f(0, 2, 0),
        ]
        triangles, valid = import_usd.triangulate_polygon(points)

        self.assertTrue(valid)
        self.assertEqual(len(triangles), 3)
        self.assertNotEqual(triangles, [(0, 1, 2), (0, 2, 3), (0, 3, 4)])

    def test_geometry_fixture_covers_indexing_subsets_and_scales(self) -> None:
        output = TOOLS_DIR / "geometry_features.test.bevyusd"
        try:
            import_usd.compile_stage(FIXTURE, output)
            header, payload = read_container(output)
        finally:
            output.unlink(missing_ok=True)

        self.assertEqual(header["version"], 4)
        self.assertEqual(len(header["mesh_parts"]), 3)
        self.assertEqual(header["geometry_summary"]["indexed_uv_primvars"], 1)
        self.assertEqual(header["geometry_summary"]["indexed_normal_primvars"], 1)
        self.assertEqual(header["geometry_summary"]["material_subsets"], 1)
        self.assertEqual(header["geometry_summary"]["winding_corrections"], 2)
        self.assertEqual(header["geometry_summary"]["meshes_with_generated_normals"], 1)
        self.assertEqual(header["geometry_summary"]["triangles"], 5)
        self.assertEqual(header["validation_summary"]["nodes"], 5)
        self.assertEqual(header["validation_summary"]["mesh_parts"], 3)
        self.assertEqual(header["validation_summary"]["vertices"], 11)
        self.assertEqual(header["validation_summary"]["triangles"], 5)

        body = next(node for node in header["nodes"] if node["path"] == "/Root/Body")
        self.assertEqual(body["transform"]["scale"], [2.0, 0.5, 1.0])

        subset = next(part for part in header["mesh_parts"] if part["subset_path"])
        self.assertEqual(subset["subset_path"], "/Root/Body/visuals/Concave/AccentFaces")
        self.assertEqual(subset["material_path"], "/Root/AccentMaterial")
        self.assertEqual(subset["index_count"], 9)
        self.assertLess(subset["vertex_count"], subset["index_count"])

        positions = read_floats(payload, subset["positions_offset"], subset["vertex_count"] * 3)
        normals = read_floats(payload, subset["normals_offset"], subset["vertex_count"] * 3)
        self.assertEqual(tuple(round(value, 5) for value in positions[:9]), (2.0, 0.0, 0.0, 1.0, 0.0, -1.0, 2.0, 0.0, -2.0))
        self.assertEqual(tuple(round(value, 5) for value in normals[:3]), (0.0, 1.0, 0.0))

        generated = next(
            part for part in header["mesh_parts"] if "GeneratedNormals" in part["path"]
        )
        generated_normals = read_floats(
            payload, generated["normals_offset"], generated["vertex_count"] * 3
        )
        self.assertEqual(
            tuple(round(value, 5) for value in generated_normals[:3]),
            (0.0, -1.0, 0.0),
        )

    def test_joint_rest_transform_supports_sibling_bodies(self) -> None:
        stage = Usd.Stage.CreateInMemory()
        UsdGeom.Xform.Define(stage, "/Root")
        body0 = UsdGeom.Xform.Define(stage, "/Root/Body0")
        body1 = UsdGeom.Xform.Define(stage, "/Root/Body1")
        body0.AddTranslateOp().Set(Gf.Vec3d(10.0, 0.0, 0.0))
        body1.AddTranslateOp().Set(Gf.Vec3d(10.0, 2.0, 0.0))

        joint = UsdPhysics.RevoluteJoint.Define(stage, "/Root/Joint")
        joint.CreateBody0Rel().SetTargets([body0.GetPath()])
        joint.CreateBody1Rel().SetTargets([body1.GetPath()])
        joint.CreateLocalPos0Attr().Set(Gf.Vec3f(0.0, 1.0, 0.0))
        joint.CreateLocalPos1Attr().Set(Gf.Vec3f(0.0, -1.0, 0.0))

        imported = import_usd.extract_joints(stage)

        self.assertEqual(len(imported), 1)
        self.assertEqual(
            [round(value, 6) for value in imported[0]["rest_child_transform"]["translation"]],
            [0.0, 0.0, -2.0],
        )

    def test_missing_texture_reports_property_source_path(self) -> None:
        stage = Usd.Stage.CreateInMemory()
        shader = UsdShade.Shader.Define(stage, "/Root/Looks/Texture")
        shader.CreateInput("file", Sdf.ValueTypeNames.Asset).Set(
            Sdf.AssetPath("textures/missing_base_color.png")
        )
        diagnostics: list[str] = []

        dependencies = import_usd.extract_asset_dependencies(stage, diagnostics)

        self.assertEqual(len(dependencies), 1)
        self.assertEqual(dependencies[0]["kind"], "texture")
        self.assertFalse(dependencies[0]["exists"])
        self.assertTrue(
            any(
                message.startswith("WARNING [/Root/Looks/Texture.inputs:file]")
                and "missing texture" in message
                for message in diagnostics
            )
        )

    def test_unsupported_content_reports_prim_source_path(self) -> None:
        stage = Usd.Stage.CreateInMemory()
        UsdGeom.Camera.Define(stage, "/Root/RenderCamera")
        diagnostics: list[str] = []

        import_usd.append_unsupported_content_diagnostics(stage, diagnostics)

        self.assertTrue(
            any(
                message.startswith("UNSUPPORTED [/Root/RenderCamera]")
                and "USD cameras" in message
                for message in diagnostics
            )
        )

if __name__ == "__main__":
    unittest.main()
