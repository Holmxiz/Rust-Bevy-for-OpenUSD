use std::collections::BTreeMap;

use bevy::{
    picking::{
        mesh_picking::MeshPickingSettings,
        pointer::{PointerId, PointerInteraction},
    },
    prelude::*,
    window::PrimaryWindow,
};

use crate::{
    dynamic_usd::{DynamicLoadPhase, DynamicUsdImportState},
    scene_controls::EnvironmentGround,
    usd_import::SelectableUsdPart,
};

const PANEL_COLOR: Color = Color::srgba(0.035, 0.045, 0.06, 0.94);
const BORDER_COLOR: Color = Color::srgb(0.25, 0.31, 0.38);
const HIGHLIGHT_COLOR: Color = Color::srgba(0.02, 0.86, 1.0, 0.34);
const CLICK_DRAG_THRESHOLD: f32 = 6.0;

pub struct PartSelectionPlugin;

impl Plugin for PartSelectionPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PartSelection>()
            .init_resource::<SelectionGesture>()
            .insert_resource(MeshPickingSettings {
                require_markers: true,
                ..default()
            })
            .add_systems(Startup, setup_selection_ui)
            .add_systems(
                Update,
                (
                    clear_selection_on_import_start,
                    select_part_from_pointer,
                    select_part_from_keyboard,
                    apply_selection_highlight,
                    update_selection_ui,
                )
                    .chain(),
            );
    }
}

#[derive(Resource, Default, Debug)]
struct PartSelection {
    selected: Option<SelectedPart>,
}

impl PartSelection {
    fn set(&mut self, selected: SelectedPart) {
        if self.selected.as_ref() == Some(&selected) {
            return;
        }
        log_selection(&selected);
        self.selected = Some(selected);
    }

    fn clear(&mut self) {
        if self.selected.take().is_some() {
            info!("USD part selection cleared");
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SelectedPart {
    owner_path: String,
    prim_name: String,
    mesh_prim_path: String,
    mesh_part_path: String,
    material_path: String,
    subset_path: String,
}

impl From<&SelectableUsdPart> for SelectedPart {
    fn from(part: &SelectableUsdPart) -> Self {
        Self {
            owner_path: part.owner_path.clone(),
            prim_name: prim_name(&part.owner_path),
            mesh_prim_path: part.mesh_prim_path.clone(),
            mesh_part_path: part.mesh_part_path.clone(),
            material_path: part.material_path.clone(),
            subset_path: part.subset_path.clone(),
        }
    }
}

#[derive(Resource, Default)]
struct SelectionGesture {
    press_position: Option<Vec2>,
    max_distance: f32,
}

#[derive(Resource)]
struct HighlightMaterial(Handle<StandardMaterial>);

#[derive(Component)]
struct SelectionHighlight;

#[derive(Component)]
struct SelectionDetailsText;

fn setup_selection_ui(mut commands: Commands, mut materials: ResMut<Assets<StandardMaterial>>) {
    commands.insert_resource(HighlightMaterial(materials.add(StandardMaterial {
        base_color: HIGHLIGHT_COLOR,
        alpha_mode: AlphaMode::Blend,
        unlit: true,
        cull_mode: None,
        depth_bias: 8.0,
        ..default()
    })));

    commands
        .spawn((
            Name::new("PartSelectionPanel"),
            Node {
                position_type: PositionType::Absolute,
                right: px(14),
                bottom: px(14),
                width: px(380),
                flex_direction: FlexDirection::Column,
                row_gap: px(6),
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
                Text::new("PART SELECTION"),
                TextFont::from_font_size(15.0),
                TextColor(Color::srgb(0.88, 0.94, 1.0)),
            ));
            panel.spawn((
                SelectionDetailsText,
                Text::new(no_selection_text()),
                TextFont::from_font_size(11.0),
                TextColor(Color::srgb(0.68, 0.76, 0.84)),
            ));
            panel.spawn((
                Text::new("Click part | [ / ] or arrow keys: cycle | Esc: clear"),
                TextFont::from_font_size(10.0),
                TextColor(Color::srgb(0.47, 0.58, 0.67)),
            ));
        });
}

fn select_part_from_pointer(
    buttons: Res<ButtonInput<MouseButton>>,
    import_state: Res<DynamicUsdImportState>,
    windows: Query<&Window, With<PrimaryWindow>>,
    pointers: Query<(&PointerId, &PointerInteraction)>,
    parts: Query<&SelectableUsdPart>,
    ground: Query<(), With<EnvironmentGround>>,
    ui_nodes: Query<(), With<Node>>,
    mut gesture: ResMut<SelectionGesture>,
    mut selection: ResMut<PartSelection>,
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
        Some(entity) if parts.get(entity).is_ok() => {
            selection.set(SelectedPart::from(parts.get(entity).unwrap()));
        }
        Some(entity) if ui_nodes.get(entity).is_ok() => {}
        Some(entity) if ground.contains(entity) => {}
        _ => selection.clear(),
    }
}

fn clear_selection_on_import_start(
    import_state: Res<DynamicUsdImportState>,
    mut gesture: ResMut<SelectionGesture>,
    mut selection: ResMut<PartSelection>,
) {
    if import_state.is_changed() && import_state.phase != DynamicLoadPhase::Ready {
        gesture.press_position = None;
        gesture.max_distance = 0.0;
        selection.clear();
    }
}

fn select_part_from_keyboard(
    keyboard: Res<ButtonInput<KeyCode>>,
    import_state: Res<DynamicUsdImportState>,
    parts: Query<&SelectableUsdPart>,
    mut selection: ResMut<PartSelection>,
) {
    if !import_state.is_ready() {
        return;
    }
    if keyboard.just_pressed(KeyCode::Escape) {
        selection.clear();
        return;
    }

    let step = if keyboard.just_pressed(KeyCode::ArrowRight)
        || keyboard.just_pressed(KeyCode::BracketRight)
    {
        1
    } else if keyboard.just_pressed(KeyCode::ArrowLeft)
        || keyboard.just_pressed(KeyCode::BracketLeft)
    {
        -1
    } else {
        return;
    };

    let candidates = unique_candidates(parts.iter());
    if candidates.is_empty() {
        return;
    }
    let current_index = selection
        .selected
        .as_ref()
        .and_then(|selected| {
            candidates
                .iter()
                .position(|candidate| candidate.owner_path == selected.owner_path)
        })
        .unwrap_or_else(|| if step > 0 { candidates.len() - 1 } else { 0 });
    let next_index = if step > 0 {
        (current_index + 1) % candidates.len()
    } else {
        (current_index + candidates.len() - 1) % candidates.len()
    };
    selection.set(candidates[next_index].clone());
}

fn apply_selection_highlight(
    selection: Res<PartSelection>,
    highlight_material: Res<HighlightMaterial>,
    parts: Query<(Entity, &SelectableUsdPart, &Mesh3d)>,
    existing_highlights: Query<Entity, With<SelectionHighlight>>,
    mut commands: Commands,
) {
    if !selection.is_changed() {
        return;
    }

    for entity in &existing_highlights {
        commands.entity(entity).despawn();
    }

    let Some(selected) = &selection.selected else {
        return;
    };
    for (entity, part, mesh) in &parts {
        if part.owner_path != selected.owner_path {
            continue;
        }
        commands.entity(entity).with_child((
            Name::new("SelectionHighlight"),
            SelectionHighlight,
            Pickable::IGNORE,
            Mesh3d(mesh.0.clone()),
            MeshMaterial3d(highlight_material.0.clone()),
            Transform::IDENTITY,
        ));
    }
}

fn update_selection_ui(
    selection: Res<PartSelection>,
    parts: Query<&SelectableUsdPart>,
    mut details: Query<&mut Text, With<SelectionDetailsText>>,
) {
    if !selection.is_changed() {
        return;
    }
    let Ok(mut text) = details.single_mut() else {
        return;
    };
    let Some(selected) = &selection.selected else {
        text.0 = no_selection_text();
        return;
    };

    let candidates = unique_candidates(parts.iter());
    let index = candidates
        .iter()
        .position(|candidate| candidate.owner_path == selected.owner_path)
        .map_or(0, |value| value + 1);
    let subset = if selected.subset_path.is_empty() {
        "none"
    } else {
        selected.subset_path.as_str()
    };
    text.0 = format!(
        "USD prim: {}\n\
         Prim path: {}\n\
         Mesh prim: {}\n\
         Mesh subset: {}\n\
         Material: {}\n\
         Part: {} / {}\n\
         Hierarchy:\n{}",
        selected.prim_name,
        selected.owner_path,
        selected.mesh_prim_path,
        subset,
        prim_name(&selected.material_path),
        index,
        candidates.len(),
        hierarchy_text(&selected.owner_path),
    );
}

fn unique_candidates<'a>(parts: impl Iterator<Item = &'a SelectableUsdPart>) -> Vec<SelectedPart> {
    let mut candidates = BTreeMap::new();
    for part in parts {
        candidates
            .entry(part.owner_path.clone())
            .or_insert_with(|| SelectedPart::from(part));
    }
    candidates.into_values().collect()
}

fn prim_name(path: &str) -> String {
    path.rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or("/")
        .to_string()
}

fn hierarchy_text(path: &str) -> String {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .enumerate()
        .map(|(depth, segment)| {
            if depth == 0 {
                segment.to_string()
            } else {
                format!("{}+- {segment}", "  ".repeat(depth))
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn no_selection_text() -> String {
    "No USD part selected.\nClick a rendered part to inspect its USD metadata.\nClick empty space or press Esc to clear."
        .to_string()
}

fn log_selection(selected: &SelectedPart) {
    info!(
        "Selected USD prim: {}\nPrim path: {}\nMesh prim: {}\nHierarchy:\n{}",
        selected.prim_name,
        selected.owner_path,
        selected.mesh_prim_path,
        hierarchy_text(&selected.owner_path),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_part(owner: &str, part: &str) -> SelectableUsdPart {
        SelectableUsdPart {
            owner_path: owner.to_string(),
            mesh_part_path: part.to_string(),
            mesh_prim_path: part.split_once('#').unwrap().0.to_string(),
            material_path: "/go2_description/Looks/Material".to_string(),
            subset_path: String::new(),
        }
    }

    #[test]
    fn selected_part_uses_owner_as_the_usd_prim() {
        let part = sample_part(
            "/go2_description/FL_thigh",
            "/go2_description/FL_thigh/visuals/thigh/mesh#part1",
        );
        let selected = SelectedPart::from(&part);

        assert_eq!(selected.prim_name, "FL_thigh");
        assert_eq!(selected.owner_path, "/go2_description/FL_thigh");
        assert_eq!(
            selected.mesh_prim_path,
            "/go2_description/FL_thigh/visuals/thigh/mesh"
        );
    }

    #[test]
    fn hierarchy_and_candidates_are_stable() {
        let first = sample_part(
            "/go2_description/base",
            "/go2_description/base/visuals/base/mesh#part1",
        );
        let duplicate = sample_part(
            "/go2_description/base",
            "/go2_description/base/visuals/base/mesh#part0",
        );
        let leg = sample_part(
            "/go2_description/FL_thigh",
            "/go2_description/FL_thigh/visuals/thigh/mesh#part0",
        );

        let parts = [&leg, &first, &duplicate];
        let candidates = unique_candidates(parts.into_iter());
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].owner_path, "/go2_description/FL_thigh");
        assert_eq!(candidates[1].owner_path, "/go2_description/base");
        assert_eq!(
            hierarchy_text("/go2_description/FL_thigh"),
            "go2_description\n  +- FL_thigh"
        );
    }
}
