use std::{
    collections::{BTreeSet, HashMap, HashSet},
    io,
};

use super::style::{
    ICON_CENTER, ICON_CLEAN_ALL, ICON_EXPAND, ICON_GRAPH, ICON_HELP, ICON_HIGHLIGHT, ICON_KEY, ICON_LABEL, ICON_NUMBER,
    ICON_PROPERTIES, ICON_REDO, ICON_UNDO, ICON_UNEXPAND, ICON_WRENCH,
};
use crate::{
    IriIndex, NodeChangeContext, RdfGlanceApp,
    domain::{
        ExpandType, Indexers, LabelContext, Literal, NObject, NodeData,
        config::Config,
        graph_styles::{ArrowStyle, GVisualizationStyle, NodeShape, NodeSize, NodeStyle},
    },
    support::{
        SortedVec,
        distinct_colors::next_distinct_color,
        uitools::{popup_at, primary_color},
    },
    ui::{
        draw_edge, draw_node_label, draw_self_edge, fade_color,
        style::{ICON_EXPORT, ICON_ROCKET},
    },
    uistate::{
        StyleEdit, UIState,
        actions::{NodeAction, NodeContextAction},
        layout::{
            Edge, IndividualNodeStyleData, LayoutConfUpdate, NodeCommand, NodeShapeData, SortedNodeLayout,
            update_edges_groups,
        },
    },
};
use const_format::concatcp;
use eframe::egui::{self, Pos2, Sense, Vec2};
use egui::{Key, Painter, Popup, Rect, Shape, Slider, Stroke, StrokeKind};
use rand::RngExt;

const INITIAL_DISTANCE: f32 = 100.0;
const GRAPH_SCENE_SIZE: Vec2 = Vec2::new(1000.0, 1000.0);

fn fit_graph_rect(graph: &SortedNodeLayout, state: &UIState, available: Vec2, selection: bool) -> Option<Rect> {
    let nodes = graph.nodes.read().ok()?;
    let positions = graph.positions.read().ok()?;
    let styles = graph.individual_node_styles.read().ok()?;
    let shapes = graph.node_shapes.read().ok()?;
    let edges = graph.edges.read().ok()?;

    let mut selected = state.selected_nodes.clone();
    if let Some(node) = state.selected_node {
        selected.insert(node);
    }
    let fit_selection = selection && !selected.is_empty();
    let mut included = HashSet::new();
    if fit_selection {
        for (index, node) in nodes.iter().enumerate() {
            if selected.contains(&node.node_index) {
                included.insert(index);
            }
        }
        if selected.len() == 1 && included.len() == 1 {
            let selected_index = *included.iter().next()?;
            for edge in edges.iter() {
                if edge.from == selected_index {
                    included.insert(edge.to);
                } else if edge.to == selected_index {
                    included.insert(edge.from);
                }
            }
        }
    }

    let mut bounds = Rect::NOTHING;
    for (index, position) in positions.iter().enumerate().take(nodes.len()) {
        if fit_selection && !included.contains(&index) {
            continue;
        }
        if graph.has_semantic_zoom
            && !styles
                .get(index)?
                .semantic_zoom_interval
                .is_visible(state.semantic_zoom_magnitude)
        {
            continue;
        }
        let size = shapes.get(index).copied().unwrap_or_default().size;
        let center = Pos2::ZERO + GRAPH_SCENE_SIZE / 2.0 + position.pos.to_vec2();
        bounds = bounds.union(Rect::from_center_size(center, size));
    }
    if !bounds.is_finite() || bounds.is_negative() {
        return None;
    }
    let bounds = bounds.expand(20.0);
    let effective_size = available.max(Vec2::splat(600.0));
    let scale = (effective_size / bounds.size()).min_elem().clamp(f32::EPSILON, 4.0);
    Some(Rect::from_center_size(
        bounds.center(),
        available.max(Vec2::splat(1.0)) / scale,
    ))
}

struct ReferencesState {
    pub count: u32,
    pub visible: u32,
}

fn recursive_property_nodes(
    node_data: &NodeData,
    root_index: IriIndex,
    predicate_index: IriIndex,
    direction: ExpandType,
) -> Vec<(IriIndex, IriIndex)> {
    let mut nodes_to_add = Vec::new();
    let mut visited = HashSet::from([root_index]);
    let mut pending = vec![root_index];
    let mut next = 0;
    while next < pending.len() {
        let parent_index = pending[next];
        next += 1;
        if let Some((_, node)) = node_data.get_node_by_index(parent_index) {
            let references = node
                .references
                .iter()
                .filter(|_| matches!(direction, ExpandType::References | ExpandType::Both))
                .chain(
                    node.reverse_references
                        .iter()
                        .filter(|_| matches!(direction, ExpandType::ReverseReferences | ExpandType::Both)),
                );
            for (predicate, neighbor_index) in references {
                if *predicate == predicate_index && visited.insert(*neighbor_index) {
                    nodes_to_add.push((parent_index, *neighbor_index));
                    pending.push(*neighbor_index);
                }
            }
        }
    }
    nodes_to_add
}

fn add_property_nodes(
    visible_nodes: &mut SortedNodeLayout,
    nodes_to_add: &[(IriIndex, IriIndex)],
    node_data: &NodeData,
    config: &Config,
    hidden_predicates: &SortedVec,
) {
    let mut npos = NeighborPos::new();
    npos.add_many(visible_nodes, nodes_to_add, config);
    if !npos.is_empty() {
        update_layout_edges(&npos, visible_nodes, node_data, hidden_predicates);
        npos.position(visible_nodes);
        visible_nodes.start_layout(config, hidden_predicates);
    }
}

impl NodeContextAction {
    fn show_menu(ui: &mut egui::Ui, opened_by_keyboard: bool, has_zoom: bool, has_cluster: bool) -> NodeContextAction {
        let hide_button = ui.button("Hide (H)");
        if opened_by_keyboard {
            hide_button.request_focus();
        }
        if hide_button.clicked() {
            return NodeContextAction::Hide;
        }
        if ui.button("Hide this type (T)").clicked() {
            return NodeContextAction::HideThisType;
        }
        if ui.button("Hide this type with Edge Preservation").clicked() {
            return NodeContextAction::HideThisTypePreserveEdges;
        }
        if ui.button("Hide other (O)").clicked() {
            return NodeContextAction::HideOther;
        }
        if ui.button("Hide other types").clicked() {
            return NodeContextAction::HideOtherTypes;
        }
        if ui
            .add_enabled(has_cluster, egui::Button::new("Hide this cluster"))
            .clicked()
        {
            return NodeContextAction::HideByCluster;
        }
        if ui
            .add_enabled(has_cluster, egui::Button::new("Hide other clusters"))
            .clicked()
        {
            return NodeContextAction::HideByClusterOther;
        }
        if ui.button("Hide unrelated").clicked() {
            return NodeContextAction::HideUnrelated;
        }
        if ui.button("Hide unconnected").clicked() {
            return NodeContextAction::HideUnconnected;
        }
        if ui.button("Hide Orphan Nodes").clicked() {
            return NodeContextAction::HideOrphans;
        }
        if ui.button("Hide Redundant Edges").clicked() {
            return NodeContextAction::HideRedundantEdges;
        }
        let req = ui.add_enabled(has_zoom, egui::Button::new("Hide Semantic Zoom Invisible"));
        if req.clicked() {
            return NodeContextAction::HideZoomInvisible;
        }
        if ui.button("Expand (E)").clicked() {
            return NodeContextAction::Expand(ExpandType::Both);
        }
        if ui.button("Expand Referenced").clicked() {
            return NodeContextAction::Expand(ExpandType::References);
        }
        if ui.button("Expand Referenced By").clicked() {
            return NodeContextAction::Expand(ExpandType::ReverseReferences);
        }
        if ui.button("Expand this type").clicked() {
            return NodeContextAction::ExpandThisType;
        }
        if ui.button("List all Instances of this type").clicked() {
            return NodeContextAction::ShowAllInstanceInTable;
        }
        if ui.button("Lock Position").clicked() {
            return NodeContextAction::ChangeLockPosition(true);
        }
        if ui.button("Unlock Position").clicked() {
            return NodeContextAction::ChangeLockPosition(false);
        }
        NodeContextAction::None
    }
}

impl RdfGlanceApp {
    pub fn set_hidden_predicates(&mut self, predicate_indices: &[IriIndex]) -> Result<(), &'static str> {
        let mut hidden_predicates = SortedVec::new();
        for predicate in predicate_indices {
            hidden_predicates.add(*predicate);
        }
        let mut edges = self
            .visible_nodes
            .edges
            .write()
            .map_err(|_| "graph edges lock is poisoned")?;
        self.ui_state.hidden_predicates = hidden_predicates;
        update_edges_groups(&mut edges, &self.ui_state.hidden_predicates);
        drop(edges);
        self.visible_nodes
            .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
        Ok(())
    }

    pub fn show_graph(&mut self, ui: &mut egui::Ui) -> NodeAction {
        let mut node_to_click: NodeAction = NodeAction::None;
        let mut fit_selection = None;
        if self.visible_nodes.nodes.read().unwrap().is_empty() {
            ui.heading(concatcp!(
                "No nodes to display. Go to tables or browser and add a node to graph using button with ",
                ICON_GRAPH
            ));
            let button_text = egui::RichText::new(concatcp!(ICON_ROCKET, "Start visual graph from analyze")).size(16.0);
            let s_but = egui::Button::new(button_text).fill(primary_color(ui.visuals()));
            if ui.add(s_but).clicked() {
                if let Ok(rdf_data) = self.rdf_data.read() {
                    let mut node_change_context = NodeChangeContext {
                        visible_nodes: &mut self.visible_nodes,
                        config: &self.persistent_data.config_data,
                    };
                    if rdf_data.init_visual_graph(&mut node_change_context, &self.ui_state.hidden_predicates) {
                        self.visible_nodes
                            .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                    }
                }
            }
            if !self.visible_nodes.undo_stack.is_empty() || !self.visible_nodes.redo_stack.is_empty() {
                ui.horizontal(|ui| {
                    let undo_button =
                        ui.add_enabled(!self.visible_nodes.undo_stack.is_empty(), egui::Button::new(ICON_UNDO));
                    if undo_button.on_hover_text("Undo").clicked()
                        || ui.input(|i| i.modifiers.command && i.key_pressed(Key::Z))
                    {
                        self.visible_nodes
                            .undo(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                    }
                    let redo_button =
                        ui.add_enabled(!self.visible_nodes.redo_stack.is_empty(), egui::Button::new(ICON_REDO));
                    if redo_button.on_hover_text("Redo").clicked()
                        || ui.input(|i| i.modifiers.command && i.key_pressed(Key::Y))
                    {
                        self.visible_nodes
                            .redo(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                    }
                });
            }
            return NodeAction::None;
        }
        ui.horizontal(|ui| {
            let undo_button = ui.add_enabled(!self.visible_nodes.undo_stack.is_empty(), egui::Button::new(ICON_UNDO));
            if undo_button.on_hover_text("Undo").clicked() || ui.input(|i| i.modifiers.command && i.key_pressed(Key::Z))
            {
                self.visible_nodes
                    .undo(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
            }
            let redo_button = ui.add_enabled(!self.visible_nodes.redo_stack.is_empty(), egui::Button::new(ICON_REDO));
            if redo_button.on_hover_text("Redo").clicked() || ui.input(|i| i.modifiers.command && i.key_pressed(Key::Y))
            {
                self.visible_nodes
                    .redo(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
            }
            if ui.button(ICON_EXPAND).on_hover_text("Expand Nodes (+)").clicked()
                || ui.input(|i| i.key_pressed(Key::Plus))
            {
                if let Ok(rdf_data) = self.rdf_data.read() {
                    let mut node_change_context = NodeChangeContext {
                        visible_nodes: &mut self.visible_nodes,
                        config: &self.persistent_data.config_data,
                    };
                    if rdf_data.expand_all(&mut node_change_context, &self.ui_state.hidden_predicates) {
                        self.visible_nodes
                            .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                    }
                }
            }
            if ui
                .button(ICON_UNEXPAND)
                .on_hover_text("Unexpand Nodes, Remove Leaves (-)")
                .clicked()
                || ui.input(|i| i.key_pressed(Key::Minus))
            {
                if let Ok(rdf_data) = self.rdf_data.read() {
                    let mut node_change_context = NodeChangeContext {
                        visible_nodes: &mut self.visible_nodes,
                        config: &self.persistent_data.config_data,
                    };
                    if rdf_data.unexpand_all(&mut node_change_context, &self.ui_state.hidden_predicates) {
                        self.visible_nodes
                            .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                    }
                }
            }
            if ui
                .button(ICON_CENTER)
                .on_hover_text("Center Graph and reset zoom (Home)")
                .clicked()
                || ui.input(|i| i.key_pressed(Key::Home))
            {
                self.graph_state.scene_rect = Rect::ZERO;
                self.visible_nodes.to_center();
            }
            if ui.button("\u{26f6}").on_hover_text("Fit all visible nodes").clicked() {
                fit_selection = Some(false);
            }
            if ui.button("\u{25a3}").on_hover_text("Fit selection").clicked() {
                fit_selection = Some(true);
            }
            if self.visible_nodes.has_semantic_zoom {
                ui.label("Semantic zoom");
                ui.add(Slider::new(&mut self.ui_state.semantic_zoom_magnitude, 1..=10));
            }
            self.visible_nodes.show_handle_layout_ui(
                ui,
                &self.persistent_data.config_data,
                &self.ui_state.hidden_predicates,
            );
            ui.label("nodes force");
            let response = ui.add(Slider::new(
                &mut self.persistent_data.config_data.m_repulsion_constant,
                0.1..=8.0,
            ));
            if response.changed() {
                if let Some(layout_handle) = &self.visible_nodes.layout_handle {
                    let _ = layout_handle
                        .update_sender
                        .send(LayoutConfUpdate::UpdateRepulsionConstant(
                            self.persistent_data.config_data.m_repulsion_constant,
                        ));
                } else {
                    self.visible_nodes
                        .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                }
            }
            ui.label("edges force");
            let response = ui.add(Slider::new(
                &mut self.persistent_data.config_data.m_attraction_factor,
                0.02..=3.0,
            ));
            if response.changed() {
                if let Some(layout_handle) = &self.visible_nodes.layout_handle {
                    let _ = layout_handle
                        .update_sender
                        .send(LayoutConfUpdate::UpdateAttractionFactor(
                            self.persistent_data.config_data.m_attraction_factor,
                        ));
                } else {
                    self.visible_nodes
                        .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                }
            }
            if ui
                .selectable_label(self.ui_state.show_labels, ICON_LABEL)
                .on_hover_text("Show Node Labels")
                .clicked()
            {
                self.ui_state.show_labels = !self.ui_state.show_labels;
            }
            if ui
                .selectable_label(self.ui_state.show_num_hidden_refs, ICON_NUMBER)
                .on_hover_text("Show Number of unexpanded references")
                .clicked()
            {
                self.ui_state.show_num_hidden_refs = !self.ui_state.show_num_hidden_refs;
            }
            if ui
                .selectable_label(self.ui_state.fade_unselected, ICON_HIGHLIGHT)
                .on_hover_text("Highlight selected nodes and related")
                .clicked()
            {
                self.ui_state.fade_unselected = !self.ui_state.fade_unselected;
            }
            if ui
                .button(ICON_CLEAN_ALL)
                .on_hover_text("Remove all nodes and edges from graph")
                .clicked()
            {
                self.visible_nodes.clean_all();
            }
            if ui.button(ICON_EXPORT).on_hover_text("Export as SVG file").clicked() {
                self.export_svg_dialog();
            }
            let help_but = ui.button(ICON_HELP);
            if help_but.clicked() {
                self.help_open = true;
            }
            if self.help_open {
                egui::Window::new("Quick Help")
                    .collapsible(false)
                    .resizable(false)
                    .default_size([300.0, 100.0])
                    .default_pos(help_but.rect.left_bottom())
                    .open(&mut self.help_open) // Small window
                    .show(ui.ctx(), |ui| {
                        ui.label(
                            "Use right mouse click on node to open context Menu

- Zoom use Ctrl + mouse wheel
- Right mouse button down and drag to translate
- Left mouse down and move for rectangle select
- Shift Down for multiple select

Expand Relations - double click on node",
                        );
                    });
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .selectable_label(self.ui_state.show_properties, ICON_PROPERTIES)
                    .on_hover_text("Show/Hide  Node Properties Panel")
                    .clicked()
                {
                    self.ui_state.show_properties = !self.ui_state.show_properties;
                }
            });
        });
        match self.ui_state.style_edit {
            StyleEdit::Node(type_style_edit) => {
                self.display_node_style(ui, type_style_edit);
            }
            StyleEdit::Edge(edge_style_edit) => {
                self.display_edge_style(ui, edge_style_edit);
            }
            StyleEdit::None => {
                if self.ui_state.show_properties {
                    egui::Panel::right("right_panel").exact_size(500.0).show(ui, |ui| {
                        egui::ScrollArea::both().show(ui, |ui| {
                            node_to_click = self.display_node_details(ui);
                        });
                    });
                    egui::CentralPanel::default().show(ui, |ui| {
                        self.display_graph_with_fit(ui, &mut node_to_click, fit_selection);
                    });
                } else {
                    self.display_graph_with_fit(ui, &mut node_to_click, fit_selection);
                }
            }
        }
        node_to_click
    }

    pub fn display_node_details(&mut self, ui: &mut egui::Ui) -> NodeAction {
        let mut node_to_click = NodeAction::None;
        if let Some(iri_index) = &self.ui_state.selected_node {
            if let Some(node_pos) = self.visible_nodes.get_pos(*iri_index) {
                if let Ok(rdf_data) = self.rdf_data.read() {
                    let current_node = rdf_data.node_data.get_node_by_index(*iri_index);
                    if let Some((current_node_iri, current_node)) = current_node {
                        if ui.link(current_node_iri).clicked() {
                            node_to_click = NodeAction::BrowseNode(*iri_index);
                        }
                        ui.horizontal(|ui| {
                            ui.strong("Types:");
                            let label_context = LabelContext::new(
                                self.ui_state.display_language,
                                self.persistent_data.config_data.iri_display,
                                &rdf_data.prefix_manager,
                            );
                            for type_index in &current_node.types {
                                let type_label = rdf_data.node_data.type_display(
                                    *type_index,
                                    &label_context,
                                    &rdf_data.node_data.indexers,
                                );
                                if ui.button(type_label.as_str()).clicked() {
                                    node_to_click = NodeAction::ShowType(*type_index);
                                }
                                if ui.button(ICON_WRENCH).clicked() {
                                    self.ui_state.style_edit = StyleEdit::Node(*type_index);
                                }
                            }
                        });
                        let mut check_lock: Option<bool> = None;
                        if let Ok(node_positions) = self.visible_nodes.positions.read() {
                            if let Some(position) = node_positions.get(node_pos) {
                                if ui
                                    .selectable_label(position.locked, ICON_KEY)
                                    .on_hover_text("Lock Position for Layout")
                                    .clicked()
                                {
                                    check_lock = Some(!position.locked);
                                }
                            }
                        }
                        if let Some(check_lock) = check_lock {
                            if let Ok(mut node_positions) = self.visible_nodes.positions.write() {
                                if let Some(position) = node_positions.get_mut(node_pos) {
                                    position.locked = check_lock;
                                }
                            }
                        }
                        ui.add_space(10.0);
                        if !current_node.properties.is_empty() {
                            let available_width = (ui.available_width() - 100.0).max(400.0);
                            ui.strong("Data Properties:");
                            egui::Grid::new("properties")
                                .striped(true)
                                .max_col_width(available_width)
                                .show(ui, |ui| {
                                    let label_context = LabelContext::new(
                                        self.ui_state.display_language,
                                        self.persistent_data.config_data.iri_display,
                                        &rdf_data.prefix_manager,
                                    );
                                    for (predicate_index, prop_value) in &current_node.properties {
                                        if self.persistent_data.config_data.suppress_other_language_data {
                                            if let Literal::LangString(lang, _) = prop_value {
                                                if *lang != self.ui_state.display_language {
                                                    if *lang == 0 && self.ui_state.display_language != 0 {
                                                        // it is fallback language so display if real language could not be found
                                                        let mut found = false;
                                                        for (predicate_index2, prop_value2) in &current_node.properties
                                                        {
                                                            if predicate_index2 == predicate_index
                                                                && prop_value2 != prop_value
                                                            {
                                                                if let Literal::LangString(lang, _) = prop_value2 {
                                                                    if *lang == self.ui_state.display_language {
                                                                        found = true;
                                                                        break;
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        if found {
                                                            continue;
                                                        }
                                                    } else {
                                                        continue;
                                                    }
                                                }
                                            }
                                        }
                                        let predicate_label = rdf_data.node_data.predicate_display(
                                            *predicate_index,
                                            &label_context,
                                            &rdf_data.node_data.indexers,
                                        );
                                        let lab_button = egui::Button::new(predicate_label.as_str());
                                        let lab_button_response = ui.add(lab_button);
                                        if lab_button_response.clicked() {
                                            for node_type_index in current_node.types.iter() {
                                                self.visualization_style
                                                    .update_label(*node_type_index, *predicate_index);
                                            }
                                        }
                                        lab_button_response
                                            .on_hover_text("Set this property as label for the node type");
                                        ui.label(prop_value.as_str_ref(&rdf_data.node_data.indexers));
                                        ui.end_row();
                                    }
                                });
                        }
                        if !current_node.references.is_empty() {
                            ui.add_space(10.0);
                            ui.strong("References");
                            let mut reference_state: HashMap<IriIndex, ReferencesState> = HashMap::new();
                            let mut references: Vec<IriIndex> = Vec::new();
                            for (predicate_index, ref_iri) in &current_node.references {
                                let is_visible = self.visible_nodes.contains(*ref_iri);
                                if references.contains(predicate_index) {
                                    let reference_state = reference_state.get_mut(predicate_index).unwrap();
                                    reference_state.count += 1;
                                    if is_visible {
                                        reference_state.visible += 1;
                                    }
                                } else {
                                    references.push(*predicate_index);
                                    reference_state.insert(
                                        *predicate_index,
                                        ReferencesState {
                                            count: 1,
                                            visible: if is_visible { 1 } else { 0 },
                                        },
                                    );
                                }
                            }
                            let label_context = LabelContext::new(
                                self.ui_state.display_language,
                                self.persistent_data.config_data.iri_display,
                                &rdf_data.prefix_manager,
                            );
                            for reference_index in references.iter() {
                                ui.horizontal(|ui| {
                                    let reference_label = rdf_data.node_data.predicate_display(
                                        *reference_index,
                                        &label_context,
                                        &rdf_data.node_data.indexers,
                                    );
                                    if ui.button(reference_label.as_str()).clicked() {
                                        let mut nodes_to_add: Vec<(IriIndex, IriIndex)> = Vec::new();
                                        for (predicate_index, ref_iri) in &current_node.references {
                                            if predicate_index == reference_index {
                                                nodes_to_add.push((*iri_index, *ref_iri));
                                            }
                                        }
                                        add_property_nodes(
                                            &mut self.visible_nodes,
                                            &nodes_to_add,
                                            &rdf_data.node_data,
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                    if ui
                                        .button("*")
                                        .on_hover_text("Recursively expand this relation")
                                        .clicked()
                                    {
                                        let nodes_to_add = recursive_property_nodes(
                                            &rdf_data.node_data,
                                            *iri_index,
                                            *reference_index,
                                            ExpandType::References,
                                        );
                                        add_property_nodes(
                                            &mut self.visible_nodes,
                                            &nodes_to_add,
                                            &rdf_data.node_data,
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                    let edge_style_button = egui::Button::new(ICON_WRENCH).fill(
                                        self.visualization_style
                                            .get_predicate_color(*reference_index, ui.visuals().dark_mode),
                                    );
                                    if ui.add(edge_style_button).clicked() {
                                        self.ui_state.style_edit = StyleEdit::Edge(*reference_index);
                                    }
                                    let ext_button = ui.button("➕");
                                    // ext_button.show_tooltip_text("Extend this relation for all visible nodes");
                                    if ext_button.clicked() {
                                        let mut nodes_to_add: Vec<(IriIndex, IriIndex)> = Vec::new();
                                        for visible_index in self.visible_nodes.nodes.read().unwrap().iter() {
                                            let visible_node =
                                                rdf_data.node_data.get_node_by_index(visible_index.node_index);
                                            if let Some((_v_node_iri, visible_node)) = visible_node {
                                                for (predicate_index, ref_iri) in &visible_node.references {
                                                    if predicate_index == reference_index {
                                                        nodes_to_add.push((visible_index.node_index, *ref_iri));
                                                    }
                                                }
                                            }
                                        }
                                        add_property_nodes(
                                            &mut self.visible_nodes,
                                            &nodes_to_add,
                                            &rdf_data.node_data,
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                    let reference_state = reference_state.get(reference_index).unwrap();
                                    let state = format!("{}/{}", reference_state.count, reference_state.visible);
                                    ui.label(state);
                                    if self.ui_state.hidden_predicates.contains(*reference_index) {
                                        let show_but = ui.button("👁");
                                        // show_but.show_tooltip_text("Show all relations of this type");
                                        if show_but.clicked() {
                                            self.ui_state.hidden_predicates.remove(*reference_index);
                                            if let Ok(mut edges) = self.visible_nodes.edges.write() {
                                                update_edges_groups(&mut edges, &self.ui_state.hidden_predicates);
                                            }
                                            self.visible_nodes.start_layout(
                                                &self.persistent_data.config_data,
                                                &self.ui_state.hidden_predicates,
                                            );
                                        }
                                    } else {
                                        let hide_but = ui.button("❌");
                                        // hide_but.show_tooltip_text("Hide all relations of this type");
                                        if hide_but.clicked() {
                                            self.ui_state.hidden_predicates.add(*reference_index);
                                            if let Ok(mut edges) = self.visible_nodes.edges.write() {
                                                update_edges_groups(&mut edges, &self.ui_state.hidden_predicates);
                                            }
                                            self.visible_nodes.start_layout(
                                                &self.persistent_data.config_data,
                                                &self.ui_state.hidden_predicates,
                                            );
                                        }
                                    }
                                });
                            }
                        }
                        if !current_node.reverse_references.is_empty() {
                            ui.add_space(10.0);
                            ui.strong("Referenced by");
                            let mut reference_state: HashMap<IriIndex, ReferencesState> = HashMap::new();
                            let mut references: Vec<IriIndex> = Vec::new();
                            for (predicate_index, ref_iri) in &current_node.reverse_references {
                                let is_visible = self.visible_nodes.contains(*ref_iri);
                                if references.contains(predicate_index) {
                                    let reference_state = reference_state.get_mut(predicate_index).unwrap();
                                    reference_state.count += 1;
                                    if is_visible {
                                        reference_state.visible += 1;
                                    }
                                } else {
                                    references.push(*predicate_index);
                                    reference_state.insert(
                                        *predicate_index,
                                        ReferencesState {
                                            count: 1,
                                            visible: if is_visible { 1 } else { 0 },
                                        },
                                    );
                                }
                            }
                            let label_context = LabelContext::new(
                                self.ui_state.display_language,
                                self.persistent_data.config_data.iri_display,
                                &rdf_data.prefix_manager,
                            );
                            for reference_index in references.iter() {
                                ui.horizontal(|ui| {
                                    let reference_label = rdf_data.node_data.predicate_display(
                                        *reference_index,
                                        &label_context,
                                        &rdf_data.node_data.indexers,
                                    );
                                    if ui.button(reference_label.as_str()).clicked() {
                                        let mut nodes_to_add: Vec<(IriIndex, IriIndex)> = Vec::new();
                                        for (predicate_index, ref_iri) in &current_node.reverse_references {
                                            if predicate_index == reference_index {
                                                nodes_to_add.push((*iri_index, *ref_iri));
                                            }
                                        }
                                        add_property_nodes(
                                            &mut self.visible_nodes,
                                            &nodes_to_add,
                                            &rdf_data.node_data,
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                    if ui
                                        .button("*")
                                        .on_hover_text("Recursively expand this relation")
                                        .clicked()
                                    {
                                        let nodes_to_add = recursive_property_nodes(
                                            &rdf_data.node_data,
                                            *iri_index,
                                            *reference_index,
                                            ExpandType::ReverseReferences,
                                        );
                                        add_property_nodes(
                                            &mut self.visible_nodes,
                                            &nodes_to_add,
                                            &rdf_data.node_data,
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                    let edge_style_button = egui::Button::new(ICON_WRENCH).fill(
                                        self.visualization_style
                                            .get_predicate_color(*reference_index, ui.visuals().dark_mode),
                                    );
                                    if ui.add(edge_style_button).clicked() {
                                        self.ui_state.style_edit = StyleEdit::Edge(*reference_index);
                                    }
                                    if ui.button("➕").clicked() {
                                        let mut nodes_to_add: Vec<(IriIndex, IriIndex)> = Vec::new();
                                        for node_layout in self.visible_nodes.nodes.read().unwrap().iter() {
                                            let visible_node =
                                                rdf_data.node_data.get_node_by_index(node_layout.node_index);
                                            if let Some((_, visible_node)) = visible_node {
                                                for (predicate_index, ref_iri) in &visible_node.reverse_references {
                                                    if predicate_index == reference_index {
                                                        nodes_to_add.push((node_layout.node_index, *ref_iri));
                                                    }
                                                }
                                            }
                                        }
                                        add_property_nodes(
                                            &mut self.visible_nodes,
                                            &nodes_to_add,
                                            &rdf_data.node_data,
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                    let reference_state = reference_state.get(reference_index).unwrap();
                                    let state = format!("{}/{}", reference_state.count, reference_state.visible);
                                    ui.label(state);
                                    if self.ui_state.hidden_predicates.contains(*reference_index) {
                                        if ui.button("👁").clicked() {
                                            self.ui_state.hidden_predicates.remove(*reference_index);
                                            if let Ok(mut edges) = self.visible_nodes.edges.write() {
                                                update_edges_groups(&mut edges, &self.ui_state.hidden_predicates);
                                            }
                                            self.visible_nodes.start_layout(
                                                &self.persistent_data.config_data,
                                                &self.ui_state.hidden_predicates,
                                            );
                                        }
                                    } else if ui.button("❌").clicked() {
                                        self.ui_state.hidden_predicates.add(*reference_index);
                                        if let Ok(mut edges) = self.visible_nodes.edges.write() {
                                            update_edges_groups(&mut edges, &self.ui_state.hidden_predicates);
                                        }
                                        self.visible_nodes.start_layout(
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                });
                            }
                        }
                    }
                }
            }
        } else {
            ui.label("no node selected");
        }
        node_to_click
    }

    pub fn display_graph(&mut self, ui: &mut egui::Ui, node_browse: &mut NodeAction) {
        self.display_graph_with_fit(ui, node_browse, None);
    }

    pub fn fit_all(&mut self, available: Vec2) {
        if let Some(rect) = fit_graph_rect(&self.visible_nodes, &self.ui_state, available, false) {
            self.graph_state.scene_rect = rect;
        }
    }

    pub fn fit_selection(&mut self, available: Vec2) {
        if let Some(rect) = fit_graph_rect(&self.visible_nodes, &self.ui_state, available, true) {
            self.graph_state.scene_rect = rect;
        }
    }

    fn display_graph_with_fit(&mut self, ui: &mut egui::Ui, node_browse: &mut NodeAction, fit_selection: Option<bool>) {
        self.ui_state.screenshot_content_rect = Some(ui.available_rect_before_wrap().intersect(ui.clip_rect()));
        if let Some(selection) = fit_selection.or(self.graph_state.pending_fit_selection.take()) {
            if selection {
                self.fit_selection(ui.available_size_before_wrap());
            } else {
                self.fit_all(ui.available_size_before_wrap());
            }
        }
        let mut node_count = 0;
        let mut edge_count = 0;
        let mut secondary_clicked = false;
        let mut is_shift_down = false;
        let mut single_clicked = false;
        let mut double_clicked = false;
        let mut primary_down = false;
        let mut secondary_down: bool = false;
        let mut was_context_click = false;
        let mut node_to_click: Option<IriIndex> = None;
        let mut node_to_hover: Option<IriIndex> = None;
        let mut was_action = false;
        let mut start_translate = false;

        let ctx = &ui.ctx().clone();
        let global_mouse_pos = ctx.pointer_hover_pos().unwrap_or(Pos2::new(0.0, 0.0));
        let global_rect = ui.min_rect();

        let scene = egui::Scene::new()
            .max_inner_size(GRAPH_SCENE_SIZE)
            .zoom_range(f32::EPSILON..=4.0);
        let popup_id = ui.make_persistent_id("node_context_menu");
        let is_context_menu_open = Popup::is_id_open(ctx, popup_id);
        let mut translation_vec: Option<Vec2> = None;
        let mut zoom: Option<f32> = None;
        let mut put_selection_rect: Option<Rect> = None;
        let mut scaling: f32 = 1.0;

        if let Ok(rdf_data) = self.rdf_data.read() {
            scene.show(ui, &mut self.graph_state.scene_rect, |ui| {
                let size = ui.available_size();

                let (id, rect) = ui.allocate_space(size);
                let painter = ui.painter();

                let center = rect.center();

                // The code is complicated because of event handling, especially for click and dragging
                // If node is clicked/dragged the event should not be propagated to scene layer
                // so we need to handle events manually by input and if input are consumed
                // after it create big interact area that consume all events

                let transform = ctx.layer_transform_to_global(ui.layer_id());
                let mouse_pos = if let Some(transform) = transform {
                    let local_mouse_pos = ctx.pointer_hover_pos().unwrap_or(Pos2::new(0.0, 0.0));
                    scaling = transform.scaling;
                    transform.inverse() * local_mouse_pos
                } else {
                    Pos2::new(0.0, 0.0)
                };
                let mut node_selection_move = NodeSelectionMove::None;
                ctx.input(|input| {
                    single_clicked = input.pointer.button_clicked(egui::PointerButton::Primary);
                    secondary_clicked = input.pointer.button_clicked(egui::PointerButton::Secondary);
                    double_clicked = input.pointer.button_double_clicked(egui::PointerButton::Primary);
                    primary_down = input.pointer.button_pressed(egui::PointerButton::Primary)
                        && global_rect.contains(global_mouse_pos);
                    secondary_down = input.pointer.button_pressed(egui::PointerButton::Secondary);
                    is_shift_down = input.modifiers.shift;
                    if input.pointer.button_released(egui::PointerButton::Primary) {
                        self.ui_state.node_to_drag = None;
                        if let Some(selection_start_rect) = self.ui_state.selection_start_rect.take() {
                            let sel_rect = Rect::from_two_pos(selection_start_rect, mouse_pos);
                            if sel_rect.size().min_elem() > 5.0 {
                                put_selection_rect = Some(sel_rect);
                                if !is_shift_down {
                                    self.ui_state.selected_node = None;
                                    self.ui_state.selected_nodes.clear();
                                }
                            }
                        }
                        self.ui_state.selection_start_rect = None;
                    }
                    if input.pointer.button_released(egui::PointerButton::Secondary) {
                        self.ui_state.translate_drag = None;
                    }
                    if !is_context_menu_open {
                        if self.ui_state.context_menu_node.is_some() {
                            self.ui_state.context_menu_opened_by_keyboard = false;
                            self.ui_state.context_menu_node = None;
                        }
                        if input.modifiers.is_none() {
                            if input.key_pressed(egui::Key::ArrowUp) {
                                node_selection_move = NodeSelectionMove::Up;
                            } else if input.key_pressed(egui::Key::ArrowDown) {
                                node_selection_move = NodeSelectionMove::Down;
                            } else if input.key_pressed(egui::Key::ArrowLeft) {
                                node_selection_move = NodeSelectionMove::Left;
                            } else if input.key_pressed(egui::Key::ArrowRight) {
                                node_selection_move = NodeSelectionMove::Right;
                            }
                        } else if input.modifiers.ctrl {
                            // Translate the scene by keyboard
                            if input.key_pressed(egui::Key::ArrowUp) {
                                translation_vec = Some(Vec2::new(0.0, 20.0))
                            } else if input.key_pressed(egui::Key::ArrowDown) {
                                translation_vec = Some(Vec2::new(0.0, -20.0))
                            } else if input.key_pressed(egui::Key::ArrowLeft) {
                                translation_vec = Some(Vec2::new(20.0, 0.0))
                            } else if input.key_pressed(egui::Key::ArrowRight) {
                                translation_vec = Some(Vec2::new(-20.0, 0.0))
                            }
                        }
                        if input.key_pressed(egui::Key::PageUp) {
                            zoom = Some(0.9);
                        } else if input.key_pressed(egui::Key::PageDown) {
                            zoom = Some(1.1);
                        }
                        if input.modifiers.command && input.key_pressed(Key::A) {
                            self.visible_nodes.select_all(&mut self.ui_state);
                        }
                        // There is currently not defined key for opening context menu so use Shift + F10
                        if input.modifiers.shift && input.key_pressed(egui::Key::F10) {
                            if let Some(selected_index) = self.ui_state.selected_node {
                                if let Ok(pos) = self
                                    .visible_nodes
                                    .nodes
                                    .read()
                                    .unwrap()
                                    .binary_search_by(|e| e.node_index.cmp(&selected_index))
                                {
                                    if let Ok(positions) = self.visible_nodes.positions.read() {
                                        if let Some(transform) = transform {
                                            was_context_click = true;
                                            was_action = true;
                                            let pos = transform * (center + positions[pos].pos.to_vec2());
                                            self.ui_state.context_menu_pos = pos;
                                            self.ui_state.context_menu_opened_by_keyboard = true;
                                            self.ui_state.context_menu_node = Some(selected_index);
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
                let label_context = LabelContext::new(
                    self.ui_state.display_language,
                    self.persistent_data.config_data.iri_display,
                    &rdf_data.prefix_manager,
                );
                edge_count += self.visible_nodes.edges.read().unwrap().len() as u32;
                let mut selected_related_nodes_pos = Vec::new();
                // draw all edges
                // we draw the edges first so the nodes are on top of them
                if self.visible_nodes.show_orthogonal
                    && let Some(orth_edges) = &self.visible_nodes.orth_edges
                {
                    if self.ui_state.fade_unselected {
                        if let Some(selected_node) = &self.ui_state.selected_node {
                            if let Ok(nodes) = self.visible_nodes.nodes.read() {
                                if let Ok(edges) = self.visible_nodes.edges.read() {
                                    let selected_pos = nodes.binary_search_by(|e| e.node_index.cmp(selected_node));
                                    if let Ok(selected_pos) = selected_pos {
                                        selected_related_nodes_pos.push(selected_pos);
                                        for edge in edges.iter() {
                                            if edge.from == selected_pos {
                                                selected_related_nodes_pos.push(edge.to);
                                            } else if edge.to == selected_pos {
                                                selected_related_nodes_pos.push(edge.from);
                                            }
                                        }
                                    }
                                    selected_related_nodes_pos.sort_unstable();
                                    selected_related_nodes_pos.dedup();
                                }
                            }
                        }
                    }
                    if let Ok(individual_node_styles) = self.visible_nodes.individual_node_styles.read() {
                        for orth_edge in orth_edges.edges.iter() {
                            if self.visible_nodes.has_semantic_zoom {
                                if !individual_node_styles[orth_edge.from_node]
                                    .semantic_zoom_interval
                                    .is_visible(self.ui_state.semantic_zoom_magnitude)
                                    || !individual_node_styles[orth_edge.to_node]
                                        .semantic_zoom_interval
                                        .is_visible(self.ui_state.semantic_zoom_magnitude)
                                {
                                    continue;
                                }
                            }

                            let points: Vec<Pos2> =
                                orth_edge.control_points.iter().map(|p| center + p.to_vec2()).collect();
                            let faded = !selected_related_nodes_pos.is_empty()
                                && !(selected_related_nodes_pos.binary_search(&orth_edge.from_node).is_ok()
                                    && selected_related_nodes_pos.binary_search(&orth_edge.to_node).is_ok());

                            let edge_style = self
                                .visualization_style
                                .get_edge_syle(orth_edge.predicate, ui.visuals().dark_mode);
                            let (arrow_pos, arrow_pre) = if orth_edge.from_node < orth_edge.to_node {
                                let len = points.len();
                                (points[len - 1], points[len - 2])
                            } else {
                                (points[0], points[1])
                            };
                            let arrow_unit = (arrow_pos - arrow_pre).normalized();
                            let arrow_angle = std::f32::consts::PI / 6.0; // 30 degrees

                            // Rotate vector by ±arrow_angle to get arrowhead points
                            let cos_theta = arrow_angle.cos();
                            let sin_theta = arrow_angle.sin();
                            let arrow_size = edge_style.arrow_size;

                            let left = arrow_pos
                                - arrow_size
                                    * Vec2::new(
                                        cos_theta * arrow_unit.x - sin_theta * arrow_unit.y,
                                        sin_theta * arrow_unit.x + cos_theta * arrow_unit.y,
                                    );
                            let right = arrow_pos
                                - arrow_size
                                    * Vec2::new(
                                        cos_theta * arrow_unit.x + sin_theta * arrow_unit.y,
                                        -sin_theta * arrow_unit.x + cos_theta * arrow_unit.y,
                                    );

                            let stroke = egui::Stroke::new(edge_style.width, fade_color(edge_style.color, faded));
                            // Draw arrowhead lines
                            match edge_style.target_style {
                                ArrowStyle::Arrow => {
                                    painter.line_segment([arrow_pos, left], stroke);
                                    painter.line_segment([arrow_pos, right], stroke);
                                }
                                ArrowStyle::ArrorTriangle => {
                                    painter.line_segment([arrow_pos, left], stroke);
                                    painter.line_segment([arrow_pos, right], stroke);
                                    painter.line_segment([left, right], stroke);
                                }
                                ArrowStyle::ArrorFilled => {
                                    let shape = Shape::convex_polygon(
                                        vec![arrow_pos, left, right],
                                        edge_style.color,
                                        Stroke::NONE,
                                    );
                                    painter.add(shape);
                                }
                            }
                            let line = egui::Shape::line(points, stroke);
                            painter.add(line);
                        }
                    }
                } else {
                    if let Ok(nodes) = self.visible_nodes.nodes.read() {
                        if let Ok(positions) = self.visible_nodes.positions.read() {
                            if let Ok(individual_node_styles) = self.visible_nodes.individual_node_styles.read() {
                                if let Ok(edges) = self.visible_nodes.edges.read() {
                                    if self.ui_state.fade_unselected {
                                        if let Some(selected_node) = &self.ui_state.selected_node {
                                            let selected_pos =
                                                nodes.binary_search_by(|e| e.node_index.cmp(selected_node));
                                            if let Ok(selected_pos) = selected_pos {
                                                selected_related_nodes_pos.push(selected_pos);
                                                for edge in edges.iter() {
                                                    if edge.from == selected_pos {
                                                        selected_related_nodes_pos.push(edge.to);
                                                    } else if edge.to == selected_pos {
                                                        selected_related_nodes_pos.push(edge.from);
                                                    }
                                                }
                                            }
                                            selected_related_nodes_pos.sort_unstable();
                                            selected_related_nodes_pos.dedup();
                                        }
                                    }
                                    if let Ok(node_shapes) = self.visible_nodes.node_shapes.read() {
                                        for edge in edges.iter() {
                                            if self.ui_state.hidden_predicates.contains(edge.predicate) {
                                                continue;
                                            }
                                            if self.visible_nodes.has_semantic_zoom {
                                                if !individual_node_styles[edge.from]
                                                    .semantic_zoom_interval
                                                    .is_visible(self.ui_state.semantic_zoom_magnitude)
                                                    || !individual_node_styles[edge.to]
                                                        .semantic_zoom_interval
                                                        .is_visible(self.ui_state.semantic_zoom_magnitude)
                                                {
                                                    continue;
                                                }
                                            }

                                            let node_label = || {
                                                let reference_label = rdf_data.node_data.predicate_display(
                                                    edge.predicate,
                                                    &label_context,
                                                    &rdf_data.node_data.indexers,
                                                );
                                                reference_label.as_str().to_owned()
                                            };
                                            let pos1 = center + positions[edge.from].pos.to_vec2();
                                            if edge.from != edge.to {
                                                let node_shape_from = &node_shapes[edge.from];
                                                let node_shape_to = &node_shapes[edge.to];
                                                let pos2 = center + positions[edge.to].pos.to_vec2();
                                                let faded = !selected_related_nodes_pos.is_empty()
                                                    && !(selected_related_nodes_pos.binary_search(&edge.from).is_ok()
                                                        && selected_related_nodes_pos.binary_search(&edge.to).is_ok());
                                                draw_edge(
                                                    painter,
                                                    pos1,
                                                    node_shape_from.size,
                                                    node_shape_from.node_shape,
                                                    pos2,
                                                    node_shape_to.size,
                                                    node_shape_to.node_shape,
                                                    self.visualization_style
                                                        .get_edge_syle(edge.predicate, ui.visuals().dark_mode),
                                                    node_label,
                                                    faded,
                                                    edge.bezier_distance,
                                                    ui.visuals(),
                                                );
                                            } else {
                                                let faded = !selected_related_nodes_pos.is_empty()
                                                    && selected_related_nodes_pos.binary_search(&edge.from).is_err();
                                                let node_shape_from = &node_shapes[edge.from];
                                                draw_self_edge(
                                                    painter,
                                                    pos1,
                                                    node_shape_from.size,
                                                    edge.bezier_distance,
                                                    node_shape_from.node_shape,
                                                    self.visualization_style
                                                        .get_edge_syle(edge.predicate, ui.visuals().dark_mode),
                                                    faded,
                                                    node_label,
                                                    ui.visuals(),
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                if let Some(node_to_drag_index) = &self.ui_state.node_to_drag {
                    if let Some(node_pos) = self.visible_nodes.get_pos(*node_to_drag_index) {
                        if let Ok(mut positions) = self.visible_nodes.positions.write() {
                            positions[node_pos].pos =
                                (mouse_pos - center - self.ui_state.drag_diff.to_vec2()).to_pos2();
                            if self.ui_state.selected_nodes.contains(node_to_drag_index)
                                && self.ui_state.selected_nodes.len() > 1
                            {
                                let drag_diff = mouse_pos - self.ui_state.drag_start;
                                for selected_node in &self.ui_state.selected_nodes {
                                    if selected_node != node_to_drag_index {
                                        if let Some(selected_node_pos) = self.visible_nodes.get_pos(*selected_node) {
                                            positions[selected_node_pos].pos += drag_diff;
                                        }
                                    }
                                }
                                self.ui_state.drag_start = mouse_pos;
                            }
                        }
                    }
                }
                // draw all nodes
                if let Ok(positions) = self.visible_nodes.positions.read() {
                    if let Ok(nodes) = self.visible_nodes.nodes.read() {
                        if let Ok(individual_node_style) = self.visible_nodes.individual_node_styles.read() {
                            let mut next_node_selection = if !matches!(node_selection_move, NodeSelectionMove::None) {
                                let current = self.ui_state.selected_node.and_then(|selected_index| {
                                    nodes
                                        .binary_search_by(|e| e.node_index.cmp(&selected_index))
                                        .ok()
                                        .map(|pos| (selected_index, positions[pos].pos))
                                });
                                NextNodeSelection::new(current, node_selection_move)
                            } else {
                                NextNodeSelection::empty()
                            };
                            let mut new_node_shapes: Option<Vec<NodeShapeData>> =
                                if self.visible_nodes.update_node_shapes {
                                    Some(Vec::with_capacity(nodes.len()))
                                } else {
                                    None
                                };
                            for ((node_pos, node_layout), node_position) in
                                nodes.iter().enumerate().zip(positions.iter())
                            {
                                next_node_selection.consider_node(
                                    node_layout.node_index,
                                    node_position.pos,
                                    &individual_node_style[node_pos],
                                    self.visible_nodes.has_semantic_zoom,
                                    self.ui_state.semantic_zoom_magnitude,
                                );
                                if let Some((object_iri, object)) =
                                    rdf_data.node_data.get_node_by_index(node_layout.node_index)
                                {
                                    if self.visible_nodes.has_semantic_zoom && !self.visible_nodes.update_node_shapes {
                                        if !individual_node_style[node_pos]
                                            .semantic_zoom_interval
                                            .is_visible(self.ui_state.semantic_zoom_magnitude)
                                        {
                                            continue;
                                        }
                                    }
                                    let pos = center + node_position.pos.to_vec2();
                                    if let Some(put_selection_rect) = put_selection_rect {
                                        if put_selection_rect.contains(pos) {
                                            self.ui_state.selected_nodes.insert(node_layout.node_index);
                                        }
                                    }
                                    let faded = !selected_related_nodes_pos.is_empty()
                                        && selected_related_nodes_pos.binary_search(&node_pos).is_err();
                                    let (node_rect, node_shape) = draw_node(
                                        &self.visualization_style,
                                        individual_node_style.get(node_pos),
                                        &rdf_data.node_data.indexers,
                                        &self.ui_state,
                                        &self.persistent_data.config_data,
                                        painter,
                                        object,
                                        object_iri,
                                        pos,
                                        self.ui_state.selected_node == Some(node_layout.node_index)
                                            || self.ui_state.selected_nodes.contains(&node_layout.node_index),
                                        false,
                                        faded,
                                        ui.visuals(),
                                    );
                                    // TODO Error can not refresh nodes_shapes if semantic zoom is enabled.
                                    // because it will produce too few of them
                                    // quick fix always compute new shapes if semantic zoom is 0
                                    if let Some(new_node_shapes) = &mut new_node_shapes {
                                        new_node_shapes.push(NodeShapeData {
                                            node_shape,
                                            size: node_rect.size(),
                                            ..Default::default()
                                        });
                                    }
                                    if self.ui_state.context_menu_node.is_none() || was_action {
                                        if single_clicked && is_overlapping(&node_rect, mouse_pos, node_shape) {
                                            if is_shift_down
                                                && self.ui_state.selected_nodes.contains(&node_layout.node_index)
                                            {
                                                self.ui_state.selected_nodes.remove(&node_layout.node_index);
                                                if let Some(selected_index) = self.ui_state.selected_node {
                                                    if self.ui_state.selected_nodes.is_empty() {
                                                        self.ui_state.selected_node = None;
                                                    } else {
                                                        if self.ui_state.selected_nodes.contains(&selected_index) {
                                                            self.ui_state.selected_node =
                                                                self.ui_state.selected_nodes.iter().next().copied();
                                                        }
                                                    }
                                                }
                                            } else {
                                                self.ui_state.selected_node = Some(node_layout.node_index);
                                                if !is_shift_down {
                                                    self.ui_state.selected_nodes.clear();
                                                }
                                                self.ui_state.selected_nodes.insert(node_layout.node_index);
                                            }
                                            was_action = true;
                                        }
                                        if primary_down
                                            && !self.visible_nodes.show_orthogonal
                                            && is_overlapping(&node_rect, mouse_pos, node_shape)
                                        {
                                            self.ui_state.node_to_drag = Some(node_layout.node_index);
                                            self.ui_state.drag_diff = (mouse_pos - node_rect.center()).to_pos2();
                                            self.ui_state.drag_start = mouse_pos;
                                            was_action = true;
                                        }
                                        if double_clicked && is_overlapping(&node_rect, mouse_pos, node_shape) {
                                            node_to_click = Some(node_layout.node_index);
                                            was_action = true;
                                        }
                                        if secondary_clicked && is_overlapping(&node_rect, mouse_pos, node_shape) {
                                            was_context_click = true;
                                            self.ui_state.context_menu_opened_by_keyboard = false;
                                            self.ui_state.context_menu_pos = global_mouse_pos;
                                            self.ui_state.context_menu_node = Some(node_layout.node_index);
                                            was_action = true;
                                        }
                                    }
                                    if !was_action && is_overlapping(&node_rect, mouse_pos, node_shape) {
                                        node_to_hover = Some(node_layout.node_index);
                                        ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Grabbing);
                                    } else if secondary_down && self.ui_state.translate_drag.is_none() {
                                        start_translate = true;
                                    }
                                    node_count += 1;
                                }
                            }
                            if let Some(new_node_shapes) = new_node_shapes {
                                if let Ok(mut node_shapes) = self.visible_nodes.node_shapes.write() {
                                    *node_shapes = new_node_shapes;
                                    self.visible_nodes.update_node_shapes = false;
                                }
                            }
                            if let Some((next_selected, _pos)) = next_node_selection.next_selected {
                                self.ui_state.selected_node = Some(next_selected);
                                self.ui_state.selected_nodes.clear();
                                self.ui_state.selected_nodes.insert(next_selected);
                            }
                        }
                    }
                }
                /* TODO Unselect node but only in clicked in the graph area
                if primary_down && !was_action {
                    self.ui_state.selected_node = None;
                }
                */
                if node_to_hover.is_none() && self.ui_state.selected_node.is_some() {
                    node_to_hover = self.ui_state.selected_node;
                }
                // redraw hovered or selected node so the label is on the top
                if let Some(node_to_hover) = node_to_hover {
                    let node_layout = self.visible_nodes.get_pos(node_to_hover);
                    if let Some(node_pos) = node_layout {
                        if let Some((object_iri, object)) = rdf_data.node_data.get_node_by_index(node_to_hover) {
                            if let Ok(individual_node_style) = self.visible_nodes.individual_node_styles.read() {
                                if let Ok(positions) = self.visible_nodes.positions.read() {
                                    let pos = center + positions[node_pos].pos.to_vec2();
                                    draw_node(
                                        &self.visualization_style,
                                        individual_node_style.get(node_pos),
                                        &rdf_data.node_data.indexers,
                                        &self.ui_state,
                                        &self.persistent_data.config_data,
                                        painter,
                                        object,
                                        object_iri,
                                        pos,
                                        self.ui_state.selected_node == Some(node_to_hover),
                                        true,
                                        false,
                                        ui.visuals(),
                                    );
                                }
                            }
                        }
                    }
                }
                if primary_down && !was_action {
                    self.ui_state.selection_start_rect = Some(mouse_pos);
                    was_action = true;
                }
                if let Some(selection_start_rect) = self.ui_state.selection_start_rect {
                    let rect = Rect::from_two_pos(selection_start_rect, mouse_pos);
                    painter.rect_stroke(rect, 0.0, ui.visuals().selection.stroke, StrokeKind::Outside);
                    was_action = true;
                }
                // let consume_events = was_action || self.ui_state.node_to_drag.is_some() || node_to_hover.is_some();
                let consume_events = true;
                if consume_events {
                    // ui.max_rect does not give enough
                    // so create a very big rect that capture all area in scene
                    let max_rect: Rect =
                        Rect::from_min_max(Pos2::new(-5_000.0, -5_000.0), Pos2::new(10_000.0, 10_000.0));
                    let _response = ui.interact(max_rect, id, Sense::click_and_drag());
                }
            });
        }
        if start_translate {
            self.ui_state.translate_drag = Some((global_mouse_pos, self.graph_state.scene_rect.min));
            ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Move);
        } else if let Some((start_mouse_pos, start_rect_pos)) = self.ui_state.translate_drag {
            let drag_diff = (start_mouse_pos - global_mouse_pos) / scaling;
            let size = self.graph_state.scene_rect.size();
            self.graph_state.scene_rect.min = start_rect_pos + drag_diff;
            self.graph_state.scene_rect.max = self.graph_state.scene_rect.min + size;
            ui.output_mut(|o| o.cursor_icon = egui::CursorIcon::Move);
        }
        if let Some(translation_vec) = translation_vec {
            self.graph_state.scene_rect = self.graph_state.scene_rect.translate(translation_vec)
        }
        if let Some(zoom) = zoom {
            let center = self.graph_state.scene_rect.center();
            self.graph_state.scene_rect = Rect::from_center_size(center, self.graph_state.scene_rect.size() * zoom);
        }
        if was_context_click {
            Popup::toggle_id(ctx, popup_id);
        } else {
            if !is_context_menu_open && !was_action && secondary_clicked {
                if let Some(current_index) = self.ui_state.selected_node {
                    was_context_click = true;
                    self.ui_state.context_menu_opened_by_keyboard = false;
                    self.ui_state.context_menu_pos = global_mouse_pos;
                    self.ui_state.context_menu_node = Some(current_index);
                    Popup::toggle_id(ctx, popup_id);
                }
            }
        }
        let mut node_action: NodeContextAction = NodeContextAction::None;
        popup_at(ui, popup_id, self.ui_state.context_menu_pos, 200.0, |ui| {
            if let Some(node_index) = self.ui_state.context_menu_node {
                let has_zoom = self.visible_nodes.has_semantic_zoom && self.ui_state.semantic_zoom_magnitude > 1;
                let has_cluster = self.visible_nodes.cluster_of(node_index).is_some();
                node_action = NodeContextAction::show_menu(
                    ui,
                    self.ui_state.context_menu_opened_by_keyboard,
                    has_zoom,
                    has_cluster,
                );
                self.ui_state.context_menu_opened_by_keyboard = false;
                if !matches!(node_action, NodeContextAction::None) {
                    Popup::close_id(ctx, popup_id);
                }
            } else {
                ui.label("no node selected");
            }
        });
        if let Some(menu_action) = self.ui_state.menu_action.take() {
            self.ui_state.context_menu_node = self.ui_state.selected_node;
            node_action = menu_action;
        }
        if let Some(current_index) = self.ui_state.selected_node {
            if matches!(node_action, NodeContextAction::None) {
                ui.input(|i| {
                    if i.key_pressed(Key::E) {
                        node_action = NodeContextAction::Expand(ExpandType::Both);
                        self.ui_state.context_menu_node = Some(current_index);
                    } else if i.key_pressed(Key::H) {
                        node_action = NodeContextAction::Hide;
                        self.ui_state.context_menu_node = Some(current_index);
                    } else if i.key_pressed(Key::O) {
                        node_action = NodeContextAction::HideOther;
                        self.ui_state.context_menu_node = Some(current_index);
                    } else if i.key_pressed(Key::T) {
                        node_action = NodeContextAction::HideThisType;
                        self.ui_state.context_menu_node = Some(current_index);
                    } else if i.key_pressed(Key::Enter) {
                        *node_browse = NodeAction::BrowseNode(current_index);
                        self.ui_state.context_menu_node = Some(current_index);
                    }
                });
            }
        }
        if put_selection_rect.is_some() {
            if self.ui_state.selected_node.is_none() && !self.ui_state.selected_nodes.is_empty() {
                self.ui_state.selected_node = self.ui_state.selected_nodes.iter().next().copied();
            }
        }
        if let Some(current_index) = self.ui_state.context_menu_node {
            if !matches!(node_action, NodeContextAction::None) {
                if let Ok(rdf_data) = self.rdf_data.read() {
                    let current_node = rdf_data.node_data.get_node_by_index(current_index);
                    let mut check_selection = false;
                    if !self.ui_state.selected_nodes.contains(&current_index) {
                        self.ui_state.selected_nodes.insert(current_index);
                    }
                    if let Some((_, current_node)) = current_node {
                        match node_action {
                            NodeContextAction::Hide => {
                                self.visible_nodes
                                    .retain(&self.ui_state.hidden_predicates, false, |node| {
                                        !self.ui_state.selected_nodes.contains(&node.node_index)
                                    });
                                self.visible_nodes
                                    .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                                check_selection = true;
                            }
                            NodeContextAction::HideThisType => {
                                let types = current_node.highest_priority_types(&self.visualization_style);
                                if !types.is_empty() {
                                    self.visible_nodes.retain(&self.ui_state.hidden_predicates, false, |x| {
                                        let node = rdf_data.node_data.get_node_by_index(x.node_index);
                                        if let Some((_, node)) = node {
                                            !node.has_same_type(&types)
                                        } else {
                                            true
                                        }
                                    });
                                    self.visible_nodes.start_layout(
                                        &self.persistent_data.config_data,
                                        &self.ui_state.hidden_predicates,
                                    );
                                } else {
                                    self.visible_nodes.retain(&self.ui_state.hidden_predicates, false, |x| {
                                        let node = rdf_data.node_data.get_node_by_index(x.node_index);
                                        if let Some((_, node)) = node {
                                            !node.types.is_empty()
                                        } else {
                                            true
                                        }
                                    });
                                    self.visible_nodes.start_layout(
                                        &self.persistent_data.config_data,
                                        &self.ui_state.hidden_predicates,
                                    );
                                }
                                check_selection = true;
                            }
                            NodeContextAction::HideOther => {
                                self.visible_nodes.retain(&self.ui_state.hidden_predicates, false, |x| {
                                    x.node_index == current_index
                                });
                                self.visible_nodes
                                    .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                                check_selection = true;
                            }
                            NodeContextAction::HideOtherTypes => {
                                let types = current_node.highest_priority_types(&self.visualization_style);
                                if !types.is_empty() {
                                    let was_change =
                                        self.visible_nodes.retain(&self.ui_state.hidden_predicates, false, |x| {
                                            let node = rdf_data.node_data.get_node_by_index(x.node_index);
                                            if let Some((_, node)) = node {
                                                node.has_same_type(&types)
                                            } else {
                                                false
                                            }
                                        });
                                    if was_change {
                                        self.visible_nodes.start_layout(
                                            &self.persistent_data.config_data,
                                            &self.ui_state.hidden_predicates,
                                        );
                                    }
                                }
                                check_selection = true;
                            }
                            NodeContextAction::HideByCluster | NodeContextAction::HideByClusterOther => {
                                let other = matches!(node_action, NodeContextAction::HideByClusterOther);
                                if self.visible_nodes.hide_by_cluster(
                                    current_index,
                                    other,
                                    &self.ui_state.hidden_predicates,
                                ) {
                                    self.visible_nodes.start_layout(
                                        &self.persistent_data.config_data,
                                        &self.ui_state.hidden_predicates,
                                    );
                                    check_selection = true;
                                }
                            }
                            NodeContextAction::HideUnrelated => {
                                let was_change =
                                    self.visible_nodes.retain(&self.ui_state.hidden_predicates, false, |x| {
                                        if x.node_index == current_index {
                                            return true;
                                        }
                                        current_node
                                            .references
                                            .iter()
                                            .any(|(_predicate_index, ref_iri)| *ref_iri == x.node_index)
                                            || current_node
                                                .reverse_references
                                                .iter()
                                                .any(|(_predicate_index, ref_iri)| *ref_iri == x.node_index)
                                    });
                                if was_change {
                                    self.visible_nodes.start_layout(
                                        &self.persistent_data.config_data,
                                        &self.ui_state.hidden_predicates,
                                    );
                                }
                                check_selection = true;
                            }
                            NodeContextAction::HideUnconnected => {
                                if self
                                    .visible_nodes
                                    .hide_unconnected(current_index, &self.ui_state.hidden_predicates)
                                {
                                    self.visible_nodes.start_layout(
                                        &self.persistent_data.config_data,
                                        &self.ui_state.hidden_predicates,
                                    );
                                }
                                check_selection = true;
                            }
                            NodeContextAction::HideOrphans => {
                                self.visible_nodes.hide_orphans(&self.ui_state.hidden_predicates);
                                check_selection = true;
                            }
                            NodeContextAction::HideRedundantEdges => {
                                self.visible_nodes
                                    .remove_redundant_edges(&self.ui_state.hidden_predicates);
                            }
                            NodeContextAction::HideZoomInvisible => {
                                if self.visible_nodes.has_semantic_zoom && self.ui_state.semantic_zoom_magnitude > 1 {
                                    let to_remove: Vec<usize> = if let Ok(individual_node_styles) =
                                        self.visible_nodes.individual_node_styles.read()
                                    {
                                        let to_remove: Vec<usize> = individual_node_styles
                                            .iter()
                                            .enumerate()
                                            .filter_map(|(index, node_style)| {
                                                if !node_style
                                                    .semantic_zoom_interval
                                                    .is_visible(self.ui_state.semantic_zoom_magnitude)
                                                {
                                                    Some(index)
                                                } else {
                                                    None
                                                }
                                            })
                                            .collect();
                                        to_remove
                                    } else {
                                        Vec::new()
                                    };
                                    self.visible_nodes
                                        .remove_pos_list(&to_remove, &self.ui_state.hidden_predicates);
                                }
                            }
                            NodeContextAction::Expand(expand_type) => {
                                let mut node_change_context = NodeChangeContext {
                                    visible_nodes: &mut self.visible_nodes,
                                    config: &self.persistent_data.config_data,
                                };
                                if rdf_data.expand_node(
                                    &self.ui_state.selected_nodes,
                                    expand_type,
                                    &mut node_change_context,
                                    &self.ui_state.hidden_predicates,
                                ) {
                                    self.visible_nodes.start_layout(
                                        &self.persistent_data.config_data,
                                        &self.ui_state.hidden_predicates,
                                    );
                                }
                            }
                            NodeContextAction::ExpandThisType => {
                                let types = current_node.highest_priority_types(&self.visualization_style);
                                let mut node_change_context = NodeChangeContext {
                                    visible_nodes: &mut self.visible_nodes,
                                    config: &self.persistent_data.config_data,
                                };
                                if rdf_data.expand_all_by_types(
                                    &types,
                                    &mut node_change_context,
                                    &self.ui_state.hidden_predicates,
                                ) {
                                    self.visible_nodes.start_layout(
                                        &self.persistent_data.config_data,
                                        &self.ui_state.hidden_predicates,
                                    );
                                }
                            }
                            NodeContextAction::HideThisTypePreserveEdges => {
                                let types = current_node.types.clone();
                                add_preserved_edges(
                                    &types,
                                    &mut self.visible_nodes,
                                    &rdf_data.node_data,
                                    &self.ui_state.hidden_predicates,
                                );
                                self.visible_nodes.retain(&self.ui_state.hidden_predicates, false, |x| {
                                    let node = rdf_data.node_data.get_node_by_index(x.node_index);
                                    if let Some((_, node)) = node {
                                        !node.has_same_type(&types)
                                    } else {
                                        true
                                    }
                                });
                                self.visible_nodes
                                    .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                            }
                            NodeContextAction::ShowAllInstanceInTable => {
                                let types = current_node.highest_priority_types(&self.visualization_style);
                                if !types.is_empty() {
                                    if let Ok(nodes) = self.visible_nodes.nodes.read() {
                                        let h_type = types[0];
                                        let mut all_instances: Vec<IriIndex> = Vec::new();
                                        for node_layout in nodes.iter() {
                                            let node = rdf_data.node_data.get_node_by_index(node_layout.node_index);
                                            if let Some((_, node)) = node {
                                                if node.types.contains(&h_type) {
                                                    all_instances.push(node_layout.node_index);
                                                }
                                            }
                                        }
                                        *node_browse = NodeAction::ShowTypeInstances(h_type, all_instances);
                                    }
                                }
                            }
                            NodeContextAction::ChangeLockPosition(lock) => {
                                if let Ok(nodes) = self.visible_nodes.nodes.read() {
                                    if let Ok(mut positions) = self.visible_nodes.positions.write() {
                                        for selected_index in self.ui_state.selected_nodes.iter() {
                                            if let Ok(pos) =
                                                nodes.binary_search_by(|e| e.node_index.cmp(selected_index))
                                            {
                                                positions[pos].locked = lock;
                                            }
                                        }
                                    }
                                }
                            }
                            NodeContextAction::None => {
                                // do nothing
                            }
                        }
                        if check_selection {
                            if let Some(selected_node) = self.ui_state.selected_node {
                                if self.visible_nodes.get_pos(selected_node).is_none() {
                                    self.ui_state.selected_node = None;
                                    self.ui_state.selected_nodes.clear();
                                }
                            }
                            self.ui_state
                                .selected_nodes
                                .retain(|node_index| self.visible_nodes.get_pos(*node_index).is_some());
                        }
                    }
                }
                self.ui_state.context_menu_node = None;
            }
        }
        if !was_context_click && (secondary_clicked || single_clicked) {
            if is_context_menu_open {
                self.ui_state.context_menu_node = None;
                Popup::close_id(ctx, popup_id);
            };
        }

        if let Some(node_to_click) = node_to_click {
            if let Ok(rdf_data) = self.rdf_data.read() {
                let mut node_change_context = NodeChangeContext {
                    visible_nodes: &mut self.visible_nodes,
                    config: &self.persistent_data.config_data,
                };
                let mut nodes: BTreeSet<IriIndex> = BTreeSet::new();
                nodes.insert(node_to_click);
                if rdf_data.expand_node(
                    &nodes,
                    ExpandType::Both,
                    &mut node_change_context,
                    &self.ui_state.hidden_predicates,
                ) {
                    self.visible_nodes
                        .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
                }
            }
        }

        if let Ok(rdf_data) = self.rdf_data.read() {
            if let Some(node_to_hover) = node_to_hover {
                if let Some((hover_node_iri, hover_node)) = rdf_data.node_data.get_node_by_index(node_to_hover) {
                    self.status_message.clear();
                    self.status_message.push_str(hover_node.node_label(
                        hover_node_iri,
                        &self.visualization_style,
                        self.persistent_data.config_data.short_iri,
                        self.ui_state.display_language,
                        &rdf_data.node_data.indexers,
                    ));
                }
            } else if let Some(selected_node) = &self.ui_state.selected_node {
                self.status_message.clear();
                if let Some((selected_node_iri, selected_node)) = rdf_data.node_data.get_node_by_index(*selected_node) {
                    self.status_message.push_str(
                        format!(
                            "Nodes: {}, Edges: {} Selected: '{}' #: {}",
                            node_count,
                            edge_count,
                            selected_node.node_label(
                                selected_node_iri,
                                &self.visualization_style,
                                self.persistent_data.config_data.short_iri,
                                self.ui_state.display_language,
                                &rdf_data.node_data.indexers
                            ),
                            self.ui_state.selected_nodes.len()
                        )
                        .as_str(),
                    );
                }
            } else {
                self.status_message.clear();
                self.status_message
                    .push_str(format!("Nodes: {}, Edges: {}", node_count, edge_count).as_str());
            }
        }
    }

    pub fn export_edges<W: io::Write>(
        &self,
        wtr: &mut csv::Writer<W>,
        node_data: &NodeData,
        label_context: &LabelContext,
    ) -> std::io::Result<()> {
        wtr.write_record(["source", "target", "predicate"])?;
        if let Ok(edges) = self.visible_nodes.edges.read() {
            for edge in edges.iter() {
                if !self.ui_state.hidden_predicates.contains(edge.predicate) {
                    let predicate_label =
                        node_data.predicate_display(edge.predicate, label_context, &node_data.indexers);
                    wtr.write_field(edge.from.to_string())?;
                    wtr.write_field(edge.to.to_string())?;
                    wtr.write_field(predicate_label.as_str())?;
                    wtr.write_record(None::<&[u8]>)?;
                }
            }
        }
        wtr.flush()?;
        Ok(())
    }

    pub fn export_nodes<W: io::Write>(
        &self,
        wtr: &mut csv::Writer<W>,
        node_data: &NodeData,
        label_context: &LabelContext,
        styles: &GVisualizationStyle,
    ) -> std::io::Result<()> {
        wtr.write_record(["id", "iri", "type", "label"])?;
        if let Ok(nodes) = self.visible_nodes.nodes.read() {
            for (idx, node) in nodes.iter().enumerate() {
                if let Some((iri, nobject)) = node_data.get_node_by_index(node.node_index) {
                    wtr.write_field(idx.to_string())?;
                    let iri_ref: &str = iri;
                    wtr.write_field(iri_ref)?;
                    let types = nobject.highest_priority_types(styles);
                    if types.is_empty() {
                        wtr.write_field("")?;
                    } else {
                        for type_index in types.iter() {
                            wtr.write_field(
                                node_data
                                    .type_display(*type_index, &label_context, &node_data.indexers)
                                    .as_str(),
                            )?;
                            break;
                        }
                    }
                    let node_label =
                        nobject.node_label(iri_ref, styles, true, label_context.language_index, &node_data.indexers);
                    wtr.write_field(node_label)?;
                    wtr.write_record(None::<&[u8]>)?;
                }
            }
        }
        wtr.flush()?;
        Ok(())
    }
}

pub fn is_overlapping(node_rect: &Rect, pos: Pos2, node_shape: NodeShape) -> bool {
    if node_rect.contains(pos) {
        if node_shape == NodeShape::Circle || node_shape == NodeShape::None {
            let center = node_rect.center();
            let radius = node_rect.width() / 2.0;
            if (pos.x - center.x).powi(2) + (pos.y - center.y).powi(2) < radius.powi(2) {
                return true;
            }
        } else if node_shape == NodeShape::Ellipse {
            let center = node_rect.center();
            let radius_x = node_rect.width() / 2.0;
            let radius_y = node_rect.height() / 2.0;
            if ((pos.x - center.x) / radius_x).powi(2) + ((pos.y - center.y) / radius_y).powi(2) < 1.0 {
                return true;
            }
        } else if node_shape == NodeShape::Rect {
            return true;
        }
        return false;
    }
    false
}

pub fn draw_node(
    visualization_style: &GVisualizationStyle,
    individual_node_style: Option<&IndividualNodeStyleData>,
    indexers: &Indexers,
    ui_state: &UIState,
    config: &Config,
    painter: &Painter,
    node_object: &NObject,
    object_iri: &str,
    pos: Pos2,
    selected: bool,
    highlighted: bool,
    faded: bool,
    visuals: &egui::Visuals,
) -> (Rect, NodeShape) {
    let node_type_style = visualization_style.get_type_style(&node_object.types);
    let type_style = if (visualization_style.use_size_overwrite || visualization_style.use_color_overwrite)
        && individual_node_style.is_some()
    {
        let individual_node_style = individual_node_style.unwrap();
        let overwrite_size = visualization_style.use_size_overwrite && !individual_node_style.size_overwrite.is_nan();
        &NodeStyle {
            color: if visualization_style.use_color_overwrite && individual_node_style.color_overwrite > 0 {
                let lightness = if visuals.dark_mode { 0.3 } else { 0.6 };
                next_distinct_color(individual_node_style.color_overwrite as usize - 1, 0.8, lightness, 200)
            } else {
                node_type_style.color
            },
            priority: 100,
            label_index: node_type_style.label_index,
            node_shape: if overwrite_size {
                NodeShape::Circle
            } else {
                node_type_style.node_shape
            },
            node_size: if overwrite_size {
                NodeSize::Fixed
            } else {
                node_type_style.node_size
            },
            width: if overwrite_size {
                individual_node_style.size_overwrite
            } else {
                node_type_style.width
            },
            height: node_type_style.height,
            border_width: node_type_style.border_width,
            border_color: node_type_style.border_color,
            corner_radius: node_type_style.corner_radius,
            max_lines: node_type_style.max_lines,
            label_position: node_type_style.label_position,
            label_max_width: node_type_style.label_max_width,
            font_size: node_type_style.font_size,
            label_color: node_type_style.label_color,
            icon_style: None,
            is_default: false,
        }
    } else {
        node_type_style
    };
    let node_label = node_object.node_label(
        object_iri,
        visualization_style,
        config.short_iri,
        ui_state.display_language,
        indexers,
    );
    let display_num_hidden_refs = if ui_state.show_num_hidden_refs {
        individual_node_style.map_or(0, |f| f.hidden_references)
    } else {
        0
    };
    draw_node_label(
        painter,
        node_label,
        type_style,
        pos,
        selected,
        highlighted,
        faded,
        ui_state.show_labels,
        display_num_hidden_refs,
        visuals,
    )
}

pub fn update_layout_edges(
    new_nodes: &NeighborPos,
    layout_nodes: &mut SortedNodeLayout,
    node_data: &NodeData,
    hidden_predicates: &SortedVec,
) {
    let mut visited_nodes: HashSet<IriIndex> = HashSet::with_capacity(new_nodes.nodes.len());
    if let Ok(mut edges) = layout_nodes.edges.write() {
        if let Ok(mut individal_node_styles) = layout_nodes.individual_node_styles.write() {
            for node_index in new_nodes.iter_values() {
                if let Some(node_pos) = layout_nodes.get_pos(*node_index) {
                    if let Some((_str, nobject)) = node_data.get_node_by_index(*node_index) {
                        for (pred_index, ref_iri) in nobject.references.iter() {
                            if *ref_iri == *node_index {
                                let edge = Edge {
                                    from: node_pos,
                                    to: node_pos,
                                    predicate: *pred_index,
                                    bezier_distance: 0.0,
                                };
                                edges.push(edge);
                            } else if !visited_nodes.contains(ref_iri) {
                                if let Some(ref_pos) = layout_nodes.get_pos(*ref_iri) {
                                    let edge = Edge {
                                        from: node_pos,
                                        to: ref_pos,
                                        predicate: *pred_index,
                                        bezier_distance: 0.0,
                                    };
                                    edges.push(edge);
                                    if let Some(other_style) = individal_node_styles.get_mut(ref_pos) {
                                        if other_style.hidden_references > 0 {
                                            other_style.hidden_references -= 1;
                                        }
                                    }
                                } else {
                                    if let Some(indivial_node_style) = individal_node_styles.get_mut(node_pos) {
                                        indivial_node_style.hidden_references += 1;
                                    }
                                }
                            }
                        }
                        for (pred_index, ref_iri) in nobject.reverse_references.iter() {
                            if *ref_iri != *node_index && !visited_nodes.contains(ref_iri) {
                                if let Some(ref_pos) = layout_nodes.get_pos(*ref_iri) {
                                    let edge = Edge {
                                        from: ref_pos,
                                        to: node_pos,
                                        predicate: *pred_index,
                                        bezier_distance: 0.0,
                                    };
                                    edges.push(edge);
                                    if let Some(other_style) = individal_node_styles.get_mut(ref_pos) {
                                        if other_style.hidden_references > 0 {
                                            other_style.hidden_references -= 1;
                                        }
                                    }
                                } else {
                                    if let Some(indivial_node_style) = individal_node_styles.get_mut(node_pos) {
                                        indivial_node_style.hidden_references += 1;
                                    }
                                }
                            }
                        }
                    }
                }
                visited_nodes.insert(*node_index);
            }
            /*
            println!("Layout edges: {}", layout_nodes.edges.len());
            for edge in layout_nodes.edges.iter_mut() {
                println!("Edge: {} -> {}", edge.from, edge.to);
            }
             */
            update_edges_groups(&mut edges, hidden_predicates);
        }
    }
}

pub fn add_preserved_edges(
    hidden_types: &[IriIndex],
    layout_nodes: &mut SortedNodeLayout,
    node_data: &NodeData,
    hidden_predicates: &SortedVec,
) {
    if let Ok(mut edges) = layout_nodes.edges.write() {
        if let Ok(nodes) = layout_nodes.nodes.read() {
            let mut positions_to_preserve: Vec<usize> = Vec::new();
            for (pos, node_layout) in nodes.iter().enumerate() {
                let node = node_data.get_node_by_index(node_layout.node_index);
                if let Some((_iri, nobject)) = node {
                    if hidden_types.iter().any(|type_index| nobject.types.contains(type_index)) {
                        positions_to_preserve.push(pos)
                    }
                }
            }
            nodes
                .iter()
                .enumerate()
                .filter(|(_pos, node_layout)| {
                    let node = node_data.get_node_by_index(node_layout.node_index);
                    if let Some((_iri, nobject)) = node {
                        hidden_types.iter().any(|type_index| nobject.types.contains(type_index))
                    } else {
                        false
                    }
                })
                .map(|(pos, _node_layout)| pos)
                .for_each(|position_to_preserve| {
                    let mut preserved_edges: Vec<Edge> = Vec::new();
                    let pos_edges: Vec<&Edge> = edges
                        .iter()
                        .filter(|edge| edge.from == position_to_preserve || edge.to == position_to_preserve)
                        .collect();
                    let mut has_to = false;
                    for edge in pos_edges.iter() {
                        // We create preserved edges only if the are 2 edges that jump over the node
                        if edge.to == position_to_preserve {
                            has_to = true;
                            for edge2 in pos_edges.iter() {
                                if edge2.from == position_to_preserve && edge2.to != edge.from {
                                    if preserved_edges.iter().any(|e| {
                                        (e.from == edge.from && e.to == edge2.to)
                                            || (e.from == edge2.to && e.to == edge.from)
                                    }) {
                                        continue;
                                    }
                                    preserved_edges.push(Edge {
                                        from: edge.from,
                                        to: edge2.to,
                                        predicate: edge.predicate,
                                        bezier_distance: 0.0,
                                    });
                                }
                            }
                        }
                    }
                    if preserved_edges.is_empty() {
                        // No edges found. But create edges if to nodes point to or from the node for hide
                        if has_to {
                            for edge in pos_edges.iter() {
                                if edge.to == position_to_preserve {
                                    for edge2 in pos_edges.iter() {
                                        if edge2.to == position_to_preserve
                                            && edge2.from != edge.from
                                            && edge.from < edge2.from
                                        {
                                            if preserved_edges
                                                .iter()
                                                .any(|e| e.from == edge.from && e.to == edge2.from)
                                            {
                                                continue;
                                            }
                                            preserved_edges.push(Edge {
                                                from: edge.from,
                                                to: edge2.from,
                                                predicate: edge.predicate,
                                                bezier_distance: 0.0,
                                            });
                                        }
                                    }
                                }
                            }
                        } else {
                            for edge in pos_edges.iter() {
                                if edge.from == position_to_preserve {
                                    for edge2 in pos_edges.iter() {
                                        if edge2.from == position_to_preserve
                                            && edge2.to != edge.to
                                            && edge.to < edge2.to
                                        {
                                            if preserved_edges.iter().any(|e| e.from == edge.to && e.to == edge2.to) {
                                                continue;
                                            }
                                            preserved_edges.push(Edge {
                                                from: edge.to,
                                                to: edge2.to,
                                                predicate: edge.predicate,
                                                bezier_distance: 0.0,
                                            });
                                        }
                                    }
                                }
                            }
                        }
                    }
                    edges.extend(preserved_edges);
                    update_edges_groups(&mut edges, hidden_predicates);
                });
        }
    }
}

pub struct NeighborPos {
    pub nodes: HashMap<IriIndex, Vec<IriIndex>>,
}

impl Default for NeighborPos {
    fn default() -> Self {
        Self::new()
    }
}

impl NeighborPos {
    pub fn new() -> Self {
        Self { nodes: HashMap::new() }
    }

    pub fn one(iri_index: IriIndex) -> Self {
        let mut nodes = HashMap::new();
        nodes.insert(0, vec![iri_index]);
        Self { nodes: nodes }
    }

    pub fn add_many(
        &mut self,
        node_layout: &mut SortedNodeLayout,
        nodes_to_add: &[(IriIndex, IriIndex)], // (parent_iri - already in layout, iri)
        config: &Config,
    ) -> bool {
        node_layout.add_many(nodes_to_add, config, |(parent_index, node_index)| {
            self.insert(*parent_index, *node_index);
        })
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn insert(&mut self, root_node: IriIndex, node_index: IriIndex) {
        if let Some(neighbours) = self.nodes.get_mut(&root_node) {
            neighbours.push(node_index);
        } else {
            self.nodes.insert(root_node, vec![node_index]);
        }
    }

    pub fn position(&self, node_layout: &mut SortedNodeLayout) {
        if let Ok(mut positions) = node_layout.positions.write() {
            for (root_node_index, neighbours) in self.nodes.iter() {
                let root_node = node_layout.get_pos(*root_node_index);
                if let Some(root_pos) = root_node {
                    let mut angle: f32 = rand::rng().random_range(0.0..std::f32::consts::TAU);
                    let angle_diff = std::f32::consts::TAU / neighbours.len() as f32;
                    let root_pos = positions[root_pos].pos;
                    for node_iri in neighbours.iter() {
                        let x = root_pos.x + INITIAL_DISTANCE * angle.cos();
                        let y = root_pos.y + INITIAL_DISTANCE * angle.sin();
                        if let Some(node_pos) = node_layout.get_pos(*node_iri) {
                            positions[node_pos].pos = Pos2::new(x, y);
                        }
                        angle += angle_diff;
                    }
                }
            }
        }
        self.create_undo(node_layout);
    }

    pub fn create_undo(&self, node_layout: &mut SortedNodeLayout) {
        let added_nodes: Vec<IriIndex> = self.iter_values().cloned().collect();
        if !added_nodes.is_empty() {
            let command = NodeCommand::AddElements(added_nodes);
            node_layout.undo_stack.push(command);
            node_layout.redo_stack.clear();
        }
    }

    pub fn iter_values(&self) -> impl Iterator<Item = &IriIndex> {
        self.nodes
            .values() // -> Values<IriIndex, Vec<IriIndex>>
            .flat_map(|vec| vec.iter()) // -> Iterator over &IriIndex
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uistate::layout::{LayerInterval, NodeLayout, NodePosition};

    #[test]
    fn keyboard_selection_respects_semantic_zoom_visibility() {
        let hidden = IndividualNodeStyleData {
            semantic_zoom_interval: LayerInterval::new(0, 1),
            ..Default::default()
        };
        let visible = IndividualNodeStyleData::default();
        for (direction, offset) in [
            (NodeSelectionMove::Right, Vec2::new(1.0, 0.0)),
            (NodeSelectionMove::Left, Vec2::new(-1.0, 0.0)),
            (NodeSelectionMove::Up, Vec2::new(0.0, -1.0)),
            (NodeSelectionMove::Down, Vec2::new(0.0, 1.0)),
        ] {
            let mut selection = NextNodeSelection::new(Some((0, Pos2::ZERO)), direction);
            selection.consider_node(1, Pos2::ZERO + offset, &hidden, true, 2);
            selection.consider_node(2, Pos2::ZERO + offset * 2.0, &visible, true, 2);
            assert_eq!(selection.next_selected.map(|node| node.0), Some(2));
        }

        let mut selection = NextNodeSelection::new(Some((0, Pos2::ZERO)), NodeSelectionMove::Right);
        selection.consider_node(1, Pos2::new(1.0, 0.0), &hidden, false, 2);
        assert_eq!(selection.next_selected.map(|node| node.0), Some(1));

        let mut selection = NextNodeSelection::new(None, NodeSelectionMove::Right);
        selection.consider_node(1, Pos2::new(1.0, 0.0), &hidden, true, 2);
        selection.consider_node(2, Pos2::new(2.0, 0.0), &visible, true, 2);
        assert_eq!(selection.next_selected.map(|node| node.0), Some(2));

        let mut selection = NextNodeSelection::new(None, NodeSelectionMove::Right);
        selection.consider_node(1, Pos2::new(1.0, 0.0), &hidden, true, 2);
        assert!(selection.next_selected.is_none());
    }

    #[test]
    fn fit_graph_rect_respects_selection_and_visibility() {
        let mut graph = SortedNodeLayout::new();
        for index in 0..4 {
            graph.add(NodeLayout::new(index));
        }
        for (index, position) in graph.positions.write().unwrap().iter_mut().enumerate() {
            *position = NodePosition {
                pos: Pos2::new(index as f32 * 100.0, 0.0),
                ..NodePosition::default()
            };
        }
        graph.edges.write().unwrap().push(Edge {
            from: 0,
            to: 1,
            predicate: 0,
            bezier_distance: 0.0,
        });
        graph.has_semantic_zoom = true;
        graph.individual_node_styles.write().unwrap()[3].semantic_zoom_interval = LayerInterval::new(0, 1);
        let mut state = UIState::default();
        state.semantic_zoom_magnitude = 2;
        let available = Vec2::splat(800.0);
        let all = fit_graph_rect(&graph, &state, available, false).unwrap();
        assert_eq!(all.center(), Pos2::new(600.0, 500.0));
        assert_eq!(fit_graph_rect(&graph, &state, available, true), Some(all));
        state.selected_nodes.insert(0);
        let one = fit_graph_rect(&graph, &state, available, true).unwrap();
        assert_eq!(one.center(), Pos2::new(550.0, 500.0));
        state.selected_nodes.insert(2);
        let multiple = fit_graph_rect(&graph, &state, available, true).unwrap();
        assert_eq!(multiple.center(), Pos2::new(600.0, 500.0));
        let small = fit_graph_rect(&graph, &state, Vec2::splat(300.0), true).unwrap();
        let normal = fit_graph_rect(&graph, &state, Vec2::splat(600.0), true).unwrap();
        assert_eq!(small.size() * 2.0, normal.size());
    }

    #[test]
    fn pending_fit_is_applied_when_graph_is_drawn() {
        let mut app = RdfGlanceApp::new(None, vec![]);
        for index in 0..3 {
            app.visible_nodes.add(NodeLayout::new(index));
        }
        for (index, position) in app.visible_nodes.positions.write().unwrap().iter_mut().enumerate() {
            position.pos = Pos2::new(index as f32 * 500.0 - 500.0, 0.0);
        }
        app.ui_state.selected_nodes.insert(0);
        app.graph_state.pending_fit_selection = Some(true);
        let context = egui::Context::default();
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    app.display_graph(ui, &mut NodeAction::None);
                });
            },
        );
        output.textures_delta.clear();
        assert!(app.graph_state.pending_fit_selection.is_none());
        assert!(app.graph_state.scene_rect.is_finite());
        assert!(app.graph_state.scene_rect.center().x < 500.0);
    }

    #[test]
    fn fit_graph_rect_matches_scene_transform() {
        let mut graph = SortedNodeLayout::new();
        for index in 0..2 {
            graph.add(NodeLayout::new(index));
        }
        graph.positions.write().unwrap()[0].pos = Pos2::new(-2000.0, -100.0);
        graph.positions.write().unwrap()[1].pos = Pos2::new(2000.0, 100.0);
        graph.node_shapes.write().unwrap()[0].size = Vec2::new(100.0, 50.0);
        graph.node_shapes.write().unwrap()[1].size = Vec2::new(200.0, 80.0);
        let context = egui::Context::default();
        let mut result = None;
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let mut scene_rect =
                        fit_graph_rect(&graph, &UIState::default(), ui.available_size_before_wrap(), false).unwrap();
                    egui::Scene::new()
                        .max_inner_size(GRAPH_SCENE_SIZE)
                        .zoom_range(f32::EPSILON..=4.0)
                        .show(ui, &mut scene_rect, |ui| {
                            let (_, rect) = ui.allocate_space(ui.available_size());
                            let transform = context.layer_transform_to_global(ui.layer_id()).unwrap();
                            let positions = graph.positions.read().unwrap();
                            let shapes = graph.node_shapes.read().unwrap();
                            let bounds: Vec<_> = positions
                                .iter()
                                .zip(shapes.iter())
                                .map(|(position, shape)| {
                                    transform
                                        * Rect::from_center_size(rect.center() + position.pos.to_vec2(), shape.size)
                                })
                                .collect();
                            result = Some((ui.clip_rect(), transform, bounds));
                        });
                });
            },
        );
        output.textures_delta.clear();
        let (clip, transform, bounds) = result.unwrap();
        let global_clip = transform * clip;
        for bounds in bounds {
            assert!(
                global_clip.contains_rect(bounds),
                "{global_clip:?} does not contain {bounds:?}"
            );
        }
    }

    fn property_graph() -> NodeData {
        let mut node_data = NodeData::new();
        for index in 0..7 {
            node_data.get_node_index_or_insert(&format!("ex:node{index}"), false);
        }
        for (parent, predicate, target) in [
            (0, 0, 1),
            (1, 0, 2),
            (2, 0, 0),
            (0, 0, 3),
            (3, 0, 2),
            (2, 0, 2),
            (2, 0, 4),
            (1, 1, 5),
            (6, 0, 0),
        ] {
            node_data
                .get_node_by_index_mut(parent)
                .unwrap()
                .1
                .references
                .push((predicate, target));
            node_data
                .get_node_by_index_mut(target)
                .unwrap()
                .1
                .reverse_references
                .push((predicate, parent));
        }
        node_data
    }

    #[test]
    fn recursive_property_forward() {
        let node_data = property_graph();
        assert_eq!(
            recursive_property_nodes(&node_data, 0, 0, ExpandType::References),
            vec![(0, 1), (0, 3), (1, 2), (2, 4)]
        );
        assert_eq!(
            recursive_property_nodes(&node_data, 1, 1, ExpandType::References),
            vec![(1, 5)]
        );
        assert!(recursive_property_nodes(&node_data, 4, 0, ExpandType::References).is_empty());
    }

    #[test]
    fn recursive_property_reverse() {
        let node_data = property_graph();
        assert_eq!(
            recursive_property_nodes(&node_data, 0, 0, ExpandType::ReverseReferences),
            vec![(0, 2), (0, 6), (2, 1), (2, 3)]
        );
        assert!(recursive_property_nodes(&node_data, 6, 0, ExpandType::ReverseReferences).is_empty());
    }

    #[test]
    fn recursive_property_adds_through_visible_nodes() {
        let node_data = property_graph();
        let nodes_to_add = recursive_property_nodes(&node_data, 0, 0, ExpandType::References);
        let hidden_predicates = SortedVec::new();
        for max_visible_nodes in [3, 10] {
            let config = Config {
                max_visible_nodes,
                ..Config::default()
            };
            let mut visible_nodes = SortedNodeLayout::new();
            visible_nodes.add(NodeLayout::new(0));
            visible_nodes.add(NodeLayout::new(1));
            add_property_nodes(
                &mut visible_nodes,
                &nodes_to_add,
                &node_data,
                &config,
                &hidden_predicates,
            );
            visible_nodes.stop_layout();
            assert_eq!(visible_nodes.nodes.read().unwrap().len(), max_visible_nodes.min(5));
            assert!(visible_nodes.contains(2));
            assert!(!visible_nodes.contains(5));
            assert!(!visible_nodes.contains(6));
            assert_eq!(visible_nodes.undo_stack.len(), 1);
            if max_visible_nodes == 10 {
                assert!(visible_nodes.contains(4));
                let edges = visible_nodes.edges.read().unwrap();
                assert_eq!(edges.len(), 6);
                let parent_pos = visible_nodes.get_pos(1).unwrap();
                let target_pos = visible_nodes.get_pos(2).unwrap();
                assert!(
                    edges
                        .iter()
                        .any(|edge| edge.from == parent_pos && edge.to == target_pos)
                );
            }
        }
    }
}

enum NodeSelectionMove {
    None,
    Right,
    Left,
    Up,
    Down,
}

struct NextNodeSelection {
    current_selected: Option<(IriIndex, Pos2)>,
    node_selection_move: NodeSelectionMove,
    next_selected: Option<(IriIndex, Pos2)>,
}

impl NextNodeSelection {
    fn new(current_selected: Option<(IriIndex, Pos2)>, node_selection_move: NodeSelectionMove) -> Self {
        Self {
            current_selected,
            node_selection_move,
            next_selected: None,
        }
    }
    fn empty() -> Self {
        Self {
            current_selected: None,
            node_selection_move: NodeSelectionMove::None,
            next_selected: None,
        }
    }
    fn consider_node(
        &mut self,
        node_index: IriIndex,
        node_pos: Pos2,
        style: &IndividualNodeStyleData,
        has_semantic_zoom: bool,
        semantic_zoom_magnitude: u8,
    ) {
        if matches!(self.node_selection_move, NodeSelectionMove::None)
            || (has_semantic_zoom && !style.semantic_zoom_interval.is_visible(semantic_zoom_magnitude))
        {
            return;
        }
        if self.current_selected.is_none() {
            if self.next_selected.is_none() {
                self.next_selected = Some((node_index, node_pos));
            }
            return;
        }
        if let Some((current_index, current_pos)) = self.current_selected {
            if current_index != node_index {
                match self.node_selection_move {
                    NodeSelectionMove::None => {}
                    NodeSelectionMove::Right => {
                        if node_pos.x > current_pos.x
                            && (node_pos.x - current_pos.x) >= (node_pos.y - current_pos.y).abs()
                        {
                            if let Some((_next_selected, pos)) = self.next_selected {
                                if node_pos.x < pos.x {
                                    self.next_selected = Some((node_index, node_pos));
                                }
                            } else {
                                self.next_selected = Some((node_index, node_pos));
                            }
                        }
                    }
                    NodeSelectionMove::Left => {
                        if node_pos.x < current_pos.x
                            && (current_pos.x - node_pos.x) >= (node_pos.y - current_pos.y).abs()
                        {
                            if let Some((_next_selected, pos)) = self.next_selected {
                                if node_pos.x > pos.x {
                                    self.next_selected = Some((node_index, node_pos));
                                }
                            } else {
                                self.next_selected = Some((node_index, node_pos));
                            }
                        }
                    }
                    NodeSelectionMove::Up => {
                        if node_pos.y < current_pos.y
                            && (current_pos.y - node_pos.y) >= (node_pos.x - current_pos.x).abs()
                        {
                            if let Some((_next_selected, pos)) = self.next_selected {
                                if node_pos.y > pos.y {
                                    self.next_selected = Some((node_index, node_pos));
                                }
                            } else {
                                self.next_selected = Some((node_index, node_pos));
                            }
                        }
                    }
                    NodeSelectionMove::Down => {
                        if node_pos.y > current_pos.y
                            && (node_pos.y - current_pos.y) >= (node_pos.x - current_pos.x).abs()
                        {
                            if let Some((_next_selected, pos)) = self.next_selected {
                                if node_pos.y < pos.y {
                                    self.next_selected = Some((node_index, node_pos));
                                }
                            } else {
                                self.next_selected = Some((node_index, node_pos));
                            }
                        }
                    }
                }
            }
        }
    }
}
