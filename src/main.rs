mod diagnostics_ui;
mod dynamic_usd;
mod joint_controls;
mod part_selection;
mod scene_controls;
mod usd_import;

use avian3d::prelude::PhysicsPlugins;
use bevy::{camera::Hdr, prelude::*};
use bevy_panorbit_camera::{PanOrbitCamera, PanOrbitCameraPlugin};
use diagnostics_ui::UsdDiagnosticsUiPlugin;
use dynamic_usd::DynamicUsdPlugin;
use joint_controls::{JointControlPlugin, stable_kinematic_preview_config};
use part_selection::PartSelectionPlugin;
use scene_controls::{
    EnvironmentGround, FillLight, HdriEnvironment, KeyLight, SceneCamera, SceneControlsPlugin,
};
use usd_import::{ImportedUsdStats, UsdImportPlugin, instantiate_loaded_usd_scene};

#[derive(Component)]
struct ImportStatusText;

fn main() {
    App::new()
        .insert_resource(ClearColor(Color::srgb(0.018, 0.022, 0.03)))
        .insert_resource(stable_kinematic_preview_config())
        .add_plugins((
            DefaultPlugins,
            PhysicsPlugins::default(),
            MeshPickingPlugin,
            PanOrbitCameraPlugin,
            UsdImportPlugin,
            DynamicUsdPlugin,
            UsdDiagnosticsUiPlugin,
            SceneControlsPlugin,
            PartSelectionPlugin,
            JointControlPlugin,
        ))
        .add_systems(Startup, setup_scene)
        .add_systems(Update, (instantiate_loaded_usd_scene, update_status_text))
        .run();
}

fn setup_scene(
    mut commands: Commands,
    asset_server: Res<AssetServer>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let hdri_environment = HdriEnvironment::load(&asset_server);
    commands.spawn((
        Name::new("GroundVisual"),
        EnvironmentGround,
        Pickable::default(),
        Mesh3d(meshes.add(Plane3d::default().mesh().size(6.0, 6.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::linear_rgb(0.055, 0.065, 0.08),
            perceptual_roughness: 0.88,
            metallic: 0.0,
            ..default()
        })),
        Transform::from_xyz(0.0, -0.445, 0.0),
    ));

    commands.spawn((
        KeyLight,
        DirectionalLight {
            illuminance: 18_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::from_rotation(Quat::from_euler(EulerRot::XYZ, -0.85, -0.55, -0.25)),
    ));

    commands.spawn((
        FillLight,
        PointLight {
            color: Color::srgb(0.45, 0.62, 1.0),
            intensity: 40_000.0,
            range: 8.0,
            ..default()
        },
        Transform::from_xyz(-2.0, 1.4, -1.5),
    ));

    let camera_position = Vec3::new(1.6, 0.9, 2.0);
    let camera_focus = Vec3::new(0.0, -0.08, 0.0);
    commands.spawn((
        SceneCamera,
        MeshPickingCamera,
        Camera3d::default(),
        Hdr,
        hdri_environment.skybox(350.0),
        hdri_environment.environment_light(250.0),
        Transform::from_translation(camera_position).looking_at(camera_focus, Vec3::Y),
        PanOrbitCamera {
            focus: camera_focus,
            zoom_lower_limit: 0.45,
            zoom_upper_limit: Some(12.0),
            ..default()
        },
    ));
    commands.insert_resource(hdri_environment);

    commands.spawn((
        ImportStatusText,
        Text::new("USD PREVIEW · startup conversion queued"),
        TextFont::from_font_size(13.0),
        TextColor(Color::WHITE),
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            left: px(14),
            ..default()
        },
    ));
}

fn update_status_text(
    stats: Option<Res<ImportedUsdStats>>,
    mut status_text: Query<&mut Text, With<ImportStatusText>>,
) {
    let Some(stats) = stats else {
        return;
    };
    if !stats.is_changed() {
        return;
    }
    let Ok(mut text) = status_text.single_mut() else {
        return;
    };
    text.0 = format!(
        "USD PREVIEW · {}\n\
         {} nodes | {} parts | {} vertices | {} triangles\n\
         Physics: {} bodies | {} joints | Check: {} errors, {} warnings\n\
         Mouse: click select | drag orbit/pan | wheel zoom\n\
         Keys: J joints | F8 validate | F9 report | Esc clear",
        stats.source_file,
        stats.nodes,
        stats.mesh_parts,
        stats.vertices,
        stats.triangles,
        stats.rigid_bodies,
        stats.joints,
        stats.validation_errors,
        stats.validation_warnings,
    );
}
