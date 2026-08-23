use std::{collections::HashMap, f32::consts::TAU};

use avian3d::{physics_transform::PhysicsTransformConfig, prelude::*};
use bevy::{
    picking::pointer::{PointerId, PointerInteraction},
    prelude::*,
    window::PrimaryWindow,
};

use crate::{
    dynamic_usd::{DynamicLoadPhase, DynamicUsdImportState},
    usd_import::{UsdJointData, UsdSceneAsset},
};

const PANEL_COLOR: Color = Color::srgba(0.035, 0.045, 0.06, 0.94);
const BORDER_COLOR: Color = Color::srgb(0.25, 0.31, 0.38);
const REVOLUTE_COLOR: Color = Color::srgb(0.08, 0.9, 1.0);
const FIXED_COLOR: Color = Color::srgb(1.0, 0.62, 0.12);
const SELECTED_COLOR: Color = Color::srgb(1.0, 0.1, 0.72);
const CLICK_DRAG_THRESHOLD: f32 = 6.0;
const ANGLE_STEP_RADIANS: f32 = 5.0_f32.to_radians();

pub struct JointControlPlugin;

impl Plugin for JointControlPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<JointSelection>()
            .init_resource::<JointSelectionGesture>()
            .init_resource::<JointDebugState>()
            .add_systems(Startup, setup_joint_ui)
            .add_systems(
                Update,
                (
                    clear_joint_selection_on_import_start,
                    toggle_joint_debug_visibility,
                    select_joint_from_pointer,
                    select_joint_from_keyboard,
                    control_selected_joint,
                    apply_kinematic_joint_targets,
                    update_joint_visuals,
                    update_joint_ui,
                )
                    .chain(),
            );
    }
}

#[derive(Resource)]
struct JointDebugState {
    visible: bool,
}

impl Default for JointDebugState {
    fn default() -> Self {
        Self { visible: true }
    }
}

/// Keeps Bevy's transform hierarchy authoritative during kinematic joint preview.
/// Avian still receives the latest global poses, but never writes solved poses back.
pub fn stable_kinematic_preview_config() -> PhysicsTransformConfig {
    PhysicsTransformConfig {
        position_to_transform: false,
        ..default()
    }
}

#[derive(Component, Clone, Debug)]
pub struct UsdRigidBodyInfo {
    pub path: String,
    pub source_dynamic: bool,
    pub source_kinematic: bool,
    pub mass: f32,
}

#[derive(Component, Clone, Debug)]
pub struct UsdJointInfo {
    pub path: String,
    pub kind: String,
    pub source_enabled: bool,
    pub body0_path: String,
    pub body1_path: String,
    pub local_anchor0: Vec3,
    pub local_anchor1: Vec3,
    pub axis: Vec3,
    pub has_limits: bool,
    pub lower_limit: f32,
    pub upper_limit: f32,
    pub drive_stiffness: f32,
    pub drive_damping: f32,
    pub drive_target: f32,
    pub drive_max_force: f32,
    pub collision_enabled: bool,
    pub break_force: f32,
    pub break_torque: f32,
}

#[derive(Component)]
struct KinematicJointController {
    body: Entity,
    body_scale: Vec3,
    local_anchor0: Vec3,
    local_anchor1: Vec3,
    local_rotation0: Quat,
    local_rotation1: Quat,
    axis: Vec3,
    initial_angle: f32,
    target_angle: f32,
    last_applied_angle: f32,
    enforce_limits: bool,
    lower_limit: f32,
    upper_limit: f32,
}

#[derive(Component)]
struct JointMarker;

#[derive(Component)]
struct JointInspectorPanel;

#[derive(Component)]
struct JointVisibilityButton;

#[derive(Component)]
struct JointVisibilityButtonText;

#[derive(Component)]
struct JointDetailsText;

#[derive(Component, Clone, Copy)]
enum JointControlAction {
    Decrease,
    Reset,
    Increase,
}

#[derive(Resource, Default)]
struct JointSelection {
    selected: Option<Entity>,
}

#[derive(Resource, Default)]
struct JointSelectionGesture {
    press_position: Option<Vec2>,
    max_distance: f32,
}

#[derive(Resource)]
struct JointVisualPalette {
    revolute: Handle<StandardMaterial>,
    fixed: Handle<StandardMaterial>,
    selected: Handle<StandardMaterial>,
}

pub fn instantiate_usd_physics(
    scene: &UsdSceneAsset,
    entities_by_path: &HashMap<String, Entity>,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    if scene.header.rigid_bodies.is_empty()
        && scene.header.colliders.is_empty()
        && scene.header.joints.is_empty()
    {
        info!("USD scene has no physics or joints; geometry-only preview is active");
        return;
    }
    for body in &scene.header.rigid_bodies {
        let Some(entity) = entities_by_path.get(&body.path) else {
            warn!("Missing USD rigid body entity {}", body.path);
            continue;
        };
        commands.entity(*entity).insert((
            RigidBody::Kinematic,
            Mass(body.mass.max(0.0)),
            CenterOfMass(Vec3::from_array(body.center_of_mass)),
            AngularInertia::new_with_local_frame(
                Vec3::from_array(body.diagonal_inertia).max(Vec3::ZERO),
                normalized_quaternion(body.principal_axes),
            ),
            UsdRigidBodyInfo {
                path: body.path.clone(),
                source_dynamic: body.dynamic,
                source_kinematic: body.kinematic,
                mass: body.mass,
            },
        ));
    }

    let marker_mesh = meshes.add(Sphere::new(0.024).mesh().ico(2).unwrap());
    let axis_mesh = meshes.add(Cylinder::new(0.004, 0.11));
    let palette = JointVisualPalette {
        revolute: materials.add(joint_material(REVOLUTE_COLOR)),
        fixed: materials.add(joint_material(FIXED_COLOR)),
        selected: materials.add(joint_material(SELECTED_COLOR)),
    };
    let axis_material = materials.add(joint_material(Color::srgb(0.82, 0.92, 1.0)));

    for source in &scene.header.joints {
        let (Some(body0), Some(body1)) = (
            entities_by_path.get(&source.body0),
            entities_by_path.get(&source.body1),
        ) else {
            warn!(
                "Missing body mapping for USD joint {}: {} -> {}",
                source.path, source.body0, source.body1
            );
            continue;
        };

        let rest_transform = source.rest_child_transform.to_transform();
        commands.entity(*body0).add_child(*body1);

        let axis = normalized_axis(source.axis);
        let rotation0 = normalized_quaternion(source.local_rotation0);
        let rotation1 = normalized_quaternion(source.local_rotation1);
        let initial_angle =
            initial_joint_angle(source, rest_transform.rotation, axis, rotation0, rotation1);
        let constrained_rest_transform = if source.kind == "revolute" {
            solve_child_transform(
                Vec3::from_array(source.local_anchor0),
                rotation0,
                Vec3::from_array(source.local_anchor1),
                rotation1,
                axis,
                initial_angle,
                rest_transform.scale,
            )
        } else {
            rest_transform
        };
        commands.entity(*body1).insert(constrained_rest_transform);
        let marker_material = if source.kind == "revolute" {
            palette.revolute.clone()
        } else {
            palette.fixed.clone()
        };
        let mut joint_entity = commands.spawn((
            Name::new(format!("Joint: {}", source.path)),
            JointMarker,
            Pickable::default(),
            Mesh3d(marker_mesh.clone()),
            MeshMaterial3d(marker_material),
            Transform {
                translation: Vec3::from_array(source.local_anchor0),
                rotation: rotation0,
                ..default()
            },
            UsdJointInfo {
                path: source.path.clone(),
                kind: source.kind.clone(),
                source_enabled: source.enabled,
                body0_path: source.body0.clone(),
                body1_path: source.body1.clone(),
                local_anchor0: Vec3::from_array(source.local_anchor0),
                local_anchor1: Vec3::from_array(source.local_anchor1),
                axis,
                has_limits: source.has_limits,
                lower_limit: source.lower_limit_radians,
                upper_limit: source.upper_limit_radians,
                drive_stiffness: source.drive_stiffness,
                drive_damping: source.drive_damping,
                drive_target: source.drive_target_radians,
                drive_max_force: source.drive_max_force,
                collision_enabled: source.collision_enabled,
                break_force: source.break_force,
                break_torque: source.break_torque,
            },
        ));

        if source.kind == "revolute" {
            let mut joint = RevoluteJoint::new(*body0, *body1)
                .with_hinge_axis(axis)
                .with_local_anchor1(Vec3::from_array(source.local_anchor0))
                .with_local_anchor2(Vec3::from_array(source.local_anchor1))
                .with_local_basis1(rotation0)
                .with_local_basis2(rotation1)
                .with_motor(
                    AngularMotor::new(MotorModel::ForceBased {
                        stiffness: source.drive_stiffness,
                        damping: source.drive_damping,
                    })
                    .with_target_position(source.drive_target_radians)
                    .with_target_velocity(source.drive_target_velocity)
                    .with_max_torque(source.drive_max_force.max(0.0)),
                );
            if source.has_limits {
                joint =
                    joint.with_angle_limits(source.lower_limit_radians, source.upper_limit_radians);
            }
            joint_entity.insert((
                joint,
                KinematicJointController {
                    body: *body1,
                    body_scale: rest_transform.scale,
                    local_anchor0: Vec3::from_array(source.local_anchor0),
                    local_anchor1: Vec3::from_array(source.local_anchor1),
                    local_rotation0: rotation0,
                    local_rotation1: rotation1,
                    axis,
                    initial_angle,
                    target_angle: initial_angle,
                    last_applied_angle: initial_angle,
                    enforce_limits: should_enforce_limits(
                        source.has_limits,
                        source.lower_limit_radians,
                        source.upper_limit_radians,
                        initial_angle,
                    ),
                    lower_limit: source.lower_limit_radians,
                    upper_limit: source.upper_limit_radians,
                },
            ));
        } else {
            joint_entity.insert(
                FixedJoint::new(*body0, *body1)
                    .with_local_anchor1(Vec3::from_array(source.local_anchor0))
                    .with_local_anchor2(Vec3::from_array(source.local_anchor1))
                    .with_local_basis1(rotation0)
                    .with_local_basis2(rotation1),
            );
        }
        if !source.collision_enabled {
            joint_entity.insert(JointCollisionDisabled);
        }
        // Imported joints retain their complete Avian representation, but solver
        // constraints are disabled while the transform-authoritative preview is active.
        joint_entity.insert(JointDisabled);
        let joint_id = joint_entity.id();
        commands.entity(*body0).add_child(joint_id);
        commands.entity(joint_id).with_child((
            Name::new("JointAxis"),
            Pickable::IGNORE,
            Mesh3d(axis_mesh.clone()),
            MeshMaterial3d(axis_material.clone()),
            Transform::from_rotation(Quat::from_rotation_arc(Vec3::Y, axis)),
        ));
    }
    commands.insert_resource(palette);
    info!(
        "Instantiated {} kinematic USD rigid bodies and {} joints without colliders",
        scene.header.rigid_bodies.len(),
        scene.header.joints.len(),
    );
    info!(
        "Preserved {} USD collider definitions as inactive metadata",
        scene.header.colliders.len()
    );
    info!(
        "Stable kinematic preview active: Avian joint solving and physics-to-transform writeback are disabled"
    );
}

fn joint_material(color: Color) -> StandardMaterial {
    StandardMaterial {
        base_color: color,
        emissive: LinearRgba::from(color) * 2.5,
        unlit: true,
        ..default()
    }
}

fn setup_joint_ui(mut commands: Commands) {
    commands
        .spawn((
            Name::new("JointVisibilityButton"),
            JointVisibilityButton,
            Button,
            Node {
                position_type: PositionType::Absolute,
                top: px(14),
                right: px(430),
                padding: UiRect::axes(px(10), px(5)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(5)),
                ..default()
            },
            BackgroundColor(Color::srgb(0.07, 0.1, 0.14)),
            BorderColor::all(Color::srgb(0.2, 0.75, 0.86)),
            GlobalZIndex(30),
        ))
        .with_child((
            JointVisibilityButtonText,
            Text::new("Joints: ON  [J]"),
            TextFont::from_font_size(11.0),
            TextColor(Color::srgb(0.74, 0.94, 1.0)),
        ));

    commands
        .spawn((
            Name::new("JointInspectorPanel"),
            JointInspectorPanel,
            Visibility::Visible,
            Node {
                position_type: PositionType::Absolute,
                left: px(14),
                bottom: px(14),
                width: px(430),
                flex_direction: FlexDirection::Column,
                row_gap: px(5),
                padding: UiRect::all(px(11)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(PANEL_COLOR),
            BorderColor::all(BORDER_COLOR),
            GlobalZIndex(20),
        ))
        .with_children(|panel| {
            panel.spawn((
                Text::new("USD PHYSICS / JOINTS"),
                TextFont::from_font_size(15.0),
                TextColor(Color::srgb(0.88, 0.94, 1.0)),
            ));
            panel.spawn((
                JointDetailsText,
                Text::new(no_joint_text()),
                TextFont::from_font_size(11.0),
                TextColor(Color::srgb(0.68, 0.76, 0.84)),
            ));
            panel
                .spawn((
                    Node {
                        column_gap: px(6),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .with_children(|row| {
                    for (label, action) in [
                        ("-5°", JointControlAction::Decrease),
                        ("Reset", JointControlAction::Reset),
                        ("+5°", JointControlAction::Increase),
                    ] {
                        row.spawn((
                            Button,
                            action,
                            Node {
                                padding: UiRect::axes(px(10), px(4)),
                                border: UiRect::all(px(1)),
                                border_radius: BorderRadius::all(px(4)),
                                ..default()
                            },
                            BackgroundColor(Color::srgb(0.09, 0.12, 0.16)),
                            BorderColor::all(Color::srgb(0.26, 0.34, 0.43)),
                        ))
                        .with_child((
                            Text::new(label),
                            TextFont::from_font_size(10.0),
                            TextColor(Color::srgb(0.8, 0.88, 0.95)),
                        ));
                    }
                });
            panel.spawn((
                Text::new("Click marker | ,/.: cycle | -/=: target -/+5° | R: reset"),
                TextFont::from_font_size(10.0),
                TextColor(Color::srgb(0.47, 0.58, 0.67)),
            ));
        });
}

fn toggle_joint_debug_visibility(
    keyboard: Res<ButtonInput<KeyCode>>,
    button: Query<&Interaction, (With<JointVisibilityButton>, Changed<Interaction>)>,
    mut state: ResMut<JointDebugState>,
    mut markers: Query<&mut Visibility, With<JointMarker>>,
    mut panels: Query<&mut Visibility, (With<JointInspectorPanel>, Without<JointMarker>)>,
    mut labels: Query<&mut Text, With<JointVisibilityButtonText>>,
    mut selection: ResMut<JointSelection>,
) {
    let button_pressed = button
        .iter()
        .any(|interaction| *interaction == Interaction::Pressed);
    if !keyboard.just_pressed(KeyCode::KeyJ) && !button_pressed {
        return;
    }
    state.visible = !state.visible;
    let visibility = if state.visible {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    for mut marker_visibility in &mut markers {
        *marker_visibility = visibility;
    }
    for mut panel_visibility in &mut panels {
        *panel_visibility = visibility;
    }
    if !state.visible {
        selection.selected = None;
    }
    if let Ok(mut label) = labels.single_mut() {
        label.0 = if state.visible {
            "Joints: ON  [J]"
        } else {
            "Joints: OFF [J]"
        }
        .to_string();
    }
}

fn clear_joint_selection_on_import_start(
    import_state: Res<DynamicUsdImportState>,
    mut gesture: ResMut<JointSelectionGesture>,
    mut selection: ResMut<JointSelection>,
) {
    if import_state.is_changed() && import_state.phase != DynamicLoadPhase::Ready {
        gesture.press_position = None;
        gesture.max_distance = 0.0;
        selection.selected = None;
    }
}

fn select_joint_from_pointer(
    buttons: Res<ButtonInput<MouseButton>>,
    import_state: Res<DynamicUsdImportState>,
    windows: Query<&Window, With<PrimaryWindow>>,
    pointers: Query<(&PointerId, &PointerInteraction)>,
    joints: Query<(), With<UsdJointInfo>>,
    ui_nodes: Query<(), With<Node>>,
    mut gesture: ResMut<JointSelectionGesture>,
    mut selection: ResMut<JointSelection>,
) {
    if !import_state.is_ready() {
        gesture.press_position = None;
        gesture.max_distance = 0.0;
        return;
    }
    let Ok(window) = windows.single() else {
        return;
    };
    let cursor_position = window.cursor_position();
    if buttons.just_pressed(MouseButton::Left) {
        gesture.press_position = cursor_position;
        gesture.max_distance = 0.0;
    }
    if buttons.pressed(MouseButton::Left)
        && let (Some(start), Some(current)) = (gesture.press_position, cursor_position)
    {
        gesture.max_distance = gesture.max_distance.max(start.distance(current));
    }
    if !buttons.just_released(MouseButton::Left) {
        return;
    }
    let was_click =
        gesture.press_position.is_some() && gesture.max_distance <= CLICK_DRAG_THRESHOLD;
    gesture.press_position = None;
    gesture.max_distance = 0.0;
    if !was_click {
        return;
    }
    let nearest_hit = pointers
        .iter()
        .find(|(pointer_id, _)| pointer_id.is_mouse())
        .and_then(|(_, interaction)| interaction.get_nearest_hit())
        .map(|(entity, _)| *entity);
    match nearest_hit {
        Some(entity) if joints.contains(entity) => selection.selected = Some(entity),
        Some(entity) if ui_nodes.contains(entity) => {}
        _ => selection.selected = None,
    }
}

fn select_joint_from_keyboard(
    keyboard: Res<ButtonInput<KeyCode>>,
    import_state: Res<DynamicUsdImportState>,
    debug_state: Res<JointDebugState>,
    joints: Query<(Entity, &UsdJointInfo)>,
    mut selection: ResMut<JointSelection>,
) {
    if !import_state.is_ready() || !debug_state.visible {
        return;
    }
    if keyboard.just_pressed(KeyCode::Escape) {
        selection.selected = None;
        return;
    }
    let step = if keyboard.just_pressed(KeyCode::Period) {
        1
    } else if keyboard.just_pressed(KeyCode::Comma) {
        -1
    } else {
        return;
    };
    let mut candidates = joints.iter().collect::<Vec<_>>();
    candidates.sort_by(|(_, left), (_, right)| left.path.cmp(&right.path));
    if candidates.is_empty() {
        return;
    }
    let current = selection
        .selected
        .and_then(|selected| {
            candidates
                .iter()
                .position(|(entity, _)| *entity == selected)
        })
        .unwrap_or_else(|| if step > 0 { candidates.len() - 1 } else { 0 });
    let next = if step > 0 {
        (current + 1) % candidates.len()
    } else {
        (current + candidates.len() - 1) % candidates.len()
    };
    selection.selected = Some(candidates[next].0);
}

fn control_selected_joint(
    keyboard: Res<ButtonInput<KeyCode>>,
    import_state: Res<DynamicUsdImportState>,
    selection: Res<JointSelection>,
    buttons: Query<(&Interaction, &JointControlAction), Changed<Interaction>>,
    mut controllers: Query<&mut KinematicJointController>,
) {
    if !import_state.is_ready() {
        return;
    }
    let Some(selected) = selection.selected else {
        return;
    };
    let Ok(mut controller) = controllers.get_mut(selected) else {
        return;
    };
    let button_action = buttons
        .iter()
        .find(|(interaction, _)| **interaction == Interaction::Pressed)
        .map(|(_, action)| *action);
    let requested = match button_action {
        Some(JointControlAction::Decrease) => Some(controller.target_angle - ANGLE_STEP_RADIANS),
        Some(JointControlAction::Increase) => Some(controller.target_angle + ANGLE_STEP_RADIANS),
        Some(JointControlAction::Reset) => Some(controller.initial_angle),
        None if keyboard.just_pressed(KeyCode::Minus) => {
            Some(controller.target_angle - ANGLE_STEP_RADIANS)
        }
        None if keyboard.just_pressed(KeyCode::Equal) => {
            Some(controller.target_angle + ANGLE_STEP_RADIANS)
        }
        None if keyboard.just_pressed(KeyCode::KeyR) => Some(controller.initial_angle),
        None => None,
    };
    let Some(mut target) = requested else {
        return;
    };
    if controller.enforce_limits {
        target = target.clamp(controller.lower_limit, controller.upper_limit);
    }
    controller.target_angle = target;
}

fn apply_kinematic_joint_targets(
    import_state: Res<DynamicUsdImportState>,
    mut controllers: Query<&mut KinematicJointController>,
    mut transforms: Query<&mut Transform, With<UsdRigidBodyInfo>>,
) {
    if !import_state.is_ready() {
        return;
    }
    for mut controller in &mut controllers {
        if (controller.target_angle - controller.last_applied_angle).abs() <= f32::EPSILON {
            continue;
        }
        let Ok(mut transform) = transforms.get_mut(controller.body) else {
            continue;
        };
        *transform = solve_child_transform(
            controller.local_anchor0,
            controller.local_rotation0,
            controller.local_anchor1,
            controller.local_rotation1,
            controller.axis,
            controller.target_angle,
            controller.body_scale,
        );
        controller.last_applied_angle = controller.target_angle;
    }
}

fn update_joint_visuals(
    selection: Res<JointSelection>,
    palette: Option<Res<JointVisualPalette>>,
    mut joints: Query<(Entity, &UsdJointInfo, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    if !selection.is_changed() {
        return;
    }
    let Some(palette) = palette else {
        return;
    };
    for (entity, info, mut material) in &mut joints {
        material.0 = if selection.selected == Some(entity) {
            palette.selected.clone()
        } else if info.kind == "revolute" {
            palette.revolute.clone()
        } else {
            palette.fixed.clone()
        };
    }
}

fn update_joint_ui(
    selection: Res<JointSelection>,
    joints: Query<(&UsdJointInfo, Option<&KinematicJointController>)>,
    bodies: Query<&UsdRigidBodyInfo>,
    mut details: Query<&mut Text, With<JointDetailsText>>,
) {
    let Ok(mut text) = details.single_mut() else {
        return;
    };
    let Some(selected) = selection.selected else {
        text.0 = no_joint_text();
        return;
    };
    let Ok((joint, controller)) = joints.get(selected) else {
        text.0 = no_joint_text();
        return;
    };
    let body_count = bodies.iter().count();
    let controlled_body = bodies
        .iter()
        .find(|body| body.path == joint.body1_path)
        .map(|body| {
            format!(
                "mass {:.3} kg | USD dynamic={} kinematic={}",
                body.mass, body.source_dynamic, body.source_kinematic
            )
        })
        .unwrap_or_else(|| "metadata unavailable".to_string());
    let limits = if joint.has_limits {
        let imported_limits = format!(
            "{:.1}° .. {:.1}°",
            joint.lower_limit.to_degrees(),
            joint.upper_limit.to_degrees()
        );
        if controller.is_some_and(|value| !value.enforce_limits) {
            format!("{imported_limits} (display only at imported rest)")
        } else {
            imported_limits
        }
    } else {
        "none".to_string()
    };
    let current = controller
        .map(|value| {
            format!(
                "{:.1}° (offset {:+.1}°)",
                value.target_angle.to_degrees(),
                (value.target_angle - value.initial_angle).to_degrees()
            )
        })
        .unwrap_or_else(|| "fixed".to_string());
    text.0 = format!(
        "Joint prim: {}\n\
         Type: USD {} -> Avian {}\n\
         Body 0: {}\n\
         Body 1: {}\n\
         Axis: [{:.2}, {:.2}, {:.2}] | Limits: {}\n\
         Target: {} | USD drive: {:.1}°\n\
         Stiffness: {:.3} | Damping: {:.3} | Max torque: {:.2}\n\
         Collision: {} | Break force/torque: {:.2} / {:.2}\n\
         Anchors: [{:.3}, {:.3}, {:.3}] / [{:.3}, {:.3}, {:.3}]\n\
         Controlled body: {}\n\
         Runtime: {} kinematic bodies | no colliders\n\
         Solver: disabled for stable kinematic preview | USD enabled: {}",
        joint.path,
        joint.kind,
        joint.kind,
        joint.body0_path,
        joint.body1_path,
        joint.axis.x,
        joint.axis.y,
        joint.axis.z,
        limits,
        current,
        joint.drive_target.to_degrees(),
        joint.drive_stiffness,
        joint.drive_damping,
        joint.drive_max_force,
        if joint.collision_enabled {
            "enabled"
        } else {
            "disabled"
        },
        joint.break_force,
        joint.break_torque,
        joint.local_anchor0.x,
        joint.local_anchor0.y,
        joint.local_anchor0.z,
        joint.local_anchor1.x,
        joint.local_anchor1.y,
        joint.local_anchor1.z,
        controlled_body,
        body_count,
        joint.source_enabled,
    );
}

fn initial_joint_angle(
    source: &UsdJointData,
    rest_rotation: Quat,
    axis: Vec3,
    rotation0: Quat,
    rotation1: Quat,
) -> f32 {
    let relative_frames = rotation0.conjugate() * rest_rotation * rotation1;
    let vector = Vec3::new(relative_frames.x, relative_frames.y, relative_frames.z);
    let mut angle = 2.0 * vector.dot(axis).atan2(relative_frames.w);
    if source.has_limits {
        let candidates = [angle - TAU, angle, angle + TAU];
        if let Some(candidate) = candidates.into_iter().find(|candidate| {
            *candidate >= source.lower_limit_radians && *candidate <= source.upper_limit_radians
        }) {
            angle = candidate;
        }
    }
    angle
}

fn normalized_axis(value: [f32; 3]) -> Vec3 {
    Vec3::from_array(value).try_normalize().unwrap_or(Vec3::Z)
}

fn should_enforce_limits(has_limits: bool, lower: f32, upper: f32, initial: f32) -> bool {
    has_limits && initial >= lower && initial <= upper
}

fn normalized_quaternion(value: [f32; 4]) -> Quat {
    let quaternion = Quat::from_array(value);
    if quaternion.is_finite() && quaternion.length_squared() > 1.0e-12 {
        quaternion.normalize()
    } else {
        Quat::IDENTITY
    }
}

fn solve_child_transform(
    local_anchor0: Vec3,
    local_rotation0: Quat,
    local_anchor1: Vec3,
    local_rotation1: Quat,
    axis: Vec3,
    angle: f32,
    body_scale: Vec3,
) -> Transform {
    let joint_rotation = Quat::from_axis_angle(axis, angle);
    let body_rotation =
        (local_rotation0 * joint_rotation * local_rotation1.conjugate()).normalize();
    let scaled_child_anchor = body_scale * local_anchor1;
    Transform {
        translation: local_anchor0 - body_rotation * scaled_child_anchor,
        rotation: body_rotation,
        scale: body_scale,
    }
}

fn no_joint_text() -> String {
    "No joint selected or this USD has no supported joints.\nCyan: revolute | orange: fixed | magenta: selected\nGeometry-only USD files remain fully renderable and selectable."
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinematic_rotation_keeps_the_joint_pivot_fixed() {
        let anchor0 = Vec3::new(1.0, 0.0, 0.0);
        let anchor1 = Vec3::new(-1.0, 0.0, 0.0);
        let transform = solve_child_transform(
            anchor0,
            Quat::IDENTITY,
            anchor1,
            Quat::IDENTITY,
            Vec3::Z,
            90.0_f32.to_radians(),
            Vec3::ONE,
        );
        let child_anchor_in_parent =
            transform.translation + transform.rotation * (transform.scale * anchor1);
        assert!(child_anchor_in_parent.abs_diff_eq(anchor0, 1.0e-5));
        assert!(
            transform
                .translation
                .abs_diff_eq(Vec3::new(1.0, 1.0, 0.0), 1.0e-5)
        );
    }

    #[test]
    fn joint_frames_reconstruct_the_imported_rest_transform() {
        let anchor0 = Vec3::new(0.0, 0.0, -0.0955);
        let anchor1 = Vec3::ZERO;
        let rotation0 = Quat::from_rotation_y(20.0_f32.to_radians());
        let rotation1 = Quat::from_rotation_y(-10.0_f32.to_radians());
        let angle = -30.0_f32.to_radians();
        let transform = solve_child_transform(
            anchor0,
            rotation0,
            anchor1,
            rotation1,
            Vec3::Y,
            angle,
            Vec3::ONE,
        );
        let child_anchor_in_parent =
            transform.translation + transform.rotation * (transform.scale * anchor1);
        assert!(child_anchor_in_parent.abs_diff_eq(anchor0, 1.0e-5));
        let relative_joint_rotation = rotation0.conjugate() * transform.rotation * rotation1;
        assert!(relative_joint_rotation.abs_diff_eq(Quat::from_rotation_y(angle), 1.0e-5));
    }

    #[test]
    fn normalized_axis_has_a_safe_fallback() {
        assert_eq!(normalized_axis([0.0, 0.0, 0.0]), Vec3::Z);
        assert!(normalized_axis([2.0, 0.0, 0.0]).abs_diff_eq(Vec3::X, 1.0e-6));
    }

    #[test]
    fn limits_outside_the_imported_pose_do_not_cause_a_control_jump() {
        assert!(!should_enforce_limits(
            true,
            -156.0_f32.to_radians(),
            -48.0_f32.to_radians(),
            0.0,
        ));
        assert!(should_enforce_limits(
            true,
            -60.0_f32.to_radians(),
            60.0_f32.to_radians(),
            0.0,
        ));
    }

    #[test]
    fn stable_preview_uses_one_way_transform_sync() {
        let config = stable_kinematic_preview_config();
        assert!(config.transform_to_position);
        assert!(!config.position_to_transform);
        assert!(config.propagate_before_physics);
    }
}
