use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use bevy::{
    asset::{AssetLoader, LoadContext, RenderAssetUsages, io::Reader},
    mesh::Indices,
    prelude::*,
    reflect::TypePath,
    render::render_resource::PrimitiveTopology,
};
use serde::Deserialize;
use thiserror::Error;

const MAGIC: &[u8; 8] = b"BEVYUSD1";

pub struct UsdImportPlugin;

impl Plugin for UsdImportPlugin {
    fn build(&self, app: &mut App) {
        app.init_asset::<UsdSceneAsset>()
            .init_asset_loader::<UsdSceneAssetLoader>();
    }
}

#[derive(Component, Clone, Debug)]
#[allow(
    dead_code,
    reason = "Queried by editor and picking features through its type"
)]
pub struct UsdPrimPath(pub String);

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct SelectableUsdPart {
    pub owner_path: String,
    pub mesh_part_path: String,
    pub mesh_prim_path: String,
    pub material_path: String,
    pub subset_path: String,
}

#[derive(Component)]
pub struct ImportedUsdSceneRoot;

#[derive(Asset, TypePath, Debug)]
pub struct UsdSceneAsset {
    pub header: UsdSceneHeader,
    payload: Vec<u8>,
}

impl UsdSceneAsset {
    fn read_vec3(&self, offset: usize, count: usize) -> Option<Vec<[f32; 3]>> {
        self.read_float_tuples::<3>(offset, count)
    }

    fn read_vec2(&self, offset: usize, count: usize) -> Option<Vec<[f32; 2]>> {
        self.read_float_tuples::<2>(offset, count)
    }

    fn read_u32(&self, offset: usize, count: usize) -> Option<Vec<u32>> {
        let byte_count = count.checked_mul(4)?;
        let bytes = self.payload.get(offset..offset.checked_add(byte_count)?)?;
        bytes
            .chunks_exact(4)
            .map(|value| Some(u32::from_le_bytes(value.try_into().ok()?)))
            .collect()
    }

    fn read_float_tuples<const N: usize>(
        &self,
        offset: usize,
        count: usize,
    ) -> Option<Vec<[f32; N]>> {
        let byte_count = count.checked_mul(N)?.checked_mul(4)?;
        let bytes = self.payload.get(offset..offset.checked_add(byte_count)?)?;
        let mut result = Vec::with_capacity(count);
        for tuple_bytes in bytes.chunks_exact(N * 4) {
            let mut tuple = [0.0; N];
            for (index, value) in tuple.iter_mut().enumerate() {
                let start = index * 4;
                *value = f32::from_le_bytes(tuple_bytes[start..start + 4].try_into().ok()?);
            }
            result.push(tuple);
        }
        Some(result)
    }
}

#[derive(Debug, Deserialize)]
pub struct UsdSceneHeader {
    pub version: u32,
    pub source: String,
    pub root_path: String,
    pub meters_per_unit: f32,
    pub source_up_axis: String,
    pub materials: Vec<UsdMaterialData>,
    pub nodes: Vec<UsdNodeData>,
    pub mesh_parts: Vec<UsdMeshPartData>,
    #[serde(default)]
    pub geometry_summary: UsdGeometrySummary,
    #[serde(default)]
    pub rigid_bodies: Vec<UsdRigidBodyData>,
    #[serde(default)]
    pub colliders: Vec<UsdColliderData>,
    #[serde(default)]
    pub joints: Vec<UsdJointData>,
    pub physics_summary: UsdPhysicsSummary,
    #[serde(default)]
    pub asset_dependencies: Vec<UsdAssetDependencyData>,
    #[serde(default)]
    pub validation_summary: UsdValidationSummary,
    #[serde(default)]
    pub diagnostics: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct UsdGeometrySummary {
    pub meshes: usize,
    pub source_faces: usize,
    pub triangles: usize,
    pub unique_vertices: usize,
    pub indices: usize,
    pub indexed_uv_primvars: usize,
    pub indexed_normal_primvars: usize,
    pub material_subsets: usize,
    pub winding_corrections: usize,
    pub meshes_with_generated_normals: usize,
    pub fan_fallback_faces: usize,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct UsdValidationSummary {
    pub nodes: usize,
    pub mesh_parts: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub asset_dependencies: usize,
    pub missing_resources: usize,
    pub unsupported_items: usize,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UsdAssetDependencyData {
    pub property_path: String,
    pub authored_path: String,
    pub resolved_path: String,
    pub kind: String,
    pub exists: bool,
}

#[derive(Debug, Deserialize)]
pub struct UsdPhysicsSummary {
    pub rigid_bodies: usize,
    pub colliders: usize,
    pub joints: usize,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UsdRigidBodyData {
    pub path: String,
    pub dynamic: bool,
    pub kinematic: bool,
    pub mass: f32,
    pub center_of_mass: [f32; 3],
    pub diagonal_inertia: [f32; 3],
    pub principal_axes: [f32; 4],
}

#[derive(Clone, Debug, Deserialize)]
#[allow(
    dead_code,
    reason = "Collider definitions are intentionally metadata-only until collider import is enabled"
)]
pub struct UsdColliderData {
    pub path: String,
    pub body_path: String,
    pub shape: String,
    pub parameters: [f32; 3],
    pub transform: UsdTransformData,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UsdJointData {
    pub path: String,
    pub kind: String,
    pub body0: String,
    pub body1: String,
    pub enabled: bool,
    pub collision_enabled: bool,
    pub local_anchor0: [f32; 3],
    pub local_anchor1: [f32; 3],
    pub local_rotation0: [f32; 4],
    pub local_rotation1: [f32; 4],
    pub axis: [f32; 3],
    pub rest_child_transform: UsdTransformData,
    pub has_limits: bool,
    pub lower_limit_radians: f32,
    pub upper_limit_radians: f32,
    pub drive_stiffness: f32,
    pub drive_damping: f32,
    pub drive_target_radians: f32,
    pub drive_target_velocity: f32,
    pub drive_max_force: f32,
    pub break_force: f32,
    pub break_torque: f32,
}

#[derive(Debug, Deserialize)]
pub struct UsdMaterialData {
    pub path: String,
    pub name: String,
    pub base_color: [f32; 4],
    pub roughness: f32,
    pub metallic: f32,
    pub reflectance: f32,
    pub emissive: [f32; 3],
    pub alpha_blend: bool,
}

#[derive(Debug, Deserialize)]
pub struct UsdNodeData {
    pub path: String,
    pub parent_path: Option<String>,
    pub name: String,
    pub transform: UsdTransformData,
}

#[derive(Debug, Deserialize)]
pub struct UsdMeshPartData {
    pub path: String,
    pub owner_path: String,
    #[serde(default)]
    pub parent_path: String,
    pub material_path: String,
    #[serde(default)]
    pub subset_path: String,
    pub transform: UsdTransformData,
    pub vertex_count: usize,
    #[serde(default)]
    pub index_count: usize,
    pub positions_offset: usize,
    pub normals_offset: usize,
    pub uvs_offset: usize,
    #[serde(default)]
    pub indices_offset: usize,
}

#[derive(Clone, Debug, Deserialize)]
pub struct UsdTransformData {
    pub translation: [f32; 3],
    pub rotation: [f32; 4],
    pub scale: [f32; 3],
}

impl UsdTransformData {
    pub(crate) fn to_transform(&self) -> Transform {
        Transform {
            translation: Vec3::from_array(self.translation),
            rotation: normalized_quaternion(self.rotation),
            scale: Vec3::from_array(self.scale),
        }
    }
}

#[derive(Default, TypePath)]
struct UsdSceneAssetLoader;

#[non_exhaustive]
#[derive(Debug, Error)]
enum UsdSceneAssetLoaderError {
    #[error("could not read the Bevy USD asset: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid Bevy USD container: {0}")]
    InvalidContainer(&'static str),
    #[error("could not parse the Bevy USD header: {0}")]
    Header(#[from] serde_json::Error),
}

impl AssetLoader for UsdSceneAssetLoader {
    type Asset = UsdSceneAsset;
    type Settings = ();
    type Error = UsdSceneAssetLoaderError;

    async fn load(
        &self,
        reader: &mut dyn Reader,
        _settings: &Self::Settings,
        _load_context: &mut LoadContext<'_>,
    ) -> Result<Self::Asset, Self::Error> {
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).await?;
        parse_usd_scene_asset(bytes)
    }

    fn extensions(&self) -> &[&str] {
        &["bevyusd"]
    }
}

fn parse_usd_scene_asset(bytes: Vec<u8>) -> Result<UsdSceneAsset, UsdSceneAssetLoaderError> {
    if bytes.get(..MAGIC.len()) != Some(MAGIC) {
        return Err(UsdSceneAssetLoaderError::InvalidContainer("bad magic"));
    }
    let header_length_bytes =
        bytes
            .get(8..16)
            .ok_or(UsdSceneAssetLoaderError::InvalidContainer(
                "missing header length",
            ))?;
    let header_length = u64::from_le_bytes(header_length_bytes.try_into().unwrap()) as usize;
    let header_end =
        16usize
            .checked_add(header_length)
            .ok_or(UsdSceneAssetLoaderError::InvalidContainer(
                "header length overflow",
            ))?;
    let header_bytes =
        bytes
            .get(16..header_end)
            .ok_or(UsdSceneAssetLoaderError::InvalidContainer(
                "truncated header",
            ))?;
    let header: UsdSceneHeader = serde_json::from_slice(header_bytes)?;
    if !(1..=4).contains(&header.version) {
        return Err(UsdSceneAssetLoaderError::InvalidContainer(
            "unsupported version",
        ));
    }
    let payload = bytes
        .get(header_end..)
        .ok_or(UsdSceneAssetLoaderError::InvalidContainer(
            "missing binary payload",
        ))?
        .to_vec();
    Ok(UsdSceneAsset { header, payload })
}

#[derive(Resource)]
pub struct PendingUsdScene {
    pub handle: Handle<UsdSceneAsset>,
    pub asset_path: String,
    pub instantiated: bool,
}

#[derive(Resource, Clone, Debug, Default)]
pub struct ImportedUsdStats {
    pub source_file: String,
    pub nodes: usize,
    pub mesh_parts: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub rigid_bodies: usize,
    pub joints: usize,
    pub validation_warnings: usize,
    pub validation_errors: usize,
}

#[derive(Resource, Clone, Debug, Default)]
pub struct UsdRuntimeDiagnostics {
    pub asset_path: String,
    pub nodes: usize,
    pub mesh_parts: usize,
    pub vertices: usize,
    pub triangles: usize,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

pub fn instantiate_loaded_usd_scene(
    mut commands: Commands,
    pending: Option<ResMut<PendingUsdScene>>,
    scenes: Res<Assets<UsdSceneAsset>>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let Some(mut pending) = pending else {
        return;
    };
    if pending.instantiated {
        return;
    }
    let Some(scene) = scenes.get(&pending.handle) else {
        return;
    };

    let runtime_diagnostics = validate_scene_asset(scene, &pending.asset_path);
    for warning in &runtime_diagnostics.warnings {
        warn!("USD validation: {warning}");
    }
    for error in &runtime_diagnostics.errors {
        error!("USD validation: {error}");
    }
    info!(
        "Validated USD asset {}: {} nodes, {} mesh parts, {} vertices, {} triangles, {} errors, {} warnings",
        runtime_diagnostics.asset_path,
        runtime_diagnostics.nodes,
        runtime_diagnostics.mesh_parts,
        runtime_diagnostics.vertices,
        runtime_diagnostics.triangles,
        runtime_diagnostics.errors.len(),
        runtime_diagnostics.warnings.len(),
    );

    {
        let material_handles = create_materials(scene, &mut materials);
        let mut entities_by_path = HashMap::new();
        for node in &scene.header.nodes {
            let mut entity = commands.spawn((
                Name::new(node.name.clone()),
                UsdPrimPath(node.path.clone()),
                node.transform.to_transform(),
            ));
            if node.path == scene.header.root_path {
                entity.insert(ImportedUsdSceneRoot);
            }
            entities_by_path.insert(node.path.clone(), entity.id());
        }
        for node in &scene.header.nodes {
            let Some(parent_path) = &node.parent_path else {
                continue;
            };
            if let (Some(parent), Some(child)) = (
                entities_by_path.get(parent_path),
                entities_by_path.get(&node.path),
            ) {
                commands.entity(*parent).add_child(*child);
            }
        }

        add_mesh_parts(
            scene,
            &entities_by_path,
            &material_handles,
            &mut commands,
            &mut meshes,
            &mut materials,
        );
        crate::joint_controls::instantiate_usd_physics(
            scene,
            &entities_by_path,
            &mut commands,
            &mut meshes,
            &mut materials,
        );
    }
    commands.insert_resource(ImportedUsdStats {
        source_file: Path::new(&scene.header.source)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("scene.usd")
            .to_string(),
        nodes: scene.header.nodes.len(),
        mesh_parts: scene.header.mesh_parts.len(),
        vertices: scene
            .header
            .mesh_parts
            .iter()
            .map(|part| part.vertex_count)
            .sum(),
        triangles: scene
            .header
            .mesh_parts
            .iter()
            .map(|part| {
                if part.index_count > 0 {
                    part.index_count / 3
                } else {
                    part.vertex_count / 3
                }
            })
            .sum(),
        rigid_bodies: scene.header.physics_summary.rigid_bodies,
        joints: scene.header.physics_summary.joints,
        validation_warnings: runtime_diagnostics.warnings.len(),
        validation_errors: runtime_diagnostics.errors.len(),
    });
    commands.insert_resource(runtime_diagnostics);
    pending.instantiated = true;
    info!(
        "Instantiated USD scene {} with {} mesh parts",
        scene.header.root_path,
        scene.header.mesh_parts.len()
    );
}

pub fn validate_scene_asset(scene: &UsdSceneAsset, asset_path: &str) -> UsdRuntimeDiagnostics {
    let mut report = UsdRuntimeDiagnostics {
        asset_path: asset_path.to_string(),
        nodes: scene.header.nodes.len(),
        mesh_parts: scene.header.mesh_parts.len(),
        ..default()
    };

    if asset_path.is_empty() || Path::new(asset_path).is_absolute() {
        report.warnings.push(format!(
            "asset path '{asset_path}' should be a non-empty AssetServer-relative path"
        ));
    }
    if scene.header.source.is_empty() {
        report.errors.push("source USD path is empty".to_string());
    } else if !Path::new(&scene.header.source).is_file() {
        report.warnings.push(format!(
            "source USD is not accessible at runtime: {}",
            scene.header.source
        ));
    }

    let mut node_paths = HashSet::new();
    for node in &scene.header.nodes {
        if !node_paths.insert(node.path.as_str()) {
            report
                .errors
                .push(format!("duplicate node path: {}", node.path));
        }
    }
    for node in &scene.header.nodes {
        if let Some(parent_path) = &node.parent_path
            && !node_paths.contains(parent_path.as_str())
        {
            report.errors.push(format!(
                "node {} references missing parent {}",
                node.path, parent_path
            ));
        }
    }

    let material_paths = scene
        .header
        .materials
        .iter()
        .map(|material| material.path.as_str())
        .collect::<HashSet<_>>();
    let mut mesh_paths = HashSet::new();
    for part in &scene.header.mesh_parts {
        if !mesh_paths.insert(part.path.as_str()) {
            report
                .errors
                .push(format!("duplicate mesh part path: {}", part.path));
        }
        let parent_path = if part.parent_path.is_empty() {
            &part.owner_path
        } else {
            &part.parent_path
        };
        if !node_paths.contains(parent_path.as_str()) {
            report.errors.push(format!(
                "mesh {} references missing parent {}",
                part.path, parent_path
            ));
        }
        if !part.material_path.is_empty() && !material_paths.contains(part.material_path.as_str()) {
            report.errors.push(format!(
                "mesh {} references missing material {}",
                part.path, part.material_path
            ));
        }
        if part.vertex_count == 0 {
            report
                .errors
                .push(format!("mesh {} has no vertices", part.path));
            continue;
        }
        let positions = scene.read_vec3(part.positions_offset, part.vertex_count);
        let normals = scene.read_vec3(part.normals_offset, part.vertex_count);
        let uvs = scene.read_vec2(part.uvs_offset, part.vertex_count);
        if positions.is_none() || normals.is_none() || uvs.is_none() {
            report.errors.push(format!(
                "mesh {} has a truncated vertex/normal/UV buffer",
                part.path
            ));
            continue;
        }
        report.vertices += part.vertex_count;
        if part.index_count > 0 {
            if part.index_count % 3 != 0 {
                report.errors.push(format!(
                    "mesh {} index count {} is not divisible by 3",
                    part.path, part.index_count
                ));
            }
            match scene.read_u32(part.indices_offset, part.index_count) {
                Some(indices) => {
                    if let Some(index) = indices
                        .iter()
                        .copied()
                        .find(|index| *index as usize >= part.vertex_count)
                    {
                        report.errors.push(format!(
                            "mesh {} index {} exceeds vertex count {}",
                            part.path, index, part.vertex_count
                        ));
                    }
                    report.triangles += part.index_count / 3;
                }
                None => report
                    .errors
                    .push(format!("mesh {} has a truncated index buffer", part.path)),
            }
        } else {
            if part.vertex_count % 3 != 0 {
                report.errors.push(format!(
                    "non-indexed mesh {} vertex count {} is not divisible by 3",
                    part.path, part.vertex_count
                ));
            }
            report.triangles += part.vertex_count / 3;
        }
    }

    validate_declared_counts(scene, &mut report);
    for dependency in &scene.header.asset_dependencies {
        let exists_now =
            !dependency.resolved_path.is_empty() && Path::new(&dependency.resolved_path).is_file();
        if dependency.kind == "texture" && (!dependency.exists || !exists_now) {
            report.warnings.push(format!(
                "missing texture at {}: '{}' -> '{}'",
                dependency.property_path,
                dependency.authored_path,
                if dependency.resolved_path.is_empty() {
                    "unresolved"
                } else {
                    &dependency.resolved_path
                }
            ));
        } else if dependency.kind != "shader_source" && !exists_now {
            report.warnings.push(format!(
                "missing asset at {}: '{}'",
                dependency.property_path, dependency.authored_path
            ));
        }
    }
    for diagnostic in &scene.header.diagnostics {
        if diagnostic.starts_with("ERROR") {
            report.errors.push(diagnostic.clone());
        } else {
            report.warnings.push(diagnostic.clone());
        }
    }
    report
}

fn validate_declared_counts(scene: &UsdSceneAsset, report: &mut UsdRuntimeDiagnostics) {
    let summary = &scene.header.validation_summary;
    if scene.header.version >= 4 {
        for (label, declared, actual) in [
            ("nodes", summary.nodes, report.nodes),
            ("mesh parts", summary.mesh_parts, report.mesh_parts),
            ("vertices", summary.vertices, report.vertices),
            ("triangles", summary.triangles, report.triangles),
            (
                "asset dependencies",
                summary.asset_dependencies,
                scene.header.asset_dependencies.len(),
            ),
        ] {
            if declared != actual {
                report.errors.push(format!(
                    "declared {label} count {declared} does not match actual {actual}"
                ));
            }
        }
    }
    if scene.header.geometry_summary.unique_vertices > 0
        && scene.header.geometry_summary.unique_vertices != report.vertices
    {
        report.errors.push(format!(
            "geometry summary vertex count {} does not match actual {}",
            scene.header.geometry_summary.unique_vertices, report.vertices
        ));
    }
    if scene.header.geometry_summary.triangles > 0
        && scene.header.geometry_summary.triangles != report.triangles
    {
        report.errors.push(format!(
            "geometry summary triangle count {} does not match actual {}",
            scene.header.geometry_summary.triangles, report.triangles
        ));
    }
    let actual_meshes = scene
        .header
        .mesh_parts
        .iter()
        .map(|part| {
            part.path
                .split_once("#part")
                .map_or(part.path.as_str(), |value| value.0)
        })
        .collect::<HashSet<_>>()
        .len();
    if scene.header.geometry_summary.meshes > 0
        && scene.header.geometry_summary.meshes != actual_meshes
    {
        report.errors.push(format!(
            "geometry summary mesh count {} does not match actual {}",
            scene.header.geometry_summary.meshes, actual_meshes
        ));
    }
    let actual_indices = scene
        .header
        .mesh_parts
        .iter()
        .map(|part| part.index_count)
        .sum::<usize>();
    if scene.header.geometry_summary.indices > 0
        && scene.header.geometry_summary.indices != actual_indices
    {
        report.errors.push(format!(
            "geometry summary index count {} does not match actual {}",
            scene.header.geometry_summary.indices, actual_indices
        ));
    }
    if scene.header.geometry_summary.meshes > 0 && scene.header.geometry_summary.source_faces == 0 {
        report
            .errors
            .push("geometry summary reports meshes but no source faces".to_string());
    }
    for (label, declared, actual) in [
        (
            "rigid bodies",
            scene.header.physics_summary.rigid_bodies,
            scene.header.rigid_bodies.len(),
        ),
        (
            "colliders",
            scene.header.physics_summary.colliders,
            scene.header.colliders.len(),
        ),
        (
            "joints",
            scene.header.physics_summary.joints,
            scene.header.joints.len(),
        ),
    ] {
        if declared != actual {
            report.errors.push(format!(
                "declared {label} count {declared} does not match actual {actual}"
            ));
        }
    }
}

fn create_materials(
    scene: &UsdSceneAsset,
    materials: &mut Assets<StandardMaterial>,
) -> HashMap<String, Handle<StandardMaterial>> {
    scene
        .header
        .materials
        .iter()
        .map(|source| {
            let [red, green, blue, alpha] = source.base_color;
            let [emissive_red, emissive_green, emissive_blue] = source.emissive;
            let handle = materials.add(StandardMaterial {
                base_color: Color::linear_rgba(red, green, blue, alpha),
                perceptual_roughness: source.roughness.clamp(0.0, 1.0),
                metallic: source.metallic.clamp(0.0, 1.0),
                reflectance: source.reflectance.clamp(0.0, 1.0),
                emissive: LinearRgba::rgb(emissive_red, emissive_green, emissive_blue),
                alpha_mode: if source.alpha_blend {
                    AlphaMode::Blend
                } else {
                    AlphaMode::Opaque
                },
                ..default()
            });
            info!("USD material: {} ({})", source.name, source.path);
            (source.path.clone(), handle)
        })
        .collect()
}

fn add_mesh_parts(
    scene: &UsdSceneAsset,
    entities_by_path: &HashMap<String, Entity>,
    material_handles: &HashMap<String, Handle<StandardMaterial>>,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    let fallback_material = materials.add(StandardMaterial {
        base_color: Color::linear_rgb(0.62, 0.66, 0.72),
        perceptual_roughness: 0.72,
        ..default()
    });
    for part in &scene.header.mesh_parts {
        let parent_path = if part.parent_path.is_empty() {
            &part.owner_path
        } else {
            &part.parent_path
        };
        let Some(parent) = entities_by_path.get(parent_path) else {
            warn!("Missing parent {} for mesh {}", parent_path, part.path);
            continue;
        };
        let (Some(positions), Some(normals), Some(uvs)) = (
            scene.read_vec3(part.positions_offset, part.vertex_count),
            scene.read_vec3(part.normals_offset, part.vertex_count),
            scene.read_vec2(part.uvs_offset, part.vertex_count),
        ) else {
            error!("Invalid vertex buffer view for {}", part.path);
            continue;
        };
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::MAIN_WORLD | RenderAssetUsages::RENDER_WORLD,
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, uvs);
        if part.index_count > 0 {
            let Some(indices) = scene.read_u32(part.indices_offset, part.index_count) else {
                error!("Invalid index buffer view for {}", part.path);
                continue;
            };
            mesh.insert_indices(Indices::U32(indices));
        }
        let material = material_handles
            .get(&part.material_path)
            .cloned()
            .unwrap_or_else(|| fallback_material.clone());
        let child = commands
            .spawn((
                Name::new(part.path.clone()),
                UsdPrimPath(part.path.clone()),
                SelectableUsdPart {
                    owner_path: part.owner_path.clone(),
                    mesh_part_path: part.path.clone(),
                    mesh_prim_path: part
                        .path
                        .split_once('#')
                        .map_or_else(|| part.path.clone(), |(path, _)| path.to_string()),
                    material_path: part.material_path.clone(),
                    subset_path: part.subset_path.clone(),
                },
                Pickable::default(),
                Mesh3d(meshes.add(mesh)),
                MeshMaterial3d(material),
                part.transform.to_transform(),
            ))
            .id();
        commands.entity(*parent).add_child(child);
    }
}

fn normalized_quaternion(value: [f32; 4]) -> Quat {
    Quat::from_array(value).normalize()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn append_f32(payload: &mut Vec<u8>, values: &[f32]) {
        for value in values {
            payload.extend_from_slice(&value.to_le_bytes());
        }
    }

    fn test_scene(last_index: u32, material_path: &str) -> UsdSceneAsset {
        let mut payload = Vec::new();
        append_f32(&mut payload, &[0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
        append_f32(&mut payload, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        append_f32(&mut payload, &[0.0, 0.0, 1.0, 0.0, 0.0, 1.0]);
        for index in [0_u32, 1, last_index] {
            payload.extend_from_slice(&index.to_le_bytes());
        }
        let identity = UsdTransformData {
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: [1.0; 3],
        };
        UsdSceneAsset {
            header: UsdSceneHeader {
                version: 4,
                source: Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("Cargo.toml")
                    .to_string_lossy()
                    .into_owned(),
                root_path: "/Root".to_string(),
                meters_per_unit: 1.0,
                source_up_axis: "Y".to_string(),
                materials: vec![UsdMaterialData {
                    path: "/Material".to_string(),
                    name: "Material".to_string(),
                    base_color: [1.0; 4],
                    roughness: 0.5,
                    metallic: 0.0,
                    reflectance: 0.5,
                    emissive: [0.0; 3],
                    alpha_blend: false,
                }],
                nodes: vec![UsdNodeData {
                    path: "/Root".to_string(),
                    parent_path: None,
                    name: "Root".to_string(),
                    transform: identity.clone(),
                }],
                mesh_parts: vec![UsdMeshPartData {
                    path: "/Root/Mesh#part0".to_string(),
                    owner_path: "/Root".to_string(),
                    parent_path: "/Root".to_string(),
                    material_path: material_path.to_string(),
                    subset_path: String::new(),
                    transform: identity,
                    vertex_count: 3,
                    index_count: 3,
                    positions_offset: 0,
                    normals_offset: 36,
                    uvs_offset: 72,
                    indices_offset: 96,
                }],
                geometry_summary: UsdGeometrySummary {
                    meshes: 1,
                    source_faces: 1,
                    triangles: 1,
                    unique_vertices: 3,
                    indices: 3,
                    ..default()
                },
                rigid_bodies: Vec::new(),
                colliders: Vec::new(),
                joints: Vec::new(),
                physics_summary: UsdPhysicsSummary {
                    rigid_bodies: 0,
                    colliders: 0,
                    joints: 0,
                },
                asset_dependencies: Vec::new(),
                validation_summary: UsdValidationSummary {
                    nodes: 1,
                    mesh_parts: 1,
                    vertices: 3,
                    triangles: 1,
                    asset_dependencies: 0,
                    missing_resources: 0,
                    unsupported_items: 0,
                },
                diagnostics: Vec::new(),
            },
            payload,
        }
    }

    #[test]
    fn runtime_validation_recounts_mesh_data() {
        let scene = test_scene(2, "/Material");

        let report = validate_scene_asset(&scene, "generated/test.bevyusd");

        assert_eq!(report.nodes, 1);
        assert_eq!(report.mesh_parts, 1);
        assert_eq!(report.vertices, 3);
        assert_eq!(report.triangles, 1);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
    }

    #[test]
    fn runtime_validation_reports_bad_indices_and_resource_links() {
        let scene = test_scene(7, "/MissingMaterial");

        let report = validate_scene_asset(&scene, "generated/test.bevyusd");

        assert!(
            report
                .errors
                .iter()
                .any(|message| message.contains("missing material"))
        );
        assert!(
            report
                .errors
                .iter()
                .any(|message| message.contains("exceeds vertex count"))
        );
    }

    #[test]
    fn runtime_validation_warns_for_missing_textures() {
        let mut scene = test_scene(2, "/Material");
        scene
            .header
            .asset_dependencies
            .push(UsdAssetDependencyData {
                property_path: "/Material/Texture.inputs:file".to_string(),
                authored_path: "textures/missing.png".to_string(),
                resolved_path: String::new(),
                kind: "texture".to_string(),
                exists: false,
            });
        scene.header.validation_summary.asset_dependencies = 1;
        scene.header.validation_summary.missing_resources = 1;

        let report = validate_scene_asset(&scene, "generated/test.bevyusd");

        assert!(
            report
                .warnings
                .iter()
                .any(|message| message.contains("missing texture"))
        );
    }

    #[test]
    fn older_geometry_summaries_remain_deserializable() {
        let summary: UsdGeometrySummary = serde_json::from_value(serde_json::json!({
            "indexed_uv_primvars": 2,
            "indexed_normal_primvars": 1,
            "material_subsets": 3,
            "winding_corrections": 0,
            "meshes_with_generated_normals": 1,
            "fan_fallback_faces": 0
        }))
        .unwrap();

        assert_eq!(summary.indexed_uv_primvars, 2);
        assert_eq!(summary.meshes, 0);
        assert_eq!(summary.triangles, 0);
    }

    #[test]
    fn generated_go2_asset_passes_full_runtime_validation() {
        let asset_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join("generated")
            .join("go2.bevyusd");
        let scene = parse_usd_scene_asset(std::fs::read(asset_path).unwrap()).unwrap();

        let report = validate_scene_asset(&scene, "generated/go2.bevyusd");

        assert_eq!(scene.header.version, 4);
        assert_eq!(report.nodes, 169);
        assert_eq!(report.mesh_parts, 33);
        assert_eq!(report.vertices, 388_714);
        assert_eq!(report.triangles, 398_632);
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(scene.header.validation_summary.missing_resources, 0);
    }
}
