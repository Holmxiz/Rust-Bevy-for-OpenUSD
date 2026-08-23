use bevy::{
    ecs::hierarchy::ChildSpawnerCommands,
    light::Skybox,
    picking::hover::Hovered,
    prelude::*,
    ui_widgets::{
        Slider, SliderDragState, SliderPrecision, SliderRange, SliderStep, SliderThumb,
        SliderValue, TrackClick, observe, slider_self_update,
    },
};
use bevy_panorbit_camera::PanOrbitCamera;

const PANEL_COLOR: Color = Color::srgba(0.035, 0.045, 0.06, 0.94);
const BUTTON_COLOR: Color = Color::srgb(0.10, 0.13, 0.17);
const BUTTON_HOVER_COLOR: Color = Color::srgb(0.16, 0.21, 0.27);
const BUTTON_SELECTED_COLOR: Color = Color::srgb(0.04, 0.48, 0.58);
const BORDER_COLOR: Color = Color::srgb(0.25, 0.31, 0.38);
const BORDER_SELECTED_COLOR: Color = Color::srgb(0.24, 0.88, 0.94);
const SLIDER_TRACK_COLOR: Color = Color::srgb(0.12, 0.17, 0.22);
const SLIDER_THUMB_COLOR: Color = Color::srgb(0.10, 0.72, 0.82);

pub struct SceneControlsPlugin;

impl Plugin for SceneControlsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SceneAppearance>()
            .insert_resource(GlobalAmbientLight {
                color: Color::WHITE,
                brightness: 8.0,
                ..default()
            })
            .add_systems(Startup, setup_controls_panel)
            .add_systems(
                Update,
                (
                    handle_preset_buttons,
                    handle_light_sliders,
                    apply_scene_appearance,
                    update_preset_button_styles,
                    update_light_slider_visuals,
                    update_light_slider_labels,
                    suspend_orbit_camera_while_dragging,
                )
                    .chain(),
            );
    }
}

#[derive(Component)]
pub struct KeyLight;

#[derive(Component)]
pub struct FillLight;

#[derive(Component)]
pub struct EnvironmentGround;

#[derive(Component)]
pub struct SceneCamera;

#[derive(Resource, Clone)]
pub struct HdriEnvironment {
    diffuse_map: Handle<Image>,
    specular_map: Handle<Image>,
}

impl HdriEnvironment {
    pub fn load(asset_server: &AssetServer) -> Self {
        Self {
            diffuse_map: asset_server.load("environment_maps/pisa_diffuse_rgb9e5_zstd.ktx2"),
            specular_map: asset_server.load("environment_maps/pisa_specular_rgb9e5_zstd.ktx2"),
        }
    }

    pub fn environment_light(&self, intensity: f32) -> EnvironmentMapLight {
        EnvironmentMapLight {
            diffuse_map: self.diffuse_map.clone(),
            specular_map: self.specular_map.clone(),
            intensity,
            ..default()
        }
    }

    pub fn skybox(&self, brightness: f32) -> Skybox {
        Skybox {
            image: Some(self.specular_map.clone()),
            brightness,
            ..default()
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq)]
struct SceneAppearance {
    lighting: LightingPreset,
    environment: EnvironmentPreset,
    background: BackgroundPreset,
    light_intensity_scale: f32,
    light_position_degrees: f32,
}

impl Default for SceneAppearance {
    fn default() -> Self {
        Self {
            lighting: LightingPreset::Studio,
            environment: EnvironmentPreset::Showroom,
            background: BackgroundPreset::Sky,
            light_intensity_scale: 1.0,
            light_position_degrees: 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LightingPreset {
    Studio,
    Sun,
    Warm,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnvironmentPreset {
    Showroom,
    Outdoor,
    Night,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackgroundPreset {
    Dark,
    Sky,
    Gray,
}

#[derive(Component, Clone, Copy, Debug)]
enum PresetButton {
    Lighting(LightingPreset),
    Environment(EnvironmentPreset),
    Background(BackgroundPreset),
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
enum LightSlider {
    Intensity,
    Position,
}

#[derive(Component)]
struct LightSliderThumb;

#[derive(Component)]
struct LightSliderValueLabel(LightSlider);

impl PresetButton {
    fn select(self, appearance: &mut SceneAppearance) {
        match self {
            Self::Lighting(value) => appearance.lighting = value,
            Self::Environment(value) => appearance.environment = value,
            Self::Background(value) => appearance.background = value,
        }
    }

    fn is_selected(self, appearance: &SceneAppearance) -> bool {
        match self {
            Self::Lighting(value) => appearance.lighting == value,
            Self::Environment(value) => appearance.environment == value,
            Self::Background(value) => appearance.background == value,
        }
    }
}

fn setup_controls_panel(mut commands: Commands) {
    let appearance = SceneAppearance::default();
    commands
        .spawn((
            Name::new("SceneControlsPanel"),
            Node {
                position_type: PositionType::Absolute,
                top: px(14),
                right: px(14),
                width: px(250),
                flex_direction: FlexDirection::Column,
                row_gap: px(5),
                padding: UiRect::all(px(8)),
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
                Text::new("SCENE"),
                TextFont::from_font_size(13.0),
                TextColor(Color::srgb(0.88, 0.94, 1.0)),
            ));
            panel.spawn((
                Text::new("Choose preset  •  Drag sliders"),
                TextFont::from_font_size(9.0),
                TextColor(Color::srgb(0.58, 0.66, 0.74)),
            ));

            spawn_section(
                panel,
                "LIGHT",
                &[
                    ("Studio", PresetButton::Lighting(LightingPreset::Studio)),
                    ("Sun", PresetButton::Lighting(LightingPreset::Sun)),
                    ("Warm", PresetButton::Lighting(LightingPreset::Warm)),
                ],
                &appearance,
            );
            spawn_light_slider(panel, "POWER", LightSlider::Intensity, 20.0, 200.0, 100.0);
            spawn_light_slider(panel, "ANGLE", LightSlider::Position, -180.0, 180.0, 0.0);
            spawn_section(
                panel,
                "ENV",
                &[
                    (
                        "Showroom",
                        PresetButton::Environment(EnvironmentPreset::Showroom),
                    ),
                    (
                        "Outdoor",
                        PresetButton::Environment(EnvironmentPreset::Outdoor),
                    ),
                    ("Night", PresetButton::Environment(EnvironmentPreset::Night)),
                ],
                &appearance,
            );
            spawn_section(
                panel,
                "BG",
                &[
                    ("Sky", PresetButton::Background(BackgroundPreset::Sky)),
                    ("Dark", PresetButton::Background(BackgroundPreset::Dark)),
                    ("Gray", PresetButton::Background(BackgroundPreset::Gray)),
                ],
                &appearance,
            );
        });
}

fn spawn_section(
    panel: &mut ChildSpawnerCommands,
    title: &str,
    options: &[(&str, PresetButton)],
    appearance: &SceneAppearance,
) {
    panel
        .spawn(Node {
            flex_direction: FlexDirection::Column,
            row_gap: px(3),
            ..default()
        })
        .with_children(|section| {
            section.spawn((
                Text::new(title),
                TextFont::from_font_size(9.0),
                TextColor(Color::srgb(0.52, 0.62, 0.71)),
            ));
            section
                .spawn(Node {
                    width: percent(100),
                    column_gap: px(4),
                    ..default()
                })
                .with_children(|row| {
                    for (label, preset) in options {
                        let selected = preset.is_selected(appearance);
                        row.spawn((
                            Button,
                            *preset,
                            Node {
                                height: px(22),
                                flex_grow: 1.0,
                                flex_basis: px(0),
                                justify_content: JustifyContent::Center,
                                align_items: AlignItems::Center,
                                border: UiRect::all(px(1)),
                                border_radius: BorderRadius::all(px(4)),
                                ..default()
                            },
                            BackgroundColor(if selected {
                                BUTTON_SELECTED_COLOR
                            } else {
                                BUTTON_COLOR
                            }),
                            BorderColor::all(if selected {
                                BORDER_SELECTED_COLOR
                            } else {
                                BORDER_COLOR
                            }),
                            children![(
                                Text::new(*label),
                                TextFont::from_font_size(10.0),
                                TextColor(Color::WHITE),
                            )],
                        ));
                    }
                });
        });
}

fn spawn_light_slider(
    panel: &mut ChildSpawnerCommands,
    title: &str,
    kind: LightSlider,
    min: f32,
    max: f32,
    value: f32,
) {
    panel
        .spawn(Node {
            width: percent(100),
            flex_direction: FlexDirection::Column,
            row_gap: px(3),
            ..default()
        })
        .with_children(|section| {
            section
                .spawn(Node {
                    width: percent(100),
                    justify_content: JustifyContent::SpaceBetween,
                    ..default()
                })
                .with_children(|header| {
                    header.spawn((
                        Text::new(title),
                        TextFont::from_font_size(9.0),
                        TextColor(Color::srgb(0.52, 0.62, 0.71)),
                    ));
                    header.spawn((
                        LightSliderValueLabel(kind),
                        Text::new(format_slider_value(kind, value)),
                        TextFont::from_font_size(9.0),
                        TextColor(Color::srgb(0.70, 0.86, 0.92)),
                    ));
                });

            section
                .spawn((
                    Name::new(title.to_string()),
                    kind,
                    Hovered::default(),
                    Slider {
                        track_click: TrackClick::Snap,
                        ..default()
                    },
                    SliderValue(value),
                    SliderRange::new(min, max),
                    SliderStep(1.0),
                    SliderPrecision(0),
                    Node {
                        width: percent(100),
                        height: px(11),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    },
                    observe(slider_self_update),
                ))
                .with_children(|slider| {
                    slider.spawn((
                        Node {
                            position_type: PositionType::Absolute,
                            left: px(0),
                            right: px(0),
                            height: px(3),
                            border_radius: BorderRadius::MAX,
                            ..default()
                        },
                        BackgroundColor(SLIDER_TRACK_COLOR),
                    ));
                    slider
                        .spawn(Node {
                            position_type: PositionType::Absolute,
                            left: px(0),
                            right: px(10),
                            top: px(0),
                            bottom: px(0),
                            ..default()
                        })
                        .with_children(|travel| {
                            travel.spawn((
                                LightSliderThumb,
                                SliderThumb,
                                Node {
                                    position_type: PositionType::Absolute,
                                    left: percent(0),
                                    width: px(10),
                                    height: px(10),
                                    border_radius: BorderRadius::MAX,
                                    ..default()
                                },
                                BackgroundColor(SLIDER_THUMB_COLOR),
                            ));
                        });
                });
        });
}

fn format_slider_value(kind: LightSlider, value: f32) -> String {
    match kind {
        LightSlider::Intensity => format!("{value:.0}%"),
        LightSlider::Position => {
            let normalized = if value.abs() < 0.5 { 0.0 } else { value };
            format!("{normalized:.0} deg")
        }
    }
}

fn handle_preset_buttons(
    interactions: Query<(&Interaction, &PresetButton), (Changed<Interaction>, With<Button>)>,
    mut appearance: ResMut<SceneAppearance>,
) {
    for (interaction, preset) in &interactions {
        if *interaction == Interaction::Pressed {
            preset.select(&mut appearance);
        }
    }
}

fn handle_light_sliders(
    sliders: Query<(&LightSlider, &SliderValue), Changed<SliderValue>>,
    mut appearance: ResMut<SceneAppearance>,
) {
    for (kind, value) in &sliders {
        match kind {
            LightSlider::Intensity => appearance.light_intensity_scale = value.0 / 100.0,
            LightSlider::Position => appearance.light_position_degrees = value.0,
        }
    }
}

fn update_preset_button_styles(
    appearance: Res<SceneAppearance>,
    mut buttons: Query<(
        &Interaction,
        &PresetButton,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
) {
    for (interaction, preset, mut background, mut border) in &mut buttons {
        let selected = preset.is_selected(&appearance);
        background.0 = if selected {
            BUTTON_SELECTED_COLOR
        } else if *interaction == Interaction::Hovered {
            BUTTON_HOVER_COLOR
        } else {
            BUTTON_COLOR
        };
        *border = BorderColor::all(if selected {
            BORDER_SELECTED_COLOR
        } else {
            BORDER_COLOR
        });
    }
}

fn apply_scene_appearance(
    appearance: Res<SceneAppearance>,
    hdri: Res<HdriEnvironment>,
    mut clear_color: ResMut<ClearColor>,
    mut ambient_light: ResMut<GlobalAmbientLight>,
    mut key_light: Query<
        (&mut DirectionalLight, &mut Transform),
        (With<KeyLight>, Without<FillLight>),
    >,
    mut fill_light: Query<(&mut PointLight, &mut Transform), (With<FillLight>, Without<KeyLight>)>,
    ground: Query<&MeshMaterial3d<StandardMaterial>, With<EnvironmentGround>>,
    mut camera_environment: Query<(&mut Skybox, &mut EnvironmentMapLight), With<SceneCamera>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !appearance.is_changed() && !hdri.is_changed() {
        return;
    }

    let position_rotation = Quat::from_rotation_y(appearance.light_position_degrees.to_radians());

    if let Ok((mut light, mut transform)) = key_light.single_mut() {
        let base_rotation = match appearance.lighting {
            LightingPreset::Studio => {
                light.color = Color::WHITE;
                light.illuminance = 18_000.0 * appearance.light_intensity_scale;
                Quat::from_euler(EulerRot::XYZ, -0.85, -0.55, -0.25)
            }
            LightingPreset::Sun => {
                light.color = Color::srgb(1.0, 0.94, 0.82);
                light.illuminance = 52_000.0 * appearance.light_intensity_scale;
                Quat::from_euler(EulerRot::XYZ, -0.62, -0.30, -0.08)
            }
            LightingPreset::Warm => {
                light.color = Color::srgb(1.0, 0.68, 0.42);
                light.illuminance = 14_000.0 * appearance.light_intensity_scale;
                Quat::from_euler(EulerRot::XYZ, -0.95, 0.42, 0.28)
            }
        };
        transform.rotation = position_rotation * base_rotation;
    }

    if let Ok((mut light, mut transform)) = fill_light.single_mut() {
        let base_position = match appearance.lighting {
            LightingPreset::Studio => {
                light.color = Color::srgb(0.45, 0.62, 1.0);
                light.intensity = 40_000.0 * appearance.light_intensity_scale;
                Vec3::new(-2.0, 1.4, -1.5)
            }
            LightingPreset::Sun => {
                light.color = Color::srgb(0.68, 0.80, 1.0);
                light.intensity = 12_000.0 * appearance.light_intensity_scale;
                Vec3::new(-2.5, 2.2, -2.0)
            }
            LightingPreset::Warm => {
                light.color = Color::srgb(1.0, 0.32, 0.12);
                light.intensity = 58_000.0 * appearance.light_intensity_scale;
                Vec3::new(-1.7, 0.7, 1.6)
            }
        };
        transform.translation = position_rotation * base_position;
    }

    let (
        ambient_color,
        ambient_brightness,
        environment_intensity,
        ground_color,
        ground_roughness,
        ground_metallic,
    ) = match appearance.environment {
        EnvironmentPreset::Showroom => (
            Color::WHITE,
            8.0,
            250.0,
            Color::linear_rgb(0.055, 0.065, 0.08),
            0.88,
            0.0,
        ),
        EnvironmentPreset::Outdoor => (
            Color::srgb(0.58, 0.72, 1.0),
            12.0,
            520.0,
            Color::linear_rgb(0.07, 0.12, 0.055),
            0.98,
            0.0,
        ),
        EnvironmentPreset::Night => (
            Color::srgb(0.16, 0.26, 0.62),
            2.0,
            90.0,
            Color::linear_rgb(0.012, 0.018, 0.035),
            0.82,
            0.12,
        ),
    };
    ambient_light.color = ambient_color;
    ambient_light.brightness = ambient_brightness;
    if let Ok(ground_material) = ground.single()
        && let Some(mut material) = materials.get_mut(&ground_material.0)
    {
        material.base_color = ground_color;
        material.perceptual_roughness = ground_roughness;
        material.metallic = ground_metallic;
    }

    if let Ok((mut skybox, mut environment_map)) = camera_environment.single_mut() {
        environment_map.diffuse_map = hdri.diffuse_map.clone();
        environment_map.specular_map = hdri.specular_map.clone();
        environment_map.intensity = environment_intensity;
        skybox.image = match appearance.background {
            BackgroundPreset::Sky => Some(hdri.specular_map.clone()),
            BackgroundPreset::Dark | BackgroundPreset::Gray => None,
        };
        skybox.brightness = 350.0;
    }

    clear_color.0 = match appearance.background {
        BackgroundPreset::Dark => Color::srgb(0.018, 0.022, 0.03),
        BackgroundPreset::Sky => Color::srgb(0.08, 0.12, 0.18),
        BackgroundPreset::Gray => Color::srgb(0.17, 0.18, 0.20),
    };
}

fn update_light_slider_visuals(
    sliders: Query<
        (
            Entity,
            &SliderValue,
            &SliderRange,
            &Hovered,
            &SliderDragState,
        ),
        (
            Or<(
                Changed<SliderValue>,
                Changed<Hovered>,
                Changed<SliderDragState>,
            )>,
            With<LightSlider>,
        ),
    >,
    children: Query<&Children>,
    mut thumbs: Query<
        (&mut Node, &mut BackgroundColor),
        (With<LightSliderThumb>, Without<LightSlider>),
    >,
) {
    for (slider_entity, value, range, hovered, drag_state) in &sliders {
        for child in children.iter_descendants(slider_entity) {
            if let Ok((mut node, mut background)) = thumbs.get_mut(child) {
                node.left = percent(range.thumb_position(value.0) * 100.0);
                background.0 = if hovered.0 || drag_state.dragging {
                    SLIDER_THUMB_COLOR.lighter(0.25)
                } else {
                    SLIDER_THUMB_COLOR
                };
            }
        }
    }
}

fn update_light_slider_labels(
    sliders: Query<(&LightSlider, &SliderValue), Changed<SliderValue>>,
    mut labels: Query<(&LightSliderValueLabel, &mut Text)>,
) {
    for (kind, value) in &sliders {
        for (label, mut text) in &mut labels {
            if label.0 == *kind {
                text.0 = format_slider_value(*kind, value.0);
            }
        }
    }
}

fn suspend_orbit_camera_while_dragging(
    sliders: Query<&SliderDragState, With<LightSlider>>,
    mut cameras: Query<&mut PanOrbitCamera, With<SceneCamera>>,
) {
    let slider_is_dragging = sliders.iter().any(|state| state.dragging);
    for mut camera in &mut cameras {
        camera.enabled = !slider_is_dragging;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_buttons_update_only_their_own_group() {
        let mut appearance = SceneAppearance::default();

        PresetButton::Lighting(LightingPreset::Sun).select(&mut appearance);
        assert_eq!(appearance.lighting, LightingPreset::Sun);
        assert_eq!(appearance.environment, EnvironmentPreset::Showroom);
        assert_eq!(appearance.background, BackgroundPreset::Sky);
        assert_eq!(appearance.light_intensity_scale, 1.0);
        assert_eq!(appearance.light_position_degrees, 0.0);

        PresetButton::Environment(EnvironmentPreset::Outdoor).select(&mut appearance);
        assert_eq!(appearance.lighting, LightingPreset::Sun);
        assert_eq!(appearance.environment, EnvironmentPreset::Outdoor);
        assert_eq!(appearance.background, BackgroundPreset::Sky);
        assert_eq!(appearance.light_intensity_scale, 1.0);
        assert_eq!(appearance.light_position_degrees, 0.0);

        PresetButton::Background(BackgroundPreset::Sky).select(&mut appearance);
        assert_eq!(appearance.lighting, LightingPreset::Sun);
        assert_eq!(appearance.environment, EnvironmentPreset::Outdoor);
        assert_eq!(appearance.background, BackgroundPreset::Sky);
    }
}
