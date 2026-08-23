#!/usr/bin/env python3
"""Compile a composed OpenUSD stage into the small Bevy USD container."""

from __future__ import annotations

import argparse
import json
import math
import struct
import sys
from collections import defaultdict
from pathlib import Path
from typing import Any, Iterable

try:
    from pxr import Gf, Sdf, Usd, UsdGeom, UsdPhysics, UsdShade
except ImportError as error:
    raise SystemExit(
        "OpenUSD Python bindings were not found. Add OpenUSD/lib/python to PYTHONPATH."
    ) from error


MAGIC = b"BEVYUSD1"
CONTAINER_VERSION = 4
AXIS_ROTATION = Gf.Rotation(Gf.Vec3d(1.0, 0.0, 0.0), -90.0).GetQuat()
TEXTURE_EXTENSIONS = {
    ".bmp",
    ".dds",
    ".exr",
    ".hdr",
    ".jpeg",
    ".jpg",
    ".ktx2",
    ".png",
    ".tga",
    ".tif",
    ".tiff",
    ".webp",
}
UNSUPPORTED_PRIM_TYPES = {
    "BasisCurves": "curve rendering",
    "BlendShape": "blend shapes",
    "Camera": "USD cameras",
    "DistantLight": "USD lights",
    "DiskLight": "USD lights",
    "DomeLight": "USD lights",
    "GeometryLight": "USD lights",
    "HermiteCurves": "curve rendering",
    "NurbsCurves": "curve rendering",
    "NurbsPatch": "NURBS patches",
    "PhysicsDistanceJoint": "distance joints",
    "PhysicsPrismaticJoint": "prismatic joints",
    "PhysicsSphericalJoint": "spherical joints",
    "PointInstancer": "point instancing",
    "Points": "point rendering",
    "RectLight": "USD lights",
    "Skeleton": "skeleton animation",
    "SkelAnimation": "skeleton animation",
    "SkelRoot": "skeleton animation",
    "SphereLight": "USD lights",
}


def as_float_list(value: Any, length: int, default: Iterable[float]) -> list[float]:
    if value is None:
        return list(default)
    result = [float(value[index]) for index in range(min(len(value), length))]
    result.extend(list(default)[len(result) : length])
    return result


def convert_vector(value: Any) -> list[float]:
    return [float(value[0]), float(value[2]), -float(value[1])]


def convert_quaternion(value: Any) -> list[float]:
    if value is None:
        return [0.0, 0.0, 0.0, 1.0]
    quaternion = Gf.Quatd(
        float(value.GetReal()),
        Gf.Vec3d(*[float(component) for component in value.GetImaginary()]),
    )
    converted = AXIS_ROTATION * quaternion * AXIS_ROTATION.GetInverse()
    imaginary = converted.GetImaginary()
    return [
        float(imaginary[0]),
        float(imaginary[1]),
        float(imaginary[2]),
        float(converted.GetReal()),
    ]


def transform_from_matrix(matrix: Gf.Matrix4d) -> dict[str, list[float]]:
    decomposed = Gf.Transform(matrix)
    scale = decomposed.GetScale()
    return {
        "translation": convert_vector(decomposed.GetTranslation()),
        "rotation": convert_quaternion(decomposed.GetRotation().GetQuat()),
        "scale": [float(scale[0]), float(scale[2]), float(scale[1])],
    }


def identity_transform() -> dict[str, list[float]]:
    return {
        "translation": [0.0, 0.0, 0.0],
        "rotation": [0.0, 0.0, 0.0, 1.0],
        "scale": [1.0, 1.0, 1.0],
    }


def get_attribute(prim: Usd.Prim, name: str, default: Any = None) -> Any:
    attribute = prim.GetAttribute(name)
    if not attribute:
        return default
    value = attribute.Get()
    return default if value is None else value


def relationship_target(prim: Usd.Prim, name: str) -> str:
    relationship = prim.GetRelationship(name)
    if not relationship:
        return ""
    targets = relationship.GetTargets()
    return str(targets[0]) if targets else ""


def find_shader(material_prim: Usd.Prim) -> UsdShade.Shader | None:
    for child in Usd.PrimRange(material_prim):
        if child.GetTypeName() == "Shader":
            return UsdShade.Shader(child)
    return None


def read_shader_input(shader: UsdShade.Shader | None, name: str, default: Any) -> Any:
    if not shader:
        return default
    shader_input = shader.GetInput(name)
    if not shader_input:
        return default
    value = shader_input.Get()
    return default if value is None else value


def classify_asset_dependency(property_path: str, authored_path: str) -> str:
    suffix = Path(authored_path).suffix.lower()
    lowered = property_path.lower()
    if suffix in TEXTURE_EXTENSIONS or lowered.endswith(":file"):
        return "texture"
    if "sourceasset" in lowered:
        return "shader_source"
    return "asset"


def resolve_asset_dependency(attribute: Usd.Attribute, value: Sdf.AssetPath) -> str:
    if value.resolvedPath:
        return str(Path(value.resolvedPath).resolve())
    authored_path = value.path
    if not authored_path:
        return ""
    authored = Path(authored_path)
    if authored.is_absolute():
        return str(authored.resolve())
    for property_spec in attribute.GetPropertyStack():
        layer = property_spec.layer
        if layer and layer.realPath:
            return str((Path(layer.realPath).parent / authored).resolve())
    return ""


def extract_asset_dependencies(
    stage: Usd.Stage, diagnostics: list[str]
) -> list[dict[str, Any]]:
    dependencies = []
    for prim in stage.Traverse():
        for attribute in prim.GetAttributes():
            value = attribute.Get()
            if isinstance(value, Sdf.AssetPath):
                values = [value]
            else:
                try:
                    values = list(value) if value is not None else []
                except TypeError:
                    values = []
            for asset in values:
                if not isinstance(asset, Sdf.AssetPath) or not asset.path:
                    continue
                property_path = str(attribute.GetPath())
                resolved_path = resolve_asset_dependency(attribute, asset)
                exists = bool(resolved_path and Path(resolved_path).is_file())
                kind = classify_asset_dependency(property_path, asset.path)
                dependencies.append(
                    {
                        "property_path": property_path,
                        "authored_path": asset.path,
                        "resolved_path": resolved_path,
                        "kind": kind,
                        "exists": exists,
                    }
                )
                if kind == "texture" and not exists:
                    resolved_label = resolved_path or "unresolved"
                    diagnostics.append(
                        f"WARNING [{property_path}]: missing texture '{asset.path}' "
                        f"(resolved: {resolved_label})."
                    )
                elif kind == "texture":
                    diagnostics.append(
                        f"UNSUPPORTED [{property_path}]: texture '{asset.path}' exists but "
                        "texture sampling graphs are not imported yet."
                    )
                elif kind == "shader_source":
                    diagnostics.append(
                        f"UNSUPPORTED [{property_path}]: shader source '{asset.path}' cannot "
                        "be executed by Bevy; known PBR constants are used instead."
                    )
                elif not exists:
                    diagnostics.append(
                        f"WARNING [{property_path}]: missing asset '{asset.path}' "
                        f"(resolved: {resolved_path or 'unresolved'})."
                    )
    return dependencies


def append_unsupported_content_diagnostics(
    stage: Usd.Stage, diagnostics: list[str]
) -> None:
    for prim in stage.Traverse():
        path = str(prim.GetPath())
        type_name = prim.GetTypeName()
        if type_name in UNSUPPORTED_PRIM_TYPES:
            diagnostics.append(
                f"UNSUPPORTED [{path}]: {UNSUPPORTED_PRIM_TYPES[type_name]} "
                f"(USD type {type_name})."
            )
        physx_schemas = [
            schema for schema in prim.GetAppliedSchemas() if "Physx" in schema
        ]
        if physx_schemas:
            diagnostics.append(
                f"UNSUPPORTED [{path}]: vendor schemas {', '.join(physx_schemas)}; "
                "standard UsdPhysics data is preserved where available."
            )


def extract_materials(stage: Usd.Stage) -> list[dict[str, Any]]:
    materials = []
    for prim in stage.Traverse():
        if prim.GetTypeName() != "Material":
            continue
        shader = find_shader(prim)
        diffuse = read_shader_input(shader, "diffuse_color_constant", Gf.Vec3f(0.8))
        opacity_enabled = bool(read_shader_input(shader, "enable_opacity", False))
        opacity = float(read_shader_input(shader, "opacity_constant", 1.0)) if opacity_enabled else 1.0
        emission_enabled = bool(read_shader_input(shader, "enable_emission", False))
        emission_color = read_shader_input(shader, "emissive_color", Gf.Vec3f(0.0))
        emission_intensity = float(read_shader_input(shader, "emissive_intensity", 0.0))
        display_name = prim.GetDisplayName() or prim.GetName()
        materials.append(
            {
                "path": str(prim.GetPath()),
                "name": display_name,
                "base_color": [float(diffuse[0]), float(diffuse[1]), float(diffuse[2]), opacity],
                "roughness": float(read_shader_input(shader, "reflection_roughness_constant", 0.5)),
                "metallic": float(read_shader_input(shader, "metallic_constant", 0.0)),
                "reflectance": float(read_shader_input(shader, "specular_level", 0.5)),
                "emissive": [
                    float(emission_color[0]) * emission_intensity if emission_enabled else 0.0,
                    float(emission_color[1]) * emission_intensity if emission_enabled else 0.0,
                    float(emission_color[2]) * emission_intensity if emission_enabled else 0.0,
                ],
                "alpha_blend": opacity < 0.999,
            }
        )
    return materials


def xform_nodes(
    root: Usd.Prim, synthetic_root_path: str | None = None
) -> list[dict[str, Any]]:
    nodes = []
    root_path = str(root.GetPath())
    if synthetic_root_path is not None:
        nodes.append(
            {
                "path": synthetic_root_path,
                "parent_path": None,
                "name": "USD Scene",
                "transform": transform_from_matrix(Gf.Matrix4d(1.0)),
            }
        )
    for prim in Usd.PrimRange(root, Usd.TraverseInstanceProxies()):
        if not prim.IsA(UsdGeom.Xformable):
            continue
        path = str(prim.GetPath())
        parent = prim.GetParent()
        while parent and not parent.IsA(UsdGeom.Xformable):
            parent = parent.GetParent()
        parent_path = str(parent.GetPath()) if path != root_path and parent else None
        if synthetic_root_path is not None and parent_path is None:
            parent_path = synthetic_root_path
        local_result = UsdGeom.Xformable(prim).GetLocalTransformation()
        matrix = local_result[0] if isinstance(local_result, tuple) else local_result
        nodes.append(
            {
                "path": path,
                "parent_path": parent_path,
                "name": prim.GetDisplayName() or prim.GetName(),
                "transform": transform_from_matrix(matrix),
            }
        )
    return nodes


def interpolation_value(
    values: Any,
    interpolation: str,
    point_index: int,
    face_index: int,
    corner_index: int,
    fallback: Any,
) -> Any:
    if not values:
        return fallback
    value_index = corner_index
    if interpolation == "constant":
        value_index = 0
    elif interpolation == "uniform":
        value_index = face_index
    elif interpolation in ("vertex", "varying"):
        value_index = point_index
    if value_index < 0 or value_index >= len(values):
        return fallback
    return values[value_index]


def material_for_faces(
    mesh_prim: Usd.Prim,
    face_count: int,
    diagnostics: list[str],
) -> list[tuple[str, str]]:
    bound_material, _ = UsdShade.MaterialBindingAPI(mesh_prim).ComputeBoundMaterial()
    default_path = str(bound_material.GetPath()) if bound_material else ""
    result = [(default_path, "")] * face_count
    assigned_faces: set[int] = set()
    binding_api = UsdShade.MaterialBindingAPI(mesh_prim)
    for subset in binding_api.GetMaterialBindSubsets():
        element_type = str(subset.GetElementTypeAttr().Get() or "face")
        if element_type != "face":
            diagnostics.append(
                f"Ignored non-face material subset {subset.GetPath()} ({element_type})."
            )
            continue
        material, _ = UsdShade.MaterialBindingAPI(subset.GetPrim()).ComputeBoundMaterial()
        material_path = str(material.GetPath()) if material else default_path
        for face_index in subset.GetIndicesAttr().Get() or []:
            face_index = int(face_index)
            if not 0 <= face_index < face_count:
                diagnostics.append(
                    f"Ignored out-of-range face {face_index} in material subset {subset.GetPath()}."
                )
            elif face_index in assigned_faces:
                diagnostics.append(
                    f"Ignored overlapping face {face_index} in material subset {subset.GetPath()}."
                )
            else:
                result[face_index] = (material_path, str(subset.GetPath()))
                assigned_faces.add(face_index)
    return result


def append_floats(payload: bytearray, values: Iterable[float]) -> int:
    offset = len(payload)
    values_list = list(values)
    if values_list:
        payload.extend(struct.pack(f"<{len(values_list)}f", *values_list))
    return offset


def append_uint32(payload: bytearray, values: Iterable[int]) -> int:
    offset = len(payload)
    values_list = list(values)
    if values_list:
        payload.extend(struct.pack(f"<{len(values_list)}I", *values_list))
    return offset


def polygon_signed_area(points: list[Any], dropped_axis: int) -> float:
    axes = [axis for axis in range(3) if axis != dropped_axis]
    return 0.5 * sum(
        float(points[index][axes[0]]) * float(points[(index + 1) % len(points)][axes[1]])
        - float(points[(index + 1) % len(points)][axes[0]]) * float(points[index][axes[1]])
        for index in range(len(points))
    )


def point_in_triangle_2d(point: Any, a: Any, b: Any, c: Any, axes: list[int]) -> bool:
    def edge(start: Any, end: Any, sample: Any) -> float:
        return (
            (float(end[axes[0]]) - float(start[axes[0]]))
            * (float(sample[axes[1]]) - float(start[axes[1]]))
            - (float(end[axes[1]]) - float(start[axes[1]]))
            * (float(sample[axes[0]]) - float(start[axes[0]]))
        )

    values = (edge(a, b, point), edge(b, c, point), edge(c, a, point))
    epsilon = 1.0e-10
    return not (min(values) < -epsilon and max(values) > epsilon)


def triangulate_polygon(points: list[Any]) -> tuple[list[tuple[int, int, int]], bool]:
    """Triangulate a simple polygon while preserving its authored winding."""
    if len(points) < 3:
        return [], True
    if len(points) == 3:
        return [(0, 1, 2)], True

    newell = Gf.Vec3d(0.0)
    for index, point in enumerate(points):
        following = points[(index + 1) % len(points)]
        newell[0] += (point[1] - following[1]) * (point[2] + following[2])
        newell[1] += (point[2] - following[2]) * (point[0] + following[0])
        newell[2] += (point[0] - following[0]) * (point[1] + following[1])
    dropped_axis = max(range(3), key=lambda axis: abs(float(newell[axis])))
    signed_area = polygon_signed_area(points, dropped_axis)
    if abs(signed_area) <= 1.0e-12:
        return [(0, index, index + 1) for index in range(1, len(points) - 1)], False

    axes = [axis for axis in range(3) if axis != dropped_axis]
    winding_sign = 1.0 if signed_area > 0.0 else -1.0
    remaining = list(range(len(points)))
    triangles: list[tuple[int, int, int]] = []
    while len(remaining) > 3:
        ear_found = False
        for position, current in enumerate(remaining):
            previous = remaining[position - 1]
            following = remaining[(position + 1) % len(remaining)]
            a, b, c = points[previous], points[current], points[following]
            cross = (
                (float(b[axes[0]]) - float(a[axes[0]]))
                * (float(c[axes[1]]) - float(b[axes[1]]))
                - (float(b[axes[1]]) - float(a[axes[1]]))
                * (float(c[axes[0]]) - float(b[axes[0]]))
            )
            if cross * winding_sign <= 1.0e-12:
                continue
            if any(
                point_in_triangle_2d(points[candidate], a, b, c, axes)
                for candidate in remaining
                if candidate not in (previous, current, following)
            ):
                continue
            triangles.append((previous, current, following))
            del remaining[position]
            ear_found = True
            break
        if not ear_found:
            return [(0, index, index + 1) for index in range(1, len(points) - 1)], False
    triangles.append(tuple(remaining))
    return triangles, True


def mesh_normals(
    mesh: UsdGeom.Mesh,
    diagnostics: list[str],
) -> tuple[Any, str, bool]:
    normals = mesh.GetNormalsAttr().Get() or []
    if normals:
        return normals, str(mesh.GetNormalsInterpolation()), False
    normal_primvar = UsdGeom.PrimvarsAPI(mesh.GetPrim()).GetPrimvar("normals")
    if normal_primvar and normal_primvar.HasValue():
        flattened = flattened_primvar(
            normal_primvar, mesh.GetPath(), "normals", diagnostics
        )
        return flattened or [], str(normal_primvar.GetInterpolation()), normal_primvar.IsIndexed()
    return [], "faceVarying", False


def flattened_primvar(
    primvar: UsdGeom.Primvar,
    prim_path: Any,
    name: str,
    diagnostics: list[str],
) -> Any:
    if not primvar or not primvar.HasValue():
        return []
    try:
        return primvar.ComputeFlattened() or []
    except Exception as error:
        diagnostics.append(f"Could not flatten primvar {name} on {prim_path}: {error}")
        return []


def extract_mesh_parts(
    geometry_root: Usd.Prim,
    scene_root_path: str,
    body_prims: list[Usd.Prim],
    payload: bytearray,
    diagnostics: list[str],
    geometry_summary: dict[str, int],
) -> list[dict[str, Any]]:
    xform_cache = UsdGeom.XformCache(Usd.TimeCode.Default())
    mesh_parts = []
    geometry_roots = [*body_prims, geometry_root] if body_prims else [geometry_root]
    rigid_body_paths = {str(prim.GetPath()) for prim in body_prims}
    visited_mesh_paths: set[str] = set()
    for body_prim in geometry_roots:
        visual_root = body_prim.GetChild("visuals")
        if not visual_root:
            visual_root = body_prim
        for prim in Usd.PrimRange(visual_root, Usd.TraverseInstanceProxies()):
            if prim.GetTypeName() != "Mesh":
                continue
            mesh_path = str(prim.GetPath())
            if mesh_path in visited_mesh_paths:
                continue
            if body_prim == geometry_root and rigid_body_paths:
                ancestor = prim.GetParent()
                belongs_to_rigid_body = False
                while ancestor:
                    if str(ancestor.GetPath()) in rigid_body_paths:
                        belongs_to_rigid_body = True
                        break
                    ancestor = ancestor.GetParent()
                if belongs_to_rigid_body:
                    # Body-owned render meshes were handled through their visuals scope.
                    # Other meshes below a body are commonly collision-only geometry.
                    continue
            visited_mesh_paths.add(mesh_path)
            mesh = UsdGeom.Mesh(prim)
            points = mesh.GetPointsAttr().Get() or []
            face_counts = mesh.GetFaceVertexCountsAttr().Get() or []
            face_indices = mesh.GetFaceVertexIndicesAttr().Get() or []
            topology_valid, topology_reason = UsdGeom.Mesh.ValidateTopology(
                face_indices, face_counts, len(points)
            )
            if not topology_valid:
                diagnostics.append(f"Skipped invalid mesh {prim.GetPath()}: {topology_reason}")
                continue
            geometry_summary["meshes"] += 1
            geometry_summary["source_faces"] += len(face_counts)
            normals, normal_interpolation, normals_indexed = mesh_normals(mesh, diagnostics)
            if not normals:
                geometry_summary["meshes_with_generated_normals"] += 1
            uv_primvar = UsdGeom.PrimvarsAPI(prim).GetPrimvar("st")
            uvs = flattened_primvar(uv_primvar, prim.GetPath(), "st", diagnostics)
            uv_interpolation = str(uv_primvar.GetInterpolation()) if uv_primvar else "constant"
            if uv_primvar and uv_primvar.IsIndexed():
                geometry_summary["indexed_uv_primvars"] += 1
            if normals_indexed:
                geometry_summary["indexed_normal_primvars"] += 1
            face_materials = material_for_faces(prim, len(face_counts), diagnostics)
            geometry_summary["material_subsets"] += len(
                {subset_path for _, subset_path in face_materials if subset_path}
            )
            groups: dict[tuple[str, str], dict[str, Any]] = defaultdict(
                lambda: {
                    "positions": [],
                    "normals": [],
                    "uvs": [],
                    "indices": [],
                    "vertex_lookup": {},
                }
            )
            hole_faces = {int(index) for index in (mesh.GetHoleIndicesAttr().Get() or [])}
            orientation_left_handed = (
                str(mesh.GetOrientationAttr().Get() or "rightHanded") == "leftHanded"
            )
            world_negative = xform_cache.GetLocalToWorldTransform(prim).GetDeterminant3() < 0.0
            reverse_winding = orientation_left_handed != world_negative
            if reverse_winding:
                geometry_summary["winding_corrections"] += 1
            cursor = 0
            for face_index, corner_count in enumerate(face_counts):
                count = int(corner_count)
                corners = list(range(cursor, cursor + count))
                cursor += count
                if count < 3 or face_index in hole_faces:
                    if face_index in hole_faces:
                        geometry_summary["hole_faces_skipped"] += 1
                    continue
                face_points = [points[int(face_indices[corner])] for corner in corners]
                triangles, triangulation_valid = triangulate_polygon(face_points)
                if not triangulation_valid:
                    geometry_summary["fan_fallback_faces"] += 1
                    diagnostics.append(
                        f"Used fan fallback for degenerate or non-simple polygon on {prim.GetPath()} face {face_index}."
                    )
                for triangle in triangles:
                    original_corners = [corners[index] for index in triangle]
                    original_points = [points[int(face_indices[corner])] for corner in original_corners]
                    edge_a = original_points[1] - original_points[0]
                    edge_b = original_points[2] - original_points[0]
                    fallback_normal = Gf.Cross(edge_a, edge_b).GetNormalized()
                    if orientation_left_handed:
                        fallback_normal = -fallback_normal
                    triangle_corners = original_corners
                    if reverse_winding:
                        triangle_corners = [original_corners[0], original_corners[2], original_corners[1]]
                    triangle_points = [points[int(face_indices[corner])] for corner in triangle_corners]
                    group = groups[face_materials[face_index]]
                    for corner, point in zip(triangle_corners, triangle_points):
                        point_index = int(face_indices[corner])
                        normal = interpolation_value(
                            normals,
                            normal_interpolation,
                            point_index,
                            face_index,
                            corner,
                            fallback_normal,
                        )
                        uv = interpolation_value(
                            uvs,
                            uv_interpolation,
                            point_index,
                            face_index,
                            corner,
                            Gf.Vec2f(0.0),
                        )
                        converted_position = convert_vector(point)
                        converted_normal = convert_vector(normal)
                        converted_uv = [float(uv[0]), float(uv[1])]
                        vertex_key = tuple(converted_position + converted_normal + converted_uv)
                        vertex_index = group["vertex_lookup"].get(vertex_key)
                        if vertex_index is None:
                            vertex_index = len(group["positions"]) // 3
                            group["vertex_lookup"][vertex_key] = vertex_index
                            group["positions"].extend(converted_position)
                            group["normals"].extend(converted_normal)
                            group["uvs"].extend(converted_uv)
                        group["indices"].append(vertex_index)
                    geometry_summary["triangles"] += 1

            local_result = UsdGeom.Xformable(prim).GetLocalTransformation()
            local_matrix = local_result[0] if isinstance(local_result, tuple) else local_result
            local_scale = transform_from_matrix(local_matrix)["scale"]
            if max(abs(value) for value in local_scale) - min(
                abs(value) for value in local_scale
            ) > 1.0e-6:
                geometry_summary["non_uniform_mesh_transforms"] += 1
            parent_prim = prim.GetParent()
            while parent_prim and not parent_prim.IsA(UsdGeom.Xformable):
                parent_prim = parent_prim.GetParent()
            parent_path = str(parent_prim.GetPath()) if parent_prim else scene_root_path
            owner_path = (
                str(body_prim.GetPath())
                if str(body_prim.GetPath()) in rigid_body_paths
                else mesh_path
            )
            for group_index, ((material_path, subset_path), group) in enumerate(groups.items()):
                vertex_count = len(group["positions"]) // 3
                geometry_summary["unique_vertices"] += vertex_count
                geometry_summary["indices"] += len(group["indices"])
                mesh_parts.append(
                    {
                        "path": f"{prim.GetPath()}#part{group_index}",
                        "owner_path": owner_path,
                        "parent_path": parent_path,
                        "material_path": material_path,
                        "subset_path": subset_path,
                        "transform": transform_from_matrix(local_matrix),
                        "vertex_count": vertex_count,
                        "index_count": len(group["indices"]),
                        "positions_offset": append_floats(payload, group["positions"]),
                        "normals_offset": append_floats(payload, group["normals"]),
                        "uvs_offset": append_floats(payload, group["uvs"]),
                        "indices_offset": append_uint32(payload, group["indices"]),
                    }
                )
    return mesh_parts


def extract_rigid_bodies(root: Usd.Prim) -> tuple[list[Usd.Prim], list[dict[str, Any]]]:
    body_prims = []
    bodies = []
    for prim in Usd.PrimRange(root):
        if not prim.HasAPI(UsdPhysics.RigidBodyAPI):
            continue
        body_prims.append(prim)
        mass = float(get_attribute(prim, "physics:mass", 1.0))
        center = get_attribute(prim, "physics:centerOfMass", Gf.Vec3f(0.0))
        inertia = get_attribute(prim, "physics:diagonalInertia", Gf.Vec3f(1.0))
        principal_axes = get_attribute(prim, "physics:principalAxes", Gf.Quatf(1.0))
        bodies.append(
            {
                "path": str(prim.GetPath()),
                "dynamic": bool(get_attribute(prim, "physics:rigidBodyEnabled", True)),
                "kinematic": bool(get_attribute(prim, "physics:kinematicEnabled", False)),
                "mass": mass,
                "center_of_mass": convert_vector(center),
                "diagonal_inertia": [float(inertia[0]), float(inertia[2]), float(inertia[1])],
                "principal_axes": convert_quaternion(principal_axes),
            }
        )
    return body_prims, bodies


def collider_shape(prim: Usd.Prim) -> tuple[str, list[float], Gf.Quatd] | None:
    type_name = prim.GetTypeName()
    if type_name == "Cube":
        size = float(UsdGeom.Cube(prim).GetSizeAttr().Get() or 2.0)
        return "cuboid", [size, size, size], Gf.Quatd(1.0)
    if type_name == "Sphere":
        radius = float(UsdGeom.Sphere(prim).GetRadiusAttr().Get() or 1.0)
        return "sphere", [radius, 0.0, 0.0], Gf.Quatd(1.0)
    if type_name in ("Cylinder", "Capsule"):
        schema = UsdGeom.Cylinder(prim) if type_name == "Cylinder" else UsdGeom.Capsule(prim)
        radius = float(schema.GetRadiusAttr().Get() or 1.0)
        height = float(schema.GetHeightAttr().Get() or 2.0)
        axis = str(schema.GetAxisAttr().Get() or "Z")
        axis_rotation = {
            "X": Gf.Rotation(Gf.Vec3d(0.0, 0.0, 1.0), -90.0).GetQuat(),
            "Y": Gf.Quatd(1.0),
            "Z": Gf.Rotation(Gf.Vec3d(1.0, 0.0, 0.0), 90.0).GetQuat(),
        }[axis]
        return type_name.lower(), [radius, height, 0.0], axis_rotation
    return None


def extract_colliders(body_prims: list[Usd.Prim]) -> list[dict[str, Any]]:
    xform_cache = UsdGeom.XformCache(Usd.TimeCode.Default())
    colliders = []
    for body_prim in body_prims:
        collision_root = body_prim.GetChild("collisions")
        if not collision_root:
            continue
        for prim in Usd.PrimRange(collision_root, Usd.TraverseInstanceProxies()):
            if not prim.HasAPI(UsdPhysics.CollisionAPI):
                continue
            shape = collider_shape(prim)
            if not shape:
                continue
            shape_name, parameters, shape_rotation = shape
            relative_matrix, _ = xform_cache.ComputeRelativeTransform(prim, body_prim)
            transform = transform_from_matrix(relative_matrix)
            local_rotation = Gf.Quatd(
                transform["rotation"][3],
                Gf.Vec3d(*transform["rotation"][:3]),
            )
            converted_shape_rotation = AXIS_ROTATION * shape_rotation * AXIS_ROTATION.GetInverse()
            combined = local_rotation * converted_shape_rotation
            imaginary = combined.GetImaginary()
            transform["rotation"] = [
                float(imaginary[0]),
                float(imaginary[1]),
                float(imaginary[2]),
                float(combined.GetReal()),
            ]
            colliders.append(
                {
                    "path": str(prim.GetPath()),
                    "body_path": str(body_prim.GetPath()),
                    "shape": shape_name,
                    "parameters": parameters,
                    "transform": transform,
                }
            )
    return colliders


def axis_vector(axis: str) -> list[float]:
    source = {
        "X": Gf.Vec3f(1.0, 0.0, 0.0),
        "Y": Gf.Vec3f(0.0, 1.0, 0.0),
        "Z": Gf.Vec3f(0.0, 0.0, 1.0),
    }.get(axis, Gf.Vec3f(0.0, 0.0, 1.0))
    return convert_vector(source)


def extract_joints(stage: Usd.Stage) -> list[dict[str, Any]]:
    xform_cache = UsdGeom.XformCache(Usd.TimeCode.Default())
    joints = []
    for prim in stage.Traverse():
        type_name = prim.GetTypeName()
        if type_name not in ("PhysicsRevoluteJoint", "PhysicsFixedJoint"):
            continue
        local_rot0 = get_attribute(prim, "physics:localRot0", Gf.Quatf(1.0))
        local_rot1 = get_attribute(prim, "physics:localRot1", Gf.Quatf(1.0))
        lower_limit = float(get_attribute(prim, "physics:lowerLimit", -math.inf))
        upper_limit = float(get_attribute(prim, "physics:upperLimit", math.inf))
        has_limits = math.isfinite(lower_limit) and math.isfinite(upper_limit)
        body0_path = relationship_target(prim, "physics:body0")
        body1_path = relationship_target(prim, "physics:body1")
        body0_prim = stage.GetPrimAtPath(body0_path)
        body1_prim = stage.GetPrimAtPath(body1_path)
        rest_transform = identity_transform()
        if body0_prim and body1_prim:
            # Joint bodies are commonly sibling prims. ComputeRelativeTransform only
            # accepts an ancestor, so explicitly move body1 world space into body0 space.
            body0_world = xform_cache.GetLocalToWorldTransform(body0_prim)
            body1_world = xform_cache.GetLocalToWorldTransform(body1_prim)
            relative_matrix = body1_world * body0_world.GetInverse()
            rest_transform = transform_from_matrix(relative_matrix)
        joints.append(
            {
                "path": str(prim.GetPath()),
                "kind": "revolute" if type_name == "PhysicsRevoluteJoint" else "fixed",
                "body0": body0_path,
                "body1": body1_path,
                "enabled": bool(get_attribute(prim, "physics:jointEnabled", True)),
                "collision_enabled": bool(
                    get_attribute(prim, "physics:collisionEnabled", False)
                ),
                "local_anchor0": convert_vector(
                    get_attribute(prim, "physics:localPos0", Gf.Vec3f(0.0))
                ),
                "local_anchor1": convert_vector(
                    get_attribute(prim, "physics:localPos1", Gf.Vec3f(0.0))
                ),
                "local_rotation0": convert_quaternion(local_rot0),
                "local_rotation1": convert_quaternion(local_rot1),
                "axis": axis_vector(str(get_attribute(prim, "physics:axis", "Z"))),
                "rest_child_transform": rest_transform,
                "has_limits": has_limits,
                "lower_limit_radians": math.radians(lower_limit) if has_limits else 0.0,
                "upper_limit_radians": math.radians(upper_limit) if has_limits else 0.0,
                "drive_stiffness": float(
                    get_attribute(prim, "drive:angular:physics:stiffness", 0.0)
                ),
                "drive_damping": float(
                    get_attribute(prim, "drive:angular:physics:damping", 0.0)
                ),
                "drive_target_radians": math.radians(
                    float(get_attribute(prim, "drive:angular:physics:targetPosition", 0.0))
                ),
                "drive_target_velocity": math.radians(
                    float(get_attribute(prim, "drive:angular:physics:targetVelocity", 0.0))
                ),
                "drive_max_force": float(
                    get_attribute(prim, "drive:angular:physics:maxForce", 0.0)
                ),
                "break_force": float(
                    get_attribute(prim, "physics:breakForce", 3.402823466e38)
                ),
                "break_torque": float(
                    get_attribute(prim, "physics:breakTorque", 3.402823466e38)
                ),
            }
        )
    return joints


def write_bevyusd_container(header: dict[str, Any], payload: bytearray, output: Path) -> None:
    header_bytes = json.dumps(
        header, ensure_ascii=False, separators=(",", ":")
    ).encode("utf-8")
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("wb") as stream:
        stream.write(MAGIC)
        stream.write(struct.pack("<Q", len(header_bytes)))
        stream.write(header_bytes)
        stream.write(payload)


def compile_stage(source: Path, output: Path) -> dict[str, Any]:
    if output.suffix.lower() != ".bevyusd":
        raise ValueError("Direct conversion output must use the .bevyusd extension")
    stage = Usd.Stage.Open(str(source), load=Usd.Stage.LoadAll)
    if not stage:
        raise RuntimeError(f"Could not open USD stage: {source}")
    default_prim = stage.GetDefaultPrim()
    root = default_prim if default_prim else stage.GetPseudoRoot()
    synthetic_root_path = None
    if not default_prim or not root.IsA(UsdGeom.Xformable):
        synthetic_root_path = "/__BevyUsdRoot"
        while stage.GetPrimAtPath(synthetic_root_path):
            synthetic_root_path += "_"
    scene_root_path = synthetic_root_path or str(root.GetPath())

    payload = bytearray()
    body_prims, rigid_bodies = extract_rigid_bodies(root)
    diagnostics = []
    if not default_prim:
        diagnostics.append(
            "WARNING [/]: the stage has no defaultPrim; a synthetic Bevy scene root was created."
        )
    materials = extract_materials(stage)
    asset_dependencies = extract_asset_dependencies(stage, diagnostics)
    append_unsupported_content_diagnostics(stage, diagnostics)
    geometry_summary = {
        "meshes": 0,
        "source_faces": 0,
        "triangles": 0,
        "unique_vertices": 0,
        "indices": 0,
        "indexed_uv_primvars": 0,
        "indexed_normal_primvars": 0,
        "material_subsets": 0,
        "non_uniform_mesh_transforms": 0,
        "winding_corrections": 0,
        "meshes_with_generated_normals": 0,
        "hole_faces_skipped": 0,
        "fan_fallback_faces": 0,
    }
    mesh_parts = extract_mesh_parts(
        root,
        scene_root_path,
        body_prims,
        payload,
        diagnostics,
        geometry_summary,
    )
    colliders = extract_colliders(body_prims)
    joints = extract_joints(stage)
    if not mesh_parts:
        diagnostics.append(
            f"WARNING [{root.GetPath()}]: no render Mesh prims were found in the composed stage."
        )
    if colliders:
        diagnostics.append(
            f"UNSUPPORTED [{root.GetPath()}]: {len(colliders)} collider definitions were "
            "preserved as metadata but are intentionally not instantiated."
        )

    nodes = xform_nodes(root, synthetic_root_path)
    total_vertices = sum(part["vertex_count"] for part in mesh_parts)
    total_triangles = sum(
        (part["index_count"] or part["vertex_count"]) // 3 for part in mesh_parts
    )
    missing_resources = sum(
        dependency["kind"] != "shader_source" and not dependency["exists"]
        for dependency in asset_dependencies
    )
    unsupported_items = sum(
        diagnostic.startswith("UNSUPPORTED") for diagnostic in diagnostics
    )

    header = {
        "version": CONTAINER_VERSION,
        "source": str(source.resolve()),
        "root_path": scene_root_path,
        "meters_per_unit": float(UsdGeom.GetStageMetersPerUnit(stage)),
        "source_up_axis": str(UsdGeom.GetStageUpAxis(stage)),
        "materials": materials,
        "nodes": nodes,
        "mesh_parts": mesh_parts,
        "geometry_summary": geometry_summary,
        "rigid_bodies": rigid_bodies,
        "colliders": colliders,
        "joints": joints,
        "physics_summary": {
            "rigid_bodies": len(rigid_bodies),
            "colliders": len(colliders),
            "joints": len(joints),
        },
        "asset_dependencies": asset_dependencies,
        "validation_summary": {
            "nodes": len(nodes),
            "mesh_parts": len(mesh_parts),
            "vertices": total_vertices,
            "triangles": total_triangles,
            "asset_dependencies": len(asset_dependencies),
            "missing_resources": missing_resources,
            "unsupported_items": unsupported_items,
        },
        "diagnostics": diagnostics,
    }
    write_bevyusd_container(header, payload, output)

    print(f"Imported: {source}")
    print(f"Output:   {output}")
    print(
        "Counts:   "
        f"{len(header['nodes'])} nodes, {len(materials)} materials, "
        f"{len(mesh_parts)} mesh parts, {len(rigid_bodies)} bodies, "
        f"{len(colliders)} colliders, {len(joints)} joints"
    )
    print(f"Size:     {output.stat().st_size / (1024 * 1024):.2f} MiB")
    print(
        "Checks:   "
        f"{len(asset_dependencies)} asset paths, {missing_resources} missing textures, "
        f"{unsupported_items} unsupported items, {len(diagnostics)} diagnostics"
    )
    for diagnostic in diagnostics:
        print(f"  {diagnostic}")
    return header


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path, help="Input .usd, .usda, .usdc or .usdz stage")
    parser.add_argument("output", type=Path, help="Output .bevyusd asset")
    parser.add_argument(
        "--strict",
        action="store_true",
        help="Return a non-zero exit code when validation errors or textures are missing",
    )
    arguments = parser.parse_args()
    header = compile_stage(arguments.source, arguments.output)
    if arguments.strict:
        has_errors = any(
            diagnostic.startswith("ERROR") for diagnostic in header["diagnostics"]
        )
        if has_errors or header["validation_summary"]["missing_resources"]:
            return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
