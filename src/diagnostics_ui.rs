use bevy::prelude::*;

use crate::dynamic_usd::{DynamicUsdImportState, ui_safe_text};
use crate::usd_import::{
    ImportedUsdStats, PendingUsdScene, SelectableUsdPart, UsdPrimPath, UsdSceneAsset,
    validate_scene_asset,
};

const PANEL_COLOR: Color = Color::srgba(0.035, 0.045, 0.06, 0.96);
const BORDER_COLOR: Color = Color::srgb(0.28, 0.38, 0.48);

pub struct UsdDiagnosticsUiPlugin;

impl Plugin for UsdDiagnosticsUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<DiagnosticsUiState>()
            .init_resource::<InteractiveUsdDiagnostics>()
            .add_systems(Startup, setup_diagnostics_ui)
            .add_systems(
                Update,
                (
                    request_diagnostics_from_input,
                    request_initial_diagnostics,
                    run_current_usd_diagnostics,
                    update_diagnostics_ui,
                )
                    .chain(),
            );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct UsdObjectCounts {
    nodes: usize,
    mesh_parts: usize,
    vertices: usize,
    triangles: usize,
}

#[derive(Clone, Copy, Debug)]
enum DiagnosticTrigger {
    Automatic,
    Manual,
}

#[derive(Resource, Default)]
struct DiagnosticsUiState {
    requested: Option<DiagnosticTrigger>,
    last_automatic_generation: u64,
    report_visible: bool,
}

#[derive(Resource, Clone, Debug, Default)]
pub struct InteractiveUsdDiagnostics {
    pub run_count: usize,
    pub trigger: String,
    pub asset_path: String,
    pub source_path: String,
    pub source_up_axis: String,
    pub meters_per_unit: f32,
    pub declared_nodes: usize,
    pub declared_mesh_parts: usize,
    pub declared_vertices: usize,
    pub declared_triangles: usize,
    pub live_nodes: usize,
    pub live_mesh_parts: usize,
    pub live_vertices: usize,
    pub live_triangles: usize,
    pub warnings: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Component)]
struct DiagnosticsRunButton;

#[derive(Component)]
struct DiagnosticsReportButton;

#[derive(Component)]
struct DiagnosticsReportButtonText;

#[derive(Component)]
struct DiagnosticsPanel;

#[derive(Component)]
struct DiagnosticsText;

fn setup_diagnostics_ui(mut commands: Commands) {
    commands
        .spawn((
            Name::new("UsdDiagnosticsToolbar"),
            Node {
                position_type: PositionType::Absolute,
                top: px(14),
                right: px(570),
                column_gap: px(6),
                ..default()
            },
            GlobalZIndex(30),
        ))
        .with_children(|toolbar| {
            toolbar
                .spawn((
                    DiagnosticsRunButton,
                    Button,
                    debug_button_node(),
                    BackgroundColor(Color::srgb(0.07, 0.1, 0.14)),
                    BorderColor::all(Color::srgb(0.32, 0.78, 0.42)),
                ))
                .with_child((
                    Text::new("Validate USD [F8]"),
                    TextFont::from_font_size(11.0),
                    TextColor(Color::srgb(0.78, 1.0, 0.82)),
                ));
            toolbar
                .spawn((
                    DiagnosticsReportButton,
                    Button,
                    debug_button_node(),
                    BackgroundColor(Color::srgb(0.07, 0.1, 0.14)),
                    BorderColor::all(Color::srgb(0.35, 0.46, 0.58)),
                ))
                .with_child((
                    DiagnosticsReportButtonText,
                    Text::new("Report: OFF [F9]"),
                    TextFont::from_font_size(11.0),
                    TextColor(Color::srgb(0.72, 0.82, 0.92)),
                ));
        });

    commands
        .spawn((
            Name::new("UsdDiagnosticsPanel"),
            DiagnosticsPanel,
            Visibility::Hidden,
            Node {
                position_type: PositionType::Absolute,
                top: px(52),
                right: px(430),
                width: px(520),
                max_height: px(390),
                overflow: Overflow::clip_y(),
                padding: UiRect::all(px(11)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(8)),
                ..default()
            },
            BackgroundColor(PANEL_COLOR),
            BorderColor::all(BORDER_COLOR),
            GlobalZIndex(29),
        ))
        .with_child((
            DiagnosticsText,
            Text::new("USD diagnostics have not run yet."),
            TextFont::from_font_size(11.0),
            TextColor(Color::srgb(0.72, 0.82, 0.9)),
        ));
}

fn debug_button_node() -> Node {
    Node {
        padding: UiRect::axes(px(10), px(5)),
        border: UiRect::all(px(1)),
        border_radius: BorderRadius::all(px(5)),
        ..default()
    }
}

fn request_diagnostics_from_input(
    keyboard: Res<ButtonInput<KeyCode>>,
    run_button: Query<&Interaction, (With<DiagnosticsRunButton>, Changed<Interaction>)>,
    report_button: Query<&Interaction, (With<DiagnosticsReportButton>, Changed<Interaction>)>,
    mut state: ResMut<DiagnosticsUiState>,
) {
    let run_pressed = run_button
        .iter()
        .any(|interaction| *interaction == Interaction::Pressed);
    if keyboard.just_pressed(KeyCode::F8) || run_pressed {
        state.requested = Some(DiagnosticTrigger::Manual);
        state.report_visible = true;
    }
    let report_pressed = report_button
        .iter()
        .any(|interaction| *interaction == Interaction::Pressed);
    if keyboard.just_pressed(KeyCode::F9) || report_pressed {
        state.report_visible = !state.report_visible;
    }
}

fn request_initial_diagnostics(
    stats: Option<Res<ImportedUsdStats>>,
    dynamic_import: Res<DynamicUsdImportState>,
    mut state: ResMut<DiagnosticsUiState>,
) {
    if stats.is_some()
        && dynamic_import.is_ready()
        && dynamic_import.completed_generation > state.last_automatic_generation
    {
        state.last_automatic_generation = dynamic_import.completed_generation;
        if state.requested.is_none() {
            state.requested = Some(DiagnosticTrigger::Automatic);
        }
    }
}

fn run_current_usd_diagnostics(
    mut state: ResMut<DiagnosticsUiState>,
    pending: Option<Res<PendingUsdScene>>,
    dynamic_import: Res<DynamicUsdImportState>,
    scenes: Res<Assets<UsdSceneAsset>>,
    meshes: Res<Assets<Mesh>>,
    usd_nodes: Query<(), (With<UsdPrimPath>, Without<SelectableUsdPart>)>,
    usd_mesh_parts: Query<(&SelectableUsdPart, &Mesh3d)>,
    mut diagnostics: ResMut<InteractiveUsdDiagnostics>,
) {
    let Some(trigger) = state.requested.take() else {
        return;
    };
    diagnostics.run_count += 1;
    diagnostics.trigger = match trigger {
        DiagnosticTrigger::Automatic => "automatic",
        DiagnosticTrigger::Manual => "manual",
    }
    .to_string();

    if !dynamic_import.is_ready() {
        diagnostics.errors = vec![format!(
            "The current USD asset is not ready: {}",
            dynamic_import.status
        )];
        return;
    }

    let Some(pending) = pending else {
        diagnostics.errors = vec!["No USD asset request exists.".to_string()];
        return;
    };
    let Some(scene) = scenes.get(&pending.handle) else {
        diagnostics.asset_path = pending.asset_path.clone();
        diagnostics.errors = vec!["The USD conversion asset is still loading.".to_string()];
        return;
    };

    let asset_report = validate_scene_asset(scene, &pending.asset_path);
    let declared = UsdObjectCounts {
        nodes: asset_report.nodes,
        mesh_parts: asset_report.mesh_parts,
        vertices: asset_report.vertices,
        triangles: asset_report.triangles,
    };
    let mut live = UsdObjectCounts {
        nodes: usd_nodes.iter().count(),
        mesh_parts: usd_mesh_parts.iter().count(),
        ..default()
    };
    let mut errors = asset_report.errors;
    for (part, mesh_handle) in &usd_mesh_parts {
        let Some(mesh) = meshes.get(&mesh_handle.0) else {
            errors.push(format!(
                "Converted mesh is missing from Assets<Mesh>: {}",
                part.mesh_part_path
            ));
            continue;
        };
        let vertex_count = mesh.count_vertices();
        let element_count = mesh.indices().map_or(vertex_count, |indices| indices.len());
        live.vertices += vertex_count;
        live.triangles += element_count / 3;
        if element_count % 3 != 0 {
            errors.push(format!(
                "Converted mesh {} has {} triangle elements",
                part.mesh_part_path, element_count
            ));
        }
    }
    append_count_mismatches(declared, live, &mut errors);

    diagnostics.asset_path = pending.asset_path.clone();
    diagnostics.source_path = scene.header.source.clone();
    diagnostics.source_up_axis = scene.header.source_up_axis.clone();
    diagnostics.meters_per_unit = scene.header.meters_per_unit;
    diagnostics.declared_nodes = declared.nodes;
    diagnostics.declared_mesh_parts = declared.mesh_parts;
    diagnostics.declared_vertices = declared.vertices;
    diagnostics.declared_triangles = declared.triangles;
    diagnostics.live_nodes = live.nodes;
    diagnostics.live_mesh_parts = live.mesh_parts;
    diagnostics.live_vertices = live.vertices;
    diagnostics.live_triangles = live.triangles;
    diagnostics.warnings = asset_report.warnings;
    diagnostics.errors = errors;
    info!(
        "Interactive USD diagnostics run #{} ({}): {} nodes, {} mesh parts, {} vertices, {} triangles, {} errors, {} warnings",
        diagnostics.run_count,
        diagnostics.trigger,
        diagnostics.live_nodes,
        diagnostics.live_mesh_parts,
        diagnostics.live_vertices,
        diagnostics.live_triangles,
        diagnostics.errors.len(),
        diagnostics.warnings.len(),
    );
    for error in &diagnostics.errors {
        error!("Interactive USD diagnostics: {error}");
    }
}

fn append_count_mismatches(
    declared: UsdObjectCounts,
    live: UsdObjectCounts,
    errors: &mut Vec<String>,
) {
    for (label, expected, actual) in [
        ("nodes", declared.nodes, live.nodes),
        ("mesh parts", declared.mesh_parts, live.mesh_parts),
        ("vertices", declared.vertices, live.vertices),
        ("triangles", declared.triangles, live.triangles),
    ] {
        if expected != actual {
            errors.push(format!(
                "Converted object {label}: expected {expected}, found {actual}"
            ));
        }
    }
}

fn update_diagnostics_ui(
    state: Res<DiagnosticsUiState>,
    diagnostics: Res<InteractiveUsdDiagnostics>,
    mut panels: Query<&mut Visibility, With<DiagnosticsPanel>>,
    mut report_labels: Query<&mut Text, With<DiagnosticsReportButtonText>>,
    mut texts: Query<&mut Text, (With<DiagnosticsText>, Without<DiagnosticsReportButtonText>)>,
) {
    if state.is_changed() {
        if let Ok(mut visibility) = panels.single_mut() {
            *visibility = if state.report_visible {
                Visibility::Visible
            } else {
                Visibility::Hidden
            };
        }
        if let Ok(mut label) = report_labels.single_mut() {
            label.0 = if state.report_visible {
                "Report: ON  [F9]"
            } else {
                "Report: OFF [F9]"
            }
            .to_string();
        }
    }
    if !diagnostics.is_changed() {
        return;
    }
    let Ok(mut text) = texts.single_mut() else {
        return;
    };
    let status = if diagnostics.errors.is_empty() {
        "PASS"
    } else {
        "FAIL"
    };
    let warning_details = diagnostics
        .warnings
        .iter()
        .take(4)
        .map(|message| format!("WARN: {message}"))
        .collect::<Vec<_>>();
    let error_details = diagnostics
        .errors
        .iter()
        .take(4)
        .map(|message| format!("ERROR: {message}"))
        .collect::<Vec<_>>();
    let mut details = error_details;
    details.extend(warning_details);
    let hidden_count = diagnostics.errors.len() + diagnostics.warnings.len() - details.len();
    if hidden_count > 0 {
        details.push(format!(
            "... {hidden_count} more messages in the console/status"
        ));
    }
    let details = if details.is_empty() {
        "No errors or warnings.".to_string()
    } else {
        details.join("\n")
    };
    text.0 = format!(
        "USD DIAGNOSTICS: {status}\n\
         Run #{} ({}) | {} errors | {} warnings\n\
         Asset: {}\n\
         Source: {}\n\
         Coordinates: {}-up | {} meter/unit\n\
         Declared: {} nodes | {} mesh parts | {} vertices | {} triangles\n\
         Live Bevy: {} nodes | {} mesh parts | {} vertices | {} triangles\n\
         {}",
        diagnostics.run_count,
        diagnostics.trigger,
        diagnostics.errors.len(),
        diagnostics.warnings.len(),
        diagnostics.asset_path,
        ui_safe_text(&diagnostics.source_path),
        diagnostics.source_up_axis,
        diagnostics.meters_per_unit,
        diagnostics.declared_nodes,
        diagnostics.declared_mesh_parts,
        diagnostics.declared_vertices,
        diagnostics.declared_triangles,
        diagnostics.live_nodes,
        diagnostics.live_mesh_parts,
        diagnostics.live_vertices,
        diagnostics.live_triangles,
        details,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matching_live_counts_pass_diagnostics() {
        let counts = UsdObjectCounts {
            nodes: 10,
            mesh_parts: 3,
            vertices: 120,
            triangles: 80,
        };
        let mut errors = Vec::new();

        append_count_mismatches(counts, counts, &mut errors);

        assert!(errors.is_empty());
    }

    #[test]
    fn changed_converted_object_is_reported() {
        let declared = UsdObjectCounts {
            nodes: 10,
            mesh_parts: 3,
            vertices: 120,
            triangles: 80,
        };
        let live = UsdObjectCounts {
            nodes: 9,
            mesh_parts: 3,
            vertices: 117,
            triangles: 79,
        };
        let mut errors = Vec::new();

        append_count_mismatches(declared, live, &mut errors);

        assert_eq!(errors.len(), 3);
        assert!(errors.iter().any(|message| message.contains("nodes")));
        assert!(errors.iter().any(|message| message.contains("vertices")));
        assert!(errors.iter().any(|message| message.contains("triangles")));
    }
}
