use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

use bevy::{
    asset::LoadState,
    prelude::*,
    tasks::{AsyncComputeTaskPool, Task, futures::check_ready},
};

use crate::{
    joint_controls::{UsdJointInfo, UsdRigidBodyInfo},
    usd_import::{PendingUsdScene, SelectableUsdPart, UsdPrimPath, UsdSceneAsset},
};

const PANEL_COLOR: Color = Color::srgba(0.035, 0.045, 0.06, 0.95);
const BORDER_COLOR: Color = Color::srgb(0.28, 0.38, 0.48);
const SUPPORTED_EXTENSIONS: &[&str] = &["usd", "usda", "usdc", "usdz"];
const MAPPING_PAGE_SIZE: usize = 5;
const BUNDLED_GO2_ASSET: &str = "generated/go2.bevyusd";

pub struct DynamicUsdPlugin;

impl Plugin for DynamicUsdPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(DynamicUsdImportState::default())
            .init_resource::<UsdBevyMapping>()
            .add_systems(Startup, (setup_import_ui, request_startup_import))
            .add_systems(
                Update,
                (
                    start_requested_conversion,
                    poll_conversion_task,
                    update_dynamic_load_state,
                    rebuild_usd_bevy_mapping,
                    handle_mapping_page_buttons,
                    update_import_ui,
                    update_import_button_styles,
                )
                    .chain(),
            );
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DynamicLoadPhase {
    #[default]
    Idle,
    Converting,
    Loading,
    Ready,
    Failed,
}

#[derive(Resource)]
pub struct DynamicUsdImportState {
    pub source_path: PathBuf,
    pub phase: DynamicLoadPhase,
    pub status: String,
    pub completed_generation: u64,
    requested: bool,
    generation: u64,
    task: Option<Task<ConversionResult>>,
}

impl DynamicUsdImportState {
    pub fn is_ready(&self) -> bool {
        self.phase == DynamicLoadPhase::Ready
    }
}

impl Default for DynamicUsdImportState {
    fn default() -> Self {
        let source_path = default_go2_source();
        Self {
            source_path,
            phase: DynamicLoadPhase::Idle,
            status: "Startup conversion queued".to_string(),
            completed_generation: 0,
            requested: false,
            generation: 0,
            task: None,
        }
    }
}

fn default_go2_source() -> PathBuf {
    if let Some(path) = asset_argument_from(env::args_os().skip(1)) {
        return path;
    }
    if let Some(path) = env::var_os("GO2_USD_PATH") {
        return PathBuf::from(path);
    }

    let project_root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let project_source = project_root
        .join("assets")
        .join("source")
        .join("Go2")
        .join("usd")
        .join("configuration")
        .join("go2_description_physics.usd");
    if project_source.is_file() {
        return project_source;
    }
    project_source
}

fn asset_argument_from(args: impl IntoIterator<Item = OsString>) -> Option<PathBuf> {
    let mut args = args.into_iter();
    while let Some(argument) = args.next() {
        if argument == "--asset" {
            return args.next().map(PathBuf::from);
        }
        if let Some(argument) = argument.to_str()
            && let Some(path) = argument.strip_prefix("--asset=")
            && !path.is_empty()
        {
            return Some(PathBuf::from(path));
        }
    }
    None
}

struct ConversionResult {
    source_path: PathBuf,
    asset_path: String,
    stdout: String,
    error: Option<String>,
}

#[derive(Clone)]
struct UsdBevyMappingEntry {
    usd_path: String,
    bevy_entity: String,
    bevy_kind: String,
}

#[derive(Resource, Default)]
struct UsdBevyMapping {
    generation: u64,
    entries: Vec<UsdBevyMappingEntry>,
    page: usize,
    prim_entities: usize,
    mesh_entities: usize,
    joint_entities: usize,
}

#[derive(Component)]
struct ImportPanelStatus;

#[derive(Component)]
struct ImportPanelPath;

#[derive(Component)]
struct MappingSummaryText;

#[derive(Component)]
struct MappingEntriesText;

#[derive(Component)]
struct MappingPageText;

#[derive(Component)]
struct ImportActionButton;

#[derive(Component, Clone, Copy)]
struct MappingPageButton(i32);

fn request_startup_import(mut state: ResMut<DynamicUsdImportState>) {
    state.requested = true;
}

fn setup_import_ui(mut commands: Commands) {
    commands
        .spawn((
            Name::new("DynamicUsdImportPanel"),
            Node {
                position_type: PositionType::Absolute,
                top: px(116),
                left: px(14),
                width: px(560),
                flex_direction: FlexDirection::Column,
                row_gap: px(5),
                padding: UiRect::all(px(9)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(7)),
                ..default()
            },
            BackgroundColor(PANEL_COLOR),
            BorderColor::all(BORDER_COLOR),
            GlobalZIndex(24),
        ))
        .with_children(|panel| {
            panel.spawn((
                Text::new("GO2 USD STARTUP IMPORT"),
                TextFont::from_font_size(12.0),
                TextColor(Color::srgb(0.86, 0.94, 1.0)),
            ));
            panel.spawn((
                Text::new("USD pipeline -> Bevy · loaded once at startup"),
                TextFont::from_font_size(10.0),
                TextColor(Color::srgb(0.42, 0.78, 0.86)),
            ));
            panel.spawn((
                ImportPanelPath,
                Text::new("File: startup asset"),
                TextFont::from_font_size(9.0),
                TextColor(Color::srgb(0.62, 0.72, 0.81)),
            ));
            panel.spawn((
                ImportPanelStatus,
                Text::new("Queued"),
                TextFont::from_font_size(10.0),
                TextColor(Color::srgb(0.72, 0.9, 0.78)),
            ));
            panel.spawn((
                MappingSummaryText,
                Text::new("USD -> BEVY ENTITY MAP · waiting for conversion"),
                TextFont::from_font_size(10.0),
                TextColor(Color::srgb(0.86, 0.92, 0.98)),
            ));
            panel.spawn((
                MappingEntriesText,
                Text::new("The runtime ECS mapping will appear here."),
                TextFont::from_font_size(9.0),
                TextColor(Color::srgb(0.62, 0.72, 0.81)),
            ));
            panel
                .spawn(Node {
                    column_gap: px(5),
                    align_items: AlignItems::Center,
                    ..default()
                })
                .with_children(|row| {
                    spawn_import_button(row, "<", MappingPageButton(-1));
                    spawn_import_button(row, ">", MappingPageButton(1));
                    row.spawn((
                        MappingPageText,
                        Text::new("Page 1 / 1"),
                        TextFont::from_font_size(9.0),
                        TextColor(Color::srgb(0.56, 0.68, 0.78)),
                    ));
                });
        });
}

fn spawn_import_button<M: Component>(
    row: &mut ChildSpawnerCommands,
    label: &'static str,
    marker: M,
) {
    row.spawn((
        Button,
        marker,
        ImportActionButton,
        Node {
            height: px(24),
            padding: UiRect::axes(px(9), px(3)),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
        BackgroundColor(Color::srgb(0.07, 0.1, 0.14)),
        BorderColor::all(BORDER_COLOR),
        children![(
            Text::new(label),
            TextFont::from_font_size(10.0),
            TextColor(Color::WHITE),
        )],
    ));
}

fn start_requested_conversion(
    mut commands: Commands,
    mut state: ResMut<DynamicUsdImportState>,
    asset_server: Res<AssetServer>,
    mut mapping: ResMut<UsdBevyMapping>,
) {
    if !state.requested || state.task.is_some() {
        return;
    }
    if let Err(error) = validate_source_path(&state.source_path) {
        let bundled_path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join(BUNDLED_GO2_ASSET);
        if bundled_path.is_file() {
            state.requested = false;
            state.generation += 1;
            *mapping = UsdBevyMapping::default();
            let handle: Handle<UsdSceneAsset> = asset_server.load(BUNDLED_GO2_ASSET);
            commands.insert_resource(PendingUsdScene {
                handle,
                asset_path: BUNDLED_GO2_ASSET.to_string(),
                instantiated: false,
            });
            state.phase = DynamicLoadPhase::Loading;
            state.status =
                format!("Source USD unavailable ({error}); loading bundled reproducible asset");
            return;
        }
        state.requested = false;
        state.phase = DynamicLoadPhase::Failed;
        state.status = format!(
            "{error}; bundled asset is also missing at {}",
            bundled_path.display()
        );
        return;
    }
    state.requested = false;
    state.generation += 1;
    let generation = state.generation;
    let source_path = state.source_path.clone();
    state.phase = DynamicLoadPhase::Converting;
    state.status = format!("Converting {} directly...", source_file_name(&source_path));
    state.task = Some(
        AsyncComputeTaskPool::get().spawn(async move { run_conversion(source_path, generation) }),
    );
}

fn poll_conversion_task(
    mut commands: Commands,
    mut state: ResMut<DynamicUsdImportState>,
    asset_server: Res<AssetServer>,
    mut mapping: ResMut<UsdBevyMapping>,
) {
    let Some(task) = state.task.as_mut() else {
        return;
    };
    let Some(result) = check_ready(task) else {
        return;
    };
    state.task = None;
    if let Some(error) = result.error {
        error!("Dynamic USD import failed: {error}");
        state.phase = DynamicLoadPhase::Failed;
        state.status = error;
        return;
    }
    if !result.stdout.is_empty() {
        info!("USD converter output:\n{}", result.stdout.trim());
    }
    *mapping = UsdBevyMapping::default();

    let handle: Handle<UsdSceneAsset> = asset_server.load(result.asset_path.clone());
    commands.insert_resource(PendingUsdScene {
        handle,
        asset_path: result.asset_path.clone(),
        instantiated: false,
    });
    state.source_path = result.source_path;
    state.phase = DynamicLoadPhase::Loading;
    state.status = format!("Loading {}...", result.asset_path);
}

fn update_dynamic_load_state(
    mut commands: Commands,
    mut state: ResMut<DynamicUsdImportState>,
    pending: Option<Res<PendingUsdScene>>,
    asset_server: Res<AssetServer>,
) {
    if state.phase != DynamicLoadPhase::Loading {
        return;
    }
    let Some(pending) = pending else {
        return;
    };
    if let Some(LoadState::Failed(error)) = asset_server.get_load_state(pending.handle.id()) {
        state.phase = DynamicLoadPhase::Failed;
        state.status = format!("Bevy could not load converted USD data: {error}");
        commands.remove_resource::<PendingUsdScene>();
        return;
    }
    if pending.instantiated {
        state.phase = DynamicLoadPhase::Ready;
        state.completed_generation = state.generation;
        state.status = "Ready · Go2 render and physics components loaded".to_string();
    }
}

fn rebuild_usd_bevy_mapping(
    state: Res<DynamicUsdImportState>,
    mut mapping: ResMut<UsdBevyMapping>,
    entities: Query<(
        Entity,
        &UsdPrimPath,
        Option<&SelectableUsdPart>,
        Option<&Mesh3d>,
        Option<&UsdRigidBodyInfo>,
    )>,
    joints: Query<(Entity, &UsdJointInfo)>,
) {
    if !state.is_ready() || mapping.generation == state.completed_generation {
        return;
    }
    let mut entries = Vec::new();
    let mut prim_entities = 0;
    let mut mesh_entities = 0;
    for (entity, prim_path, selectable, mesh, rigid_body) in &entities {
        let (usd_path, bevy_kind) = if let (Some(part), Some(_)) = (selectable, mesh) {
            mesh_entities += 1;
            (
                part.mesh_part_path.clone(),
                "Mesh3d + StandardMaterial + SelectableUsdPart".to_string(),
            )
        } else {
            prim_entities += 1;
            let kind = if rigid_body.is_some() {
                "Transform + Avian RigidBody::Kinematic"
            } else {
                "Transform hierarchy entity"
            };
            (prim_path.0.clone(), kind.to_string())
        };
        entries.push(UsdBevyMappingEntry {
            usd_path,
            bevy_entity: format!("{entity:?}"),
            bevy_kind,
        });
    }
    let mut joint_entities = 0;
    for (entity, joint) in &joints {
        joint_entities += 1;
        entries.push(UsdBevyMappingEntry {
            usd_path: joint.path.clone(),
            bevy_entity: format!("{entity:?}"),
            bevy_kind: format!("UsdJointInfo + Avian {} joint", joint.kind),
        });
    }
    entries.sort_by(|left, right| {
        left.usd_path
            .cmp(&right.usd_path)
            .then(left.bevy_kind.cmp(&right.bevy_kind))
    });
    *mapping = UsdBevyMapping {
        generation: state.completed_generation,
        entries,
        page: 0,
        prim_entities,
        mesh_entities,
        joint_entities,
    };
    info!(
        "Built USD -> Bevy mapping: {} prim entities, {} mesh entities, {} joint entities",
        mapping.prim_entities, mapping.mesh_entities, mapping.joint_entities
    );
}

fn handle_mapping_page_buttons(
    buttons: Query<(&Interaction, &MappingPageButton), Changed<Interaction>>,
    mut mapping: ResMut<UsdBevyMapping>,
) {
    let step = buttons
        .iter()
        .find(|(interaction, _)| **interaction == Interaction::Pressed)
        .map(|(_, button)| button.0);
    let Some(step) = step else {
        return;
    };
    let page_count = mapping_page_count(mapping.entries.len());
    if step < 0 {
        mapping.page = mapping.page.saturating_sub(1);
    } else {
        mapping.page = (mapping.page + 1).min(page_count - 1);
    }
}

fn update_import_ui(
    state: Res<DynamicUsdImportState>,
    mapping: Res<UsdBevyMapping>,
    mut texts: ParamSet<(
        Query<&mut Text, With<ImportPanelPath>>,
        Query<&mut Text, With<ImportPanelStatus>>,
        Query<&mut Text, With<MappingSummaryText>>,
        Query<&mut Text, With<MappingEntriesText>>,
        Query<&mut Text, With<MappingPageText>>,
    )>,
) {
    if state.is_changed() {
        if let Ok(mut text) = texts.p0().single_mut() {
            text.0 = format!(
                "File: {}",
                ui_safe_text(&source_file_name(&state.source_path))
            );
        }
        if let Ok(mut text) = texts.p1().single_mut() {
            text.0 = ui_safe_text(&state.status);
        }
    }
    if !mapping.is_changed() {
        return;
    }
    if let Ok(mut text) = texts.p2().single_mut() {
        text.0 = format!(
            "USD -> BEVY ENTITY MAP · {} prim · {} mesh · {} joint entities",
            mapping.prim_entities, mapping.mesh_entities, mapping.joint_entities
        );
    }
    let page_count = mapping_page_count(mapping.entries.len());
    let page = mapping.page.min(page_count - 1);
    if let Ok(mut text) = texts.p3().single_mut() {
        let start = page * MAPPING_PAGE_SIZE;
        let end = (start + MAPPING_PAGE_SIZE).min(mapping.entries.len());
        text.0 = if start == end {
            "The runtime ECS mapping will appear here.".to_string()
        } else {
            mapping.entries[start..end]
                .iter()
                .map(|entry| {
                    format!(
                        "{}\n  -> Bevy {} [{}]",
                        ui_safe_text(&entry.usd_path),
                        entry.bevy_entity,
                        entry.bevy_kind
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        };
    }
    if let Ok(mut text) = texts.p4().single_mut() {
        text.0 = format!(
            "Page {} / {} · {} mappings",
            page + 1,
            page_count,
            mapping.entries.len()
        );
    }
}

fn update_import_button_styles(
    mut buttons: Query<
        (&Interaction, &mut BackgroundColor),
        (With<ImportActionButton>, Changed<Interaction>),
    >,
) {
    for (interaction, mut background) in &mut buttons {
        background.0 = match interaction {
            Interaction::Pressed => Color::srgb(0.04, 0.42, 0.52),
            Interaction::Hovered => Color::srgb(0.12, 0.18, 0.24),
            Interaction::None => Color::srgb(0.07, 0.1, 0.14),
        };
    }
}

fn mapping_page_count(entry_count: usize) -> usize {
    entry_count.div_ceil(MAPPING_PAGE_SIZE).max(1)
}

fn run_conversion(source_path: PathBuf, generation: u64) -> ConversionResult {
    let project_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let output_directory = project_root
        .join("assets")
        .join("generated")
        .join("runtime");
    let file_name = format!("usd_runtime_{generation}.bevyusd");
    let output_path = output_directory.join(&file_name);
    let asset_path = format!("generated/runtime/{file_name}");
    let failure = |message: String| ConversionResult {
        source_path: source_path.clone(),
        asset_path: asset_path.clone(),
        stdout: String::new(),
        error: Some(message),
    };
    if let Err(error) = std::fs::create_dir_all(&output_directory) {
        return failure(format!("Could not create runtime asset directory: {error}"));
    }
    let script_path = project_root.join("tools").join("import_usd.py");
    let python = env::var_os("PYTHON").unwrap_or_else(|| "python".into());
    let mut command = Command::new(python);
    command
        .current_dir(&project_root)
        .arg(&script_path)
        .arg(&source_path)
        .arg(&output_path);
    configure_openusd_environment(&mut command);
    hide_child_window(&mut command);
    let output = match command.output() {
        Ok(output) => output,
        Err(error) => return failure(format!("Could not launch USD converter: {error}")),
    };
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        return failure(format!(
            "USD conversion failed ({}): {} {}",
            output.status,
            stdout.trim(),
            stderr.trim()
        ));
    }
    ConversionResult {
        source_path,
        asset_path,
        stdout,
        error: None,
    }
}

fn configure_openusd_environment(command: &mut Command) {
    let openusd_root = env::var_os("OPENUSD_ROOT").map(PathBuf::from);
    let Some(root) = openusd_root else {
        return;
    };
    let python_path = root.join("lib").join("python");
    let mut python_paths = vec![python_path];
    if let Some(existing) = env::var_os("PYTHONPATH") {
        python_paths.extend(env::split_paths(&existing));
    }
    if let Ok(value) = env::join_paths(python_paths) {
        command.env("PYTHONPATH", value);
    }
    let mut paths = vec![root.join("bin"), root.join("lib")];
    if let Some(existing) = env::var_os("PATH") {
        paths.extend(env::split_paths(&existing));
    }
    if let Ok(value) = env::join_paths(paths) {
        command.env("PATH", value);
    }
}

fn validate_source_path(path: &Path) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("USD file does not exist: {}", path.display()));
    }
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if !SUPPORTED_EXTENSIONS.contains(&extension.as_str()) {
        return Err(format!(
            "Unsupported file extension '.{extension}'. Choose USD, USDA, USDC or USDZ."
        ));
    }
    Ok(())
}

fn source_file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("USD asset")
        .to_string()
}

pub(crate) fn ui_safe_text(value: &str) -> String {
    value
        .chars()
        .map(
            |character| {
                if character.is_ascii() { character } else { '?' }
            },
        )
        .collect()
}

#[cfg(windows)]
fn hide_child_window(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn hide_child_window(_command: &mut Command) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usd_family_extensions_are_supported_case_insensitively() {
        for extension in ["usd", "usda", "usdc", "usdz", "USD", "UsDa"] {
            let path = PathBuf::from(format!("asset.{extension}"));
            let normalized = path
                .extension()
                .and_then(|value| value.to_str())
                .map(str::to_ascii_lowercase)
                .unwrap();
            assert!(SUPPORTED_EXTENSIONS.contains(&normalized.as_str()));
        }
    }

    #[test]
    fn mapping_page_count_never_returns_zero() {
        assert_eq!(mapping_page_count(0), 1);
        assert_eq!(mapping_page_count(5), 1);
        assert_eq!(mapping_page_count(6), 2);
    }

    #[test]
    fn asset_argument_supports_separate_and_equals_forms() {
        let separate = asset_argument_from([
            OsString::from("--asset"),
            OsString::from("assets/source/go2.usd"),
        ]);
        assert_eq!(separate, Some(PathBuf::from("assets/source/go2.usd")));

        let equals = asset_argument_from([OsString::from("--asset=robot.usda")]);
        assert_eq!(equals, Some(PathBuf::from("robot.usda")));
    }

    #[test]
    fn non_ascii_paths_are_safe_for_the_ui_text_engine() {
        assert_eq!(ui_safe_text(r"E:\模型\robot.usd"), r"E:\??\robot.usd");
    }
}
