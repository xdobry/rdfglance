use std::{cmp::min, collections::HashMap};

use const_format::concatcp;
use egui::{Color32, CursorIcon, Frame, Key, Popup, Pos2, Rect, Sense, Stroke, Ui, UiBuilder, Vec2};
use egui_extras::StripBuilder;
#[cfg(not(target_arch = "wasm32"))]
use rfd::FileDialog;

use crate::{
    DisplayType, IriIndex, RdfGlanceApp,
    domain::{
        LabelContext, RdfData,
        graph_styles::NodeStyle,
        rdf_data,
        type_index::{InstanceColumnResize, TableContextMenu, TypeInstanceIndexView},
        visual_query::{
            AggregationType, DegreeDirection, DegreeFilter, DegreeOperator, PredicateAggregation, PredicateFilter,
            QueryReference, ResultColumn, TableQuery, TableQueryId, TableQueryView, VisualQueryView,
            query_instances_for_table_query,
        },
    },
    support::uitools::{ScrollBar, popup_at, primary_color},
    ui::{
        draw_node_label,
        graph_view::{NeighborPos, update_layout_edges},
        statistics::show_value_statistics,
        style::{ICON_CLEAN_ALL, ICON_CLOSE, ICON_DELETE, ICON_EXPORT, ICON_LINK, ICON_REV_LINK, ICON_RUN},
        table_view::{CHAR_WIDTH, COLUMN_GAP, ROW_HIGHT, text_wrapped},
    },
    uistate::{SystemMessage, actions::NodeAction, ref_selection::RefSelection},
};
use rdf_analytics::domain::type_index::{TypeInstanceIndex, ValueStatistics};

use super::visual_query_grouping::group_query_column;

const TABLE_V_GAP: f32 = 50.0;
const TABLE_H_GAP: f32 = 50.0;
const TABLE_H: f32 = 20.0;
const TABLE_W: f32 = 250.0;
const PANEL_W: f32 = 400.0;
const PANEL_H: f32 = 300.0;

impl RdfGlanceApp {
    pub fn show_visual_query(&mut self, ui: &mut egui::Ui) -> NodeAction {
        let mut node_action = NodeAction::None;
        ui.horizontal(|ui| {
            if self.ui_state.visual_query.selected_type_iri.is_none()
                && let Some(selected_type) = self.type_index.selected_type {
                    self.ui_state.visual_query.selected_type_iri = Some(selected_type);
                }
            if let Some(selected_type) = self.ui_state.visual_query.selected_type_iri {
                let mut export_csv = false;
                let mut add_to_graph = false;
                if let Ok(rdf_data) = self.rdf_data.read() {
                    let can_export = self.visual_query.query.len() > 0
                        || (self.ui_state.visual_query.show_grouped_results
                            && self.visual_query.query.grouped_result.is_some());
                    if let Some(table_query) = self.visual_query.query.root_table.as_mut() {
                        let can_add_to_graph = self
                            .visual_query
                            .query
                            .instances
                            .iter()
                            .any(|index| rdf_data.node_data.get_node_by_index(*index).is_some());
                        let mut joined_rows = None;
                        ui.horizontal(|ui| {
                            let any_popup = Popup::is_any_open(ui.ctx());
                            let mut key_run = false;
                            if !any_popup && !self.ui_state.visual_query.grouping_open {
                                ui.input(|i| {
                                    if i.key_pressed(Key::F5) {
                                        key_run = true;
                                    }
                                });
                            }
                            if (key_run || ui.button(concatcp!(ICON_RUN, " Run (F5)")).clicked())
                                && let Some(type_data) =
                                    self.type_index.type_instance_index.types.get(&table_query.type_iri)
                            {
                                (
                                    self.visual_query.query.tables_pro_row,
                                    self.visual_query.query.aggregations_pro_row,
                                ) = table_query.refresh_table_data();
                                let instances =
                                    query_instances_for_table_query(type_data, table_query, &rdf_data.node_data);
                                self.visual_query.instance_view.pos = 0.0;
                                joined_rows = Some(table_query.compute_instances(&rdf_data.node_data, &instances));
                            }
                            if can_export && ui.button(concatcp!(ICON_EXPORT, " Export CSV")).clicked() {
                                export_csv = true;
                            }
                            if ui
                                .add_enabled(can_add_to_graph, egui::Button::new("Add to Visual Graph"))
                                .clicked()
                            {
                                add_to_graph = true;
                            }
                        });
                        if let Some((instances, aggregated_values)) = joined_rows {
                            self.visual_query.query.set_joined_rows(instances, aggregated_values);
                            self.ui_state.visual_query.show_grouped_results = false;
                            self.ui_state.visual_query.grouping_error = None;
                        }
                    } else {
                        let label_context = LabelContext::new(
                            self.ui_state.display_language,
                            self.persistent_data.config_data.iri_display,
                            &rdf_data.prefix_manager,
                        );
                        let type_str = rdf_data.node_data.type_display(
                            selected_type,
                            &label_context,
                            &rdf_data.node_data.indexers,
                        );
                        egui::ComboBox::from_id_salt("selected_type")
                            .selected_text(type_str.as_str())
                            .show_ui(ui, |ui| {
                                for type_idx in self.type_index.type_instance_index.types_order.iter() {
                                    let type_str = rdf_data.node_data.type_display(
                                        *type_idx,
                                        &label_context,
                                        &rdf_data.node_data.indexers,
                                    );
                                    if ui
                                        .selectable_label(selected_type == *type_idx, type_str.as_str())
                                        .clicked()
                                    {
                                        self.ui_state.visual_query.selected_type_iri = Some(*type_idx);
                                    }
                                }
                            });
                        if ui.button("Add Table").clicked()
                            && let Some(instance_view) = self.type_index.instance_views.get(&selected_type)
                        {
                            let id = self.visual_query.allocate_table_id();
                            self.visual_query.table_views.insert(
                                id,
                                TableQueryView::with_predicates(instance_view.display_properties.clone()),
                            );
                            let mut table_query = TableQuery {
                                id,
                                type_iri: selected_type,
                                ..Default::default()
                            };
                            table_query.refresh_table_data();
                            self.visual_query.selected_table = Some(id);
                            layout_query_tree(
                                ui.available_width(),
                                &mut table_query,
                                &mut self.visual_query.table_views,
                            );
                            self.visual_query.query.root_table = Some(table_query);
                        }
                    }
                }
                if export_csv {
                    self.export_visual_query_dialog();
                }
                if add_to_graph {
                    self.add_joined_query_to_graph();
                    ui.ctx().request_repaint();
                }
            }
        });
        let available_width = ui.available_width();
        ui.allocate_ui(Vec2::new(available_width, PANEL_H), |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                ui.set_height(PANEL_H);
                let mut structure_updated = false;
                if let Ok(rdf_data) = self.rdf_data.read() {
                    let label_context = LabelContext::new(
                        self.ui_state.display_language,
                        self.persistent_data.config_data.iri_display,
                        &rdf_data.prefix_manager,
                    );
                    egui::Panel::right("details_panel").exact_size(500.0).show(ui, |ui| {
                        egui::ScrollArea::both().show(ui, |ui| {
                            if let Some(table_query) = self.visual_query.query.root_table.as_mut() {
                                show_query_table_details(
                                    ui,
                                    table_query,
                                    &mut self.visual_query.table_views,
                                    &rdf_data,
                                    &label_context,
                                    &self.type_index.type_instance_index,
                                    self.visual_query.selected_table,
                                    &mut structure_updated,
                                );
                            }
                        });
                    });
                    egui::CentralPanel::default().show(ui, |ui| {
                        if let Some(table_query) = self.visual_query.query.root_table.as_mut() {
                            let mut selected_table = self.visual_query.selected_table;
                            let offset = ui.next_widget_position();
                            let mut show_context = QueryTableShowContext {
                                label_context: &label_context,
                                rdf_data: &rdf_data,
                                selected_table: &mut selected_table,
                                structure_updated: &mut structure_updated,
                                type_index: &self.type_index,
                                table_views: &mut self.visual_query.table_views,
                                next_id: &mut self.visual_query.next_id,
                                ui,
                                offset,
                            };
                            show_query_table(table_query, &mut show_context);
                            if self.visual_query.table_views[&table_query.id].to_remove {
                                self.visual_query.clean();
                                selected_table = None;
                            } else if structure_updated {
                                let (tables_pro_row, aggregations_pro_row) = table_query.refresh_table_data();
                                self.visual_query.query.tables_pro_row = tables_pro_row;
                                self.visual_query.query.aggregations_pro_row = aggregations_pro_row;
                                layout_query_tree(
                                    ui.available_width(),
                                    table_query,
                                    &mut self.visual_query.table_views,
                                );
                                self.visual_query.clear_instances();
                            }
                            self.visual_query.selected_table = selected_table;
                            if structure_updated {
                                self.visual_query.synchronize_table_views();
                            }
                        }
                    });
                }
            });
        });

        if self.visual_query.query.root_table.is_some() {
            ui.horizontal(|ui| {
                let label = if self.visual_query.query.grouping.is_some() {
                    "Edit grouping"
                } else {
                    "Add grouping"
                };
                if ui.button(label).clicked() {
                    self.ui_state.visual_query.grouping_open = true;
                }
                if let Some(result) = &self.visual_query.query.grouped_result {
                    let selected = &mut self.ui_state.visual_query.show_grouped_results;
                    ui.selectable_value(
                        selected,
                        false,
                        format!("Joined rows: {}", self.visual_query.query.len()),
                    );
                    ui.selectable_value(selected, true, format!("Grouped results: {}", result.rows.len()));
                } else {
                    self.ui_state.visual_query.show_grouped_results = false;
                    ui.label(format!("Joined rows: {}", self.visual_query.query.len()));
                    if self.visual_query.query.grouping.is_some() {
                        ui.add_enabled(false, egui::Button::new("Grouped results"))
                            .on_disabled_hover_text("Run grouping to show grouped results.");
                    }
                }
            });
        }
        if self.ui_state.visual_query.show_grouped_results && self.visual_query.query.grouped_result.is_some() {
            self.ui_state.screenshot_content_rect = Some(ui.available_rect_before_wrap().intersect(ui.clip_rect()));
            self.show_grouped_query_result(ui, &mut node_action);
            self.show_query_grouping_dialog(ui.ctx());
            return node_action;
        }
        if self.ui_state.visual_query.grouped_column_menu.take().is_some() {
            Popup::close_id(ui.ctx(), ui.make_persistent_id("grouped_query_column_menu"));
        }
        let needed_len = (self.visual_query.query.len() + 2) as f32 * ROW_HIGHT;
        let a_height = ui.available_height();
        StripBuilder::new(ui)
            .size(egui_extras::Size::remainder())
            .size(egui_extras::Size::exact(20.0)) // Two resizable panels with equal initial width
            .horizontal(|mut strip| {
                strip.cell(|ui| {
                    if self.visual_query.query.root_table.is_some() {
                        self.ui_state.screenshot_content_rect =
                            Some(ui.available_rect_before_wrap().intersect(ui.clip_rect()));
                    }
                    self.show_query_result(ui, &mut node_action);
                });
                strip.cell(|ui| {
                    ui.add(ScrollBar::new(
                        &mut self.visual_query.instance_view.pos,
                        &mut self.visual_query.instance_view.drag_pos,
                        needed_len,
                        a_height,
                    ));
                });
            });
        self.show_query_grouping_dialog(ui.ctx());
        node_action
    }

    fn add_joined_query_to_graph(&mut self) {
        let Ok(rdf_data) = self.rdf_data.read() else {
            return;
        };
        let nodes: Vec<_> = self
            .visual_query
            .query
            .instances
            .iter()
            .copied()
            .filter(|index| rdf_data.node_data.get_node_by_index(*index).is_some())
            .map(|index| (index, index))
            .collect();
        if nodes.is_empty() {
            return;
        }
        let mut neighbors = NeighborPos::new();
        if self
            .visible_nodes
            .add_many_with_limit(&nodes, usize::MAX, |(parent, node)| {
                neighbors.insert(*parent, *node);
            })
        {
            update_layout_edges(
                &neighbors,
                &mut self.visible_nodes,
                &rdf_data.node_data,
                &self.ui_state.hidden_predicates,
            );
            neighbors.create_undo(&mut self.visible_nodes);
            self.visible_nodes
                .start_layout(&self.persistent_data.config_data, &self.ui_state.hidden_predicates);
        }
        self.display_type = DisplayType::Graph;
    }

    pub fn show_query_result(&mut self, ui: &mut egui::Ui, node_action: &mut NodeAction) {
        if self.visual_query.query.root_table.is_none() {
            return;
        }
        if let Ok(rdf_data) = self.rdf_data.read() {
            let label_context = LabelContext::new(
                self.ui_state.display_language,
                self.persistent_data.config_data.iri_display,
                &rdf_data.prefix_manager,
            );
            // For simplicity, we will just show the number of instances for now
            let a_height = ui.available_height();
            let available_width = ui.available_width();
            let available_height = ui.available_height();
            let available_rect = ui.max_rect();
            let size = Vec2::new(available_width, available_height);
            let (_rect, response) = ui.allocate_at_least(size, Sense::click_and_drag());
            let painter = ui.painter();
            let primary_clicked = response.clicked();
            let secondary_clicked = response.secondary_clicked();
            let mouse_pos = response.hover_pos().unwrap_or(Pos2::new(0.0, 0.0));
            let mut primary_down = false;
            ui.ctx().input(|input| {
                if input.pointer.button_pressed(egui::PointerButton::Primary) {
                    primary_down = true;
                }
            });
            if response.drag_stopped() {
                self.visual_query.instance_view.column_resize = InstanceColumnResize::None;
            }
            let popup_id = ui.make_persistent_id("query_context_menu");
            let mut was_context_click = false;
            let mut start_xpos_agg = 0.0;

            if let Some(table_query) = self.visual_query.query.root_table.as_mut() {
                if response.dragged() {
                    match self.visual_query.instance_view.column_resize {
                        InstanceColumnResize::QueryIri(start_pos, table_id) => {
                            ui.output_mut(|o| o.cursor_icon = CursorIcon::ResizeHorizontal);
                            let width = mouse_pos.x - start_pos.x;
                            if width > CHAR_WIDTH * 2.0
                                && let Some(view) = self.visual_query.table_views.get_mut(&table_id)
                            {
                                view.iri_width = width;
                            }
                        }
                        InstanceColumnResize::QueryPredicate(start_pos, predicate_index, table_idx) => {
                            ui.output_mut(|o| o.cursor_icon = CursorIcon::ResizeHorizontal);
                            if let Some(table_query) = table_query.table_mut(table_idx) {
                                for column_desc in self
                                    .visual_query
                                    .table_views
                                    .get_mut(&table_query.id)
                                    .unwrap()
                                    .visible_predicates
                                    .iter_mut()
                                {
                                    if column_desc.predicate_index == predicate_index {
                                        let width = mouse_pos.x - start_pos.x;
                                        if width > CHAR_WIDTH * 2.0 {
                                            column_desc.width = width;
                                        }
                                        break;
                                    }
                                }
                            }
                        }
                        InstanceColumnResize::QueryAggregation(start_pos, agg_idx) => {
                            ui.output_mut(|o| o.cursor_icon = CursorIcon::ResizeHorizontal);
                            for table_query in table_query.iter_tables() {
                                if agg_idx >= table_query.aggregation_index
                                    && agg_idx < table_query.aggregation_index + table_query.aggregations.len()
                                {
                                    let width = mouse_pos.x - start_pos.x;
                                    if width > CHAR_WIDTH * 2.0 {
                                        self.visual_query
                                            .table_views
                                            .get_mut(&table_query.id)
                                            .unwrap()
                                            .aggregation_widths[agg_idx - table_query.aggregation_index] = width;
                                    }
                                    break;
                                }
                            }
                        }
                        _ => {}
                    }
                }
                painter.rect_filled(
                    Rect::from_min_size(available_rect.left_top(), Vec2::new(available_width, ROW_HIGHT)),
                    0.0,
                    ui.visuals().code_bg_color,
                );
                let mut xpos = 0.0;
                // Draw columns headers
                for table_query in table_query.iter_tables() {
                    let table_view = &self.visual_query.table_views[&table_query.id];
                    if table_query.aggregations.is_empty() {
                        if table_view.show_iri {
                            let width = table_view.iri_width;
                            let top_left = available_rect.left_top() + Vec2::new(xpos, 0.0);
                            text_wrapped("IRI", width, painter, top_left, false, true, ui.visuals());
                            if Rect::from_min_size(top_left, Vec2::new(width, ROW_HIGHT)).contains(mouse_pos) {
                                if secondary_clicked {
                                    was_context_click = true;
                                    Popup::open_id(ui.ctx(), popup_id);
                                    self.visual_query.instance_view.context_menu =
                                        TableContextMenu::QueryIriColumnMenu(mouse_pos, table_query.row_index);
                                } else {
                                    ui.output_mut(|o| o.cursor_icon = CursorIcon::ContextMenu);
                                }
                            }
                            let separator =
                                Rect::from_min_size(top_left + Vec2::new(width - 3.0, 0.0), Vec2::new(6.0, ROW_HIGHT));
                            if separator.contains(mouse_pos) {
                                ui.output_mut(|o| o.cursor_icon = CursorIcon::ResizeHorizontal);
                                if primary_down
                                    && matches!(
                                        self.visual_query.instance_view.column_resize,
                                        InstanceColumnResize::None
                                    )
                                {
                                    self.visual_query.instance_view.column_resize = InstanceColumnResize::QueryIri(
                                        mouse_pos - Vec2::new(width, 0.0),
                                        table_query.id,
                                    );
                                }
                            }
                            xpos += width + COLUMN_GAP;
                        }
                        for column_desc in table_view.visible_predicates.iter().filter(|p| p.visible) {
                            let top_left = available_rect.left_top() + Vec2::new(xpos, 0.0);
                            let predicate_label = rdf_data.node_data.predicate_display(
                                column_desc.predicate_index,
                                &label_context,
                                &rdf_data.node_data.indexers,
                            );
                            text_wrapped(
                                predicate_label.as_str(),
                                column_desc.width,
                                painter,
                                top_left,
                                false,
                                true,
                                ui.visuals(),
                            );
                            xpos += column_desc.width + COLUMN_GAP;
                            let column_rect =
                                egui::Rect::from_min_size(top_left, Vec2::new(column_desc.width, ROW_HIGHT));
                            if column_rect.contains(mouse_pos) {
                                if secondary_clicked {
                                    was_context_click = true;
                                    Popup::open_id(ui.ctx(), popup_id);
                                    self.visual_query.instance_view.context_menu = TableContextMenu::QueryColumnMenu(
                                        mouse_pos,
                                        column_desc.predicate_index,
                                        table_query.row_index,
                                    );
                                } else {
                                    ui.output_mut(|o| o.cursor_icon = CursorIcon::ContextMenu);
                                }
                            }
                            let columns_drag_size_rect = egui::Rect::from_min_size(
                                top_left + Vec2::new(column_desc.width - 3.0, 0.0),
                                Vec2::new(6.0, ROW_HIGHT),
                            );
                            if columns_drag_size_rect.contains(mouse_pos) {
                                ui.output_mut(|o| o.cursor_icon = CursorIcon::ResizeHorizontal);
                                if primary_down
                                    && matches!(
                                        self.visual_query.instance_view.column_resize,
                                        InstanceColumnResize::None
                                    )
                                {
                                    self.visual_query.instance_view.column_resize =
                                        InstanceColumnResize::QueryPredicate(
                                            mouse_pos - Vec2::new(column_desc.width, 0.0),
                                            column_desc.predicate_index,
                                            table_query.row_index,
                                        );
                                }
                            }
                        }
                    } else {
                        break;
                    }
                }
                // draw aggregated columns if exists
                start_xpos_agg = xpos;
                for table_query in table_query.iter_tables() {
                    let table_view = &self.visual_query.table_views[&table_query.id];
                    for (agg_idx, aggregation) in table_query.aggregations.iter().enumerate() {
                        let width = table_view.aggregation_widths[agg_idx];
                        let top_left = available_rect.left_top() + Vec2::new(xpos, 0.0);
                        let predicate_label = rdf_data.node_data.predicate_display(
                            aggregation.predicate_iri,
                            &label_context,
                            &rdf_data.node_data.indexers,
                        );
                        let aggr_label = format!("{}({})", aggregation.aggregation_type, predicate_label.as_str());
                        text_wrapped(aggr_label.as_str(), width, painter, top_left, false, true, ui.visuals());
                        xpos += width + COLUMN_GAP;
                        let column_rect = egui::Rect::from_min_size(top_left, Vec2::new(width, ROW_HIGHT));
                        if column_rect.contains(mouse_pos) {
                            if secondary_clicked {
                                was_context_click = true;
                                Popup::open_id(ui.ctx(), popup_id);
                                self.visual_query.instance_view.context_menu = TableContextMenu::AggregationColumnMenu(
                                    mouse_pos,
                                    agg_idx + table_query.aggregation_index,
                                );
                            } else {
                                ui.output_mut(|o| o.cursor_icon = CursorIcon::ContextMenu);
                            }
                        }

                        let columns_drag_size_rect = egui::Rect::from_min_size(
                            top_left + Vec2::new(width - 3.0, 0.0),
                            Vec2::new(6.0, ROW_HIGHT),
                        );
                        if columns_drag_size_rect.contains(mouse_pos) {
                            ui.output_mut(|o| o.cursor_icon = CursorIcon::ResizeHorizontal);
                            if primary_down
                                && matches!(
                                    self.visual_query.instance_view.column_resize,
                                    InstanceColumnResize::None
                                )
                            {
                                self.visual_query.instance_view.column_resize = InstanceColumnResize::QueryAggregation(
                                    mouse_pos - Vec2::new(width, 0.0),
                                    table_query.aggregation_index + agg_idx,
                                );
                            }
                        }
                    }
                }
            }
            // draw rows
            let instance_index = (self.visual_query.instance_view.pos / ROW_HIGHT) as usize;
            let capacity = ((a_height / ROW_HIGHT) as usize).max(2) - 1;
            let tables_per_row = self.visual_query.query.tables_pro_row;
            let mut ypos = ROW_HIGHT;

            if tables_per_row > 0 {
                let mut start_pos = instance_index;
                let columns_by_table: Vec<_> = self
                    .visual_query
                    .query
                    .root_table
                    .as_ref()
                    .map(|root| {
                        root.iter_tables()
                            .take(tables_per_row)
                            .map(|table| &self.visual_query.table_views[&table.id])
                            .collect()
                    })
                    .unwrap_or_default();
                let instance_slice = &self.visual_query.query.instances[instance_index * tables_per_row
                    ..min(
                        (instance_index + capacity) * tables_per_row,
                        self.visual_query.query.instances.len(),
                    )];
                for instances in instance_slice.chunks(tables_per_row) {
                    let mut xpos = 0.0;
                    if start_pos.is_multiple_of(2) {
                        painter.rect_filled(
                            Rect::from_min_size(
                                available_rect.left_top() + Vec2::new(0.0, ypos),
                                Vec2::new(available_width, ROW_HIGHT),
                            ),
                            0.0,
                            ui.visuals().faint_bg_color,
                        );
                    }
                    start_pos += 1;
                    for (table_view, instance_index) in columns_by_table.iter().zip(instances) {
                        let node = rdf_data.node_data.get_node_by_index(*instance_index);
                        if table_view.show_iri {
                            let width = table_view.iri_width;
                            if let Some((iri, _)) = node {
                                let top_left = available_rect.left_top() + Vec2::new(xpos, ypos);
                                let hovered =
                                    Rect::from_min_size(top_left, Vec2::new(width, ROW_HIGHT)).contains(mouse_pos);
                                text_wrapped(iri, width, painter, top_left, hovered, false, ui.visuals());
                                if hovered && primary_clicked {
                                    *node_action = NodeAction::BrowseNode(*instance_index);
                                }
                            }
                            xpos += width + COLUMN_GAP;
                        }
                        for column_desc in table_view.visible_predicates.iter().filter(|p| p.visible) {
                            if let Some((_, node)) = node {
                                let cell_rect = egui::Rect::from_min_size(
                                    available_rect.left_top() + Vec2::new(xpos, ypos),
                                    Vec2::new(column_desc.width, ROW_HIGHT),
                                );
                                let property = node
                                    .get_property_count(column_desc.predicate_index, self.ui_state.display_language);
                                if let Some((property, count)) = property {
                                    let value = property.as_str_ref(&rdf_data.node_data.indexers);
                                    let mut cell_hovered = false;
                                    if cell_rect.contains(mouse_pos) {
                                        cell_hovered = true;
                                    }
                                    if count > 1 {
                                        painter.rect_filled(cell_rect, 0.0, ui.visuals().code_bg_color);
                                    }
                                    text_wrapped(
                                        value,
                                        column_desc.width,
                                        painter,
                                        cell_rect.left_top(),
                                        cell_hovered,
                                        false,
                                        ui.visuals(),
                                    );
                                    if primary_clicked && cell_rect.contains(mouse_pos) {
                                        was_context_click = true;
                                        Popup::open_id(ui.ctx(), popup_id);
                                        self.visual_query.instance_view.ref_selection = RefSelection::None;
                                        self.visual_query.instance_view.context_menu = TableContextMenu::CellMenu(
                                            mouse_pos,
                                            *instance_index,
                                            column_desc.predicate_index,
                                        );
                                    }
                                } else {
                                    if primary_clicked && cell_rect.contains(mouse_pos) {
                                        *node_action = NodeAction::BrowseNode(*instance_index);
                                    }
                                }
                            }
                            xpos += column_desc.width + COLUMN_GAP;
                        }
                        if xpos > available_rect.width() {
                            break;
                        }
                    }
                    ypos += ROW_HIGHT;
                }
            }

            // Draw aggregation cells
            let aggregations_per_row = self.visual_query.query.aggregations_pro_row;
            if aggregations_per_row > 0 {
                let mut start_pos = instance_index;
                ypos = ROW_HIGHT;
                let mut agg_widths: Vec<f32> = Vec::new();
                if let Some(table_query) = &self.visual_query.query.root_table {
                    for s_table_query in table_query.iter_tables() {
                        agg_widths
                            .extend_from_slice(&self.visual_query.table_views[&s_table_query.id].aggregation_widths);
                    }
                }
                let aggregation_values_slice = &self.visual_query.query.aggregated_values[instance_index
                    * aggregations_per_row
                    ..min(
                        (instance_index + capacity) * aggregations_per_row,
                        self.visual_query.query.aggregated_values.len(),
                    )];
                for aggregation_values in aggregation_values_slice.chunks(aggregations_per_row) {
                    let mut xpos = start_xpos_agg;
                    if start_pos.is_multiple_of(2) {
                        painter.rect_filled(
                            Rect::from_min_size(
                                available_rect.left_top() + Vec2::new(0.0, ypos),
                                Vec2::new(available_width, ROW_HIGHT),
                            ),
                            0.0,
                            ui.visuals().faint_bg_color,
                        );
                    }
                    start_pos += 1;
                    for (aggregation_value, width) in aggregation_values.iter().zip(&agg_widths) {
                        let cell_rect = egui::Rect::from_min_size(
                            available_rect.left_top() + Vec2::new(xpos, ypos),
                            Vec2::new(*width, ROW_HIGHT),
                        );
                        let aggr_display = aggregation_value.to_display_str(&rdf_data.node_data.indexers);
                        text_wrapped(
                            aggr_display.as_ref(),
                            *width,
                            painter,
                            cell_rect.left_top(),
                            false,
                            true,
                            ui.visuals(),
                        );
                        xpos += width + COLUMN_GAP;
                    }
                    ypos += ROW_HIGHT;
                }
            }

            // Draw vertical lines
            if let Some(table_query) = &self.visual_query.query.root_table {
                let mut xpos = 0.0;
                for table_query in table_query.iter_tables() {
                    if table_query.aggregations.is_empty() {
                        let table_view = &self.visual_query.table_views[&table_query.id];
                        let widths = table_view.show_iri.then_some(table_view.iri_width).into_iter().chain(
                            table_view
                                .visible_predicates
                                .iter()
                                .filter(|p| p.visible)
                                .map(|column| column.width),
                        );
                        for width in widths {
                            xpos += width;
                            painter.line(
                                [
                                    Pos2::new(available_rect.left() + xpos, available_rect.top()),
                                    Pos2::new(available_rect.left() + xpos, available_rect.top() + ypos),
                                ]
                                .to_vec(),
                                Stroke::new(1.0, Color32::DARK_GRAY),
                            );
                            xpos += COLUMN_GAP;
                        }
                    } else {
                        break;
                    }
                }
                for table_query in table_query.iter_tables() {
                    for width in &self.visual_query.table_views[&table_query.id].aggregation_widths {
                        xpos += width;
                        painter.line(
                            [
                                Pos2::new(available_rect.left() + xpos, available_rect.top()),
                                Pos2::new(available_rect.left() + xpos, available_rect.top() + ypos),
                            ]
                            .to_vec(),
                            Stroke::new(1.0, Color32::DARK_GRAY),
                        );
                        xpos += COLUMN_GAP;
                    }
                }
            }

            if !was_context_click && primary_clicked {
                self.visual_query.instance_view.context_menu = TableContextMenu::None;
                Popup::close_id(ui.ctx(), popup_id);
            }
            let width = match self.visual_query.instance_view.context_menu {
                TableContextMenu::CellMenu(_, _, _) => 500.0,
                TableContextMenu::QueryColumnMenu(_, _, _)
                    if self.visual_query.value_statistics.is_some() => {
                        600.0
                    }
                _ => 200.0,
            };
            popup_at(
                ui,
                popup_id,
                self.visual_query.instance_view.context_menu.pos(),
                width,
                |ui| {
                    if let Some(value_statistics) = &self.visual_query.value_statistics {
                        if show_value_statistics(value_statistics, ui, &rdf_data) {
                            self.visual_query.value_statistics = None;
                            self.visual_query.instance_view.context_menu = TableContextMenu::None;
                            Popup::close_id(ui.ctx(), popup_id);
                        }
                    } else {
                        match self.visual_query.instance_view.context_menu {
                            TableContextMenu::CellMenu(_pos, instance_index, predicate) => {
                                let mut close_menu = false;
                                let node = rdf_data.node_data.get_node_by_index(instance_index);
                                if let Some((node_iri, node)) = node {
                                    if ui.link(node_iri).clicked() {
                                        *node_action = NodeAction::BrowseNode(instance_index);
                                    }
                                    for (predicate_index, value) in &node.properties {
                                        if predicate == *predicate_index {
                                            ui.label(value.as_str_ref(&rdf_data.node_data.indexers));
                                        }
                                    }
                                    let button_text = egui::RichText::new(concatcp!(ICON_CLOSE, " Close")).size(16.0);
                                    let nav_but = egui::Button::new(button_text).fill(primary_color(ui.visuals()));
                                    let b_resp = ui.add(nav_but);
                                    if b_resp.clicked() {
                                        close_menu = true;
                                    }
                                } else {
                                    close_menu = true;
                                }

                                if close_menu {
                                    self.visual_query.instance_view.context_menu = TableContextMenu::None;
                                    Popup::close_id(ui.ctx(), popup_id);
                                }
                            }
                            TableContextMenu::QueryIriColumnMenu(_, table_idx) => {
                                let mut close_menu = false;
                                if ui.button("Group By").clicked() {
                                    self.ui_state.visual_query.grouping_open =
                                        group_query_column(&mut self.visual_query.query, table_idx, ResultColumn::Iri);
                                    close_menu = true;
                                }
                                if ui.button("Hide Column").clicked() {
                                    if let Some(table) = self
                                        .visual_query
                                        .query
                                        .root_table
                                        .as_mut()
                                        .and_then(|root| root.table_mut(table_idx))
                                    {
                                        self.visual_query.table_views.get_mut(&table.id).unwrap().show_iri = false;
                                    }
                                    close_menu = true;
                                }
                                for (label, ascending) in [("Sort Asc", true), ("Sort Desc", false)] {
                                    if ui.button(label).clicked() {
                                        self.visual_query
                                            .query
                                            .sort_iri(table_idx, &rdf_data.node_data, ascending);
                                        close_menu = true;
                                    }
                                }
                                if close_menu {
                                    self.visual_query.instance_view.context_menu = TableContextMenu::None;
                                    Popup::close_id(ui.ctx(), popup_id);
                                }
                            }
                            TableContextMenu::QueryColumnMenu(_pos, predicate, table_idx) => {
                                let mut close_menu = false;
                                if ui.button("Group By").clicked() {
                                    self.ui_state.visual_query.grouping_open =
                                        group_query_column(&mut self.visual_query.query, table_idx, |table| {
                                            ResultColumn::Property { table, predicate }
                                        });
                                    close_menu = true;
                                }
                                if ui.button("Hide Column").clicked() {
                                    if let Some(root_table) = self.visual_query.query.root_table.as_mut()
                                        && let Some(table) = root_table.table_mut(table_idx) {
                                            for column_desc in self
                                                .visual_query
                                                .table_views
                                                .get_mut(&table.id)
                                                .unwrap()
                                                .visible_predicates
                                                .iter_mut()
                                            {
                                                if column_desc.predicate_index == predicate {
                                                    column_desc.visible = false;
                                                    break;
                                                }
                                            }
                                        }
                                    close_menu = true;
                                }
                                if ui.button("Sort Asc").clicked() {
                                    let value_type = self.visual_query.query.value_type(
                                        table_idx,
                                        predicate,
                                        &self.type_index.type_instance_index,
                                    );
                                    self.visual_query.query.sort_instances(
                                        table_idx,
                                        predicate,
                                        &rdf_data.node_data,
                                        value_type,
                                        true,
                                        self.ui_state.display_language,
                                    );
                                    close_menu = true;
                                }
                                if ui.button("Sort Desc").clicked() {
                                    let value_type = self.visual_query.query.value_type(
                                        table_idx,
                                        predicate,
                                        &self.type_index.type_instance_index,
                                    );
                                    self.visual_query.query.sort_instances(
                                        table_idx,
                                        predicate,
                                        &rdf_data.node_data,
                                        value_type,
                                        false,
                                        self.ui_state.display_language,
                                    );
                                    close_menu = true;
                                }
                                if ui.button("Add Filter").clicked() {
                                    if let Some(root_table) = self.visual_query.query.root_table.as_mut()
                                        && let Some(table) = root_table.table_mut(table_idx) {
                                            self.visual_query.selected_table = Some(table.id);
                                            if !table.predicate_filters.iter().any(|f| f.predicate_iri == predicate) {
                                                table.predicate_filters.push(PredicateFilter {
                                                    predicate_iri: predicate,
                                                    ..Default::default()
                                                })
                                            }
                                        }
                                    close_menu = true;
                                }
                                if ui.button("Show Value Statistics").clicked() {
                                    let value_type = self.visual_query.query.value_type(
                                        table_idx,
                                        predicate,
                                        &self.type_index.type_instance_index,
                                    );
                                    self.visual_query.value_statistics =
                                        Some(ValueStatistics::calculate_value_statistics(
                                            predicate,
                                            value_type,
                                            &rdf_data.node_data,
                                            self.visual_query
                                                .query
                                                .instances
                                                .iter()
                                                .skip(table_idx)
                                                .step_by(self.visual_query.query.tables_pro_row),
                                        ));
                                }
                                if close_menu {
                                    self.visual_query.instance_view.context_menu = TableContextMenu::None;
                                    Popup::close_id(ui.ctx(), popup_id);
                                }
                            }
                            TableContextMenu::AggregationColumnMenu(_pos, aggr_idx) => {
                                let mut close_menu = false;
                                if ui.button("Sort Asc").clicked() {
                                    self.visual_query.query.sort_aggr(aggr_idx, true);
                                    close_menu = true;
                                }
                                if ui.button("Sort Desc").clicked() {
                                    self.visual_query.query.sort_aggr(aggr_idx, false);
                                    close_menu = true;
                                }
                                if close_menu {
                                    self.visual_query.instance_view.context_menu = TableContextMenu::None;
                                    Popup::close_id(ui.ctx(), popup_id);
                                }
                            }
                            _ => {}
                        }
                    }
                },
            );
        }
    }

    pub fn export_visual_query_dialog(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        if let Some(path) = FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name("visual_query.csv")
            .save_file()
            && let Ok(rdf_data) = self.rdf_data.read() {
                let label_context = LabelContext::new(
                    self.ui_state.display_language,
                    self.persistent_data.config_data.iri_display,
                    &rdf_data.prefix_manager,
                );
                let mut wtr = csv::Writer::from_path(path).unwrap();
                let store_res = self
                    .visual_query
                    .export_displayed_csv(
                        &mut wtr,
                        &rdf_data.node_data,
                        &label_context,
                        self.ui_state.visual_query.show_grouped_results,
                    );
                if let Err(e) = store_res {
                    self.system_message = SystemMessage::Error(format!("Can not export csv: {}", e));
                }
            }
        #[cfg(target_arch = "wasm32")]
        if let Ok(rdf_data) = self.rdf_data.read() {
            let label_context = LabelContext::new(
                self.ui_state.display_language,
                self.persistent_data.config_data.iri_display,
                &rdf_data.prefix_manager,
            );
            let mut buf = Vec::new();
            let mut wtr = csv::Writer::from_writer(buf);
            let store_res = self
                .visual_query
                .export_displayed_csv(
                    &mut wtr,
                    &rdf_data.node_data,
                    &label_context,
                    self.ui_state.visual_query.show_grouped_results,
                );
            match store_res {
                Err(e) => {
                    self.system_message = SystemMessage::Error(format!("Can not export csv: {}", e));
                }
                Ok(_) => {
                    use crate::support::uitools::web_download;
                    let buf = wtr.into_inner().unwrap();
                    let _ = web_download("visual_query.csv", &buf);
                }
            }
        }
    }
}

struct QueryTableShowContext<'a> {
    ui: &'a mut Ui,
    rdf_data: &'a RdfData,
    label_context: &'a LabelContext<'a>,
    type_index: &'a TypeInstanceIndexView,
    structure_updated: &'a mut bool,
    selected_table: &'a mut Option<TableQueryId>,
    table_views: &'a mut HashMap<TableQueryId, TableQueryView>,
    next_id: &'a mut u64,
    offset: Pos2,
}

fn show_query_table(table_query: &mut TableQuery, show_context: &mut QueryTableShowContext) {
    if let Some(type_data) = show_context
        .type_index
        .type_instance_index
        .types
        .get(&table_query.type_iri)
    {
        let selected_table = show_context.selected_table.as_ref().copied();
        let bg_fill = show_context.ui.visuals().selection.bg_fill;
        let resp = show_context.ui.scope_builder(
            UiBuilder::new().max_rect(Rect::from_min_size(
                show_context.table_views[&table_query.id].position + show_context.offset.to_vec2(),
                Vec2::new(TABLE_W, TABLE_H),
            )),
            |ui| {
                let frame = if Some(table_query.id) == selected_table {
                    Frame::group(ui.style()).fill(bg_fill)
                } else {
                    Frame::group(ui.style())
                };
                frame.show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let type_str = show_context.rdf_data.node_data.type_display(
                            table_query.type_iri,
                            show_context.label_context,
                            &show_context.rdf_data.node_data.indexers,
                        );
                        let char_len = type_str.as_str().chars().count();
                        // if label has more then 20 characters shown only the last 20 characters
                        let max_label_length = 20;
                        let type_label = if char_len > max_label_length {
                            let s = type_str.as_str();
                            let mut iter = s.char_indices().skip(char_len - max_label_length);
                            let start_byte = iter.next().map(|(i, _)| i).unwrap_or(0);
                            &s[start_byte..]
                        } else {
                            type_str.as_str()
                        };
                        if ui.label(type_label).clicked() {
                            *show_context.selected_table = Some(table_query.id);
                        }
                        if ui.button(ICON_CLEAN_ALL).clicked() {
                            show_context.table_views.get_mut(&table_query.id).unwrap().to_remove = true;
                            *show_context.structure_updated = true;
                        }
                        if !type_data.references.is_empty() {
                            ui.menu_button(ICON_LINK, |ui| {
                                if let Some(type_desc) = show_context
                                    .type_index
                                    .type_instance_index
                                    .types
                                    .get(&table_query.type_iri)
                                {
                                    for (predicate_idx, reference_characteristics) in type_desc.references.iter() {
                                        for type_idx in reference_characteristics.types.iter() {
                                            let type_str = show_context.rdf_data.node_data.type_display(
                                                *type_idx,
                                                show_context.label_context,
                                                &show_context.rdf_data.node_data.indexers,
                                            );
                                            let predicate_str = show_context.rdf_data.node_data.predicate_display(
                                                *predicate_idx,
                                                show_context.label_context,
                                                &show_context.rdf_data.node_data.indexers,
                                            );
                                            if ui
                                                .button(format!("{} -> {}", type_str.as_str(), predicate_str.as_str()))
                                                .clicked()
                                            {
                                                let id = VisualQueryView::next_table_id(show_context.next_id);
                                                show_context.table_views.insert(
                                                    id,
                                                    TableQueryView::with_predicates(
                                                        show_context
                                                            .type_index
                                                            .instance_views
                                                            .get(type_idx)
                                                            .unwrap()
                                                            .display_properties
                                                            .clone(),
                                                    ),
                                                );
                                                let ref_table_query = TableQuery {
                                                    id,
                                                    type_iri: *type_idx,
                                                    ..Default::default()
                                                };
                                                table_query.references.push(QueryReference {
                                                    predicate: *predicate_idx,
                                                    table_query: ref_table_query,
                                                    ..Default::default()
                                                });
                                                *show_context.structure_updated = true;
                                            }
                                        }
                                    }
                                }
                            });
                        }
                        if !type_data.rev_references.is_empty() {
                            ui.menu_button(ICON_REV_LINK, |ui| {
                                if let Some(type_desc) = show_context
                                    .type_index
                                    .type_instance_index
                                    .types
                                    .get(&table_query.type_iri)
                                {
                                    for (predicate_idx, reference_characteristics) in type_desc.rev_references.iter() {
                                        for type_idx in reference_characteristics.types.iter() {
                                            let type_str = show_context.rdf_data.node_data.type_display(
                                                *type_idx,
                                                show_context.label_context,
                                                &show_context.rdf_data.node_data.indexers,
                                            );
                                            let predicate_str = show_context.rdf_data.node_data.predicate_display(
                                                *predicate_idx,
                                                show_context.label_context,
                                                &show_context.rdf_data.node_data.indexers,
                                            );
                                            if ui
                                                .button(format!("{} -> {}", type_str.as_str(), predicate_str.as_str()))
                                                .clicked()
                                            {
                                                let id = VisualQueryView::next_table_id(show_context.next_id);
                                                show_context.table_views.insert(
                                                    id,
                                                    TableQueryView::with_predicates(
                                                        show_context
                                                            .type_index
                                                            .instance_views
                                                            .get(type_idx)
                                                            .unwrap()
                                                            .display_properties
                                                            .clone(),
                                                    ),
                                                );
                                                let ref_table_query = TableQuery {
                                                    id,
                                                    type_iri: *type_idx,
                                                    ..Default::default()
                                                };
                                                table_query.references.push(QueryReference {
                                                    predicate: *predicate_idx,
                                                    table_query: ref_table_query,
                                                    is_outgoing: false,
                                                    ..Default::default()
                                                });
                                                *show_context.structure_updated = true;
                                            }
                                        }
                                    }
                                }
                            });
                        }
                    });
                });
            },
        );
        if !table_query.references.is_empty() {
            let node_rect = resp.response.rect;
            let stroke = Stroke::new(1.0, show_context.ui.visuals().text_color());
            let node_style = NodeStyle {
                font_size: 10.0,
                height: 5.0,
                width: 5.0,
                ..Default::default()
            };
            for reference in table_query.references.iter_mut() {
                let painter = show_context.ui.painter();
                let points = [
                    Pos2::new(node_rect.max.x, node_rect.min.y + node_rect.height() * 0.5),
                    Pos2::new(
                        show_context.offset.x + show_context.table_views[&reference.table_query.id].position.x,
                        show_context.offset.y
                            + show_context.table_views[&reference.table_query.id].position.y
                            + TABLE_H * 0.5,
                    ),
                ];
                painter.line(points.to_vec(), stroke);
                let middle_pos = points[0] * 0.5 + (points[1].to_vec2()) * 0.5;
                let predicate_str = show_context.rdf_data.node_data.predicate_display(
                    reference.predicate,
                    show_context.label_context,
                    &show_context.rdf_data.node_data.indexers,
                );
                let predicate_label = if reference.not_exists {
                    format!("!{}", predicate_str.as_str())
                } else {
                    predicate_str.as_str().to_string()
                };
                draw_reference_label(
                    show_context.ui,
                    &predicate_label,
                    &node_style,
                    middle_pos,
                    reference,
                    show_context.structure_updated,
                );
                show_query_table(&mut reference.table_query, show_context);
            }
            table_query
                .references
                .retain(|r| !show_context.table_views[&r.table_query.id].to_remove);
        }
    }
}

fn draw_reference_label(
    ui: &mut Ui,
    label: &str,
    style: &NodeStyle,
    pos: Pos2,
    reference: &mut QueryReference,
    structure_updated: &mut bool,
) -> egui::Response {
    let (_, _, label_rect) = draw_node_label(
        ui.painter(),
        label,
        style,
        pos,
        false,
        false,
        false,
        true,
        0,
        ui.visuals(),
    );
    let id = ui.make_persistent_id(("query_reference", reference.table_query.id));
    let response = ui
        .interact(label_rect, id, Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text("Toggle whether this reference must exist");
    if response.clicked() {
        reference.not_exists = !reference.not_exists;
        *structure_updated = true;
    }
    response
}

pub fn show_query_table_details(
    ui: &mut egui::Ui,
    root_table: &mut TableQuery,
    table_views: &mut HashMap<TableQueryId, TableQueryView>,
    rdf_data: &rdf_data::RdfData,
    label_context: &LabelContext,
    type_index: &TypeInstanceIndex,
    selected_table: Option<TableQueryId>,
    structure_updated: &mut bool,
) {
    if let Some(selected_table) = selected_table {
        let has_output = root_table.iter_tables().any(|table| table.id == selected_table);
        let has_instance_output = root_table
            .iter_tables()
            .take_while(|table| table.aggregations.is_empty())
            .any(|table| table.id == selected_table);
        if let Some(table_query) = root_table.table_by_id_mut(selected_table) {
            let table_view = table_views.get_mut(&table_query.id).unwrap();
            ui.horizontal(|ui| {
                if ui.add_enabled(has_output, egui::Button::new("Show all properties")).clicked() {
                    table_view.show_iri = has_instance_output;
                    for column_desc in table_view.visible_predicates.iter_mut() {
                        column_desc.visible = true;
                    }
                }
                if ui.add_enabled(has_output, egui::Button::new("Hide all properties")).clicked() {
                    table_view.show_iri = false;
                    for column_desc in table_view.visible_predicates.iter_mut() {
                        column_desc.visible = false;
                    }
                }
                if ui.small_button("Add degree filter").clicked() {
                    table_query.degree_filters.push(DegreeFilter {
                        direction: DegreeDirection::Total,
                        predicate: None,
                        operator: DegreeOperator::Gte,
                        value: 1,
                    });
                }
            });
            let mut add_filter: Option<IriIndex> = None;
            let add_aggregation: Option<IriIndex> = None;
            ui.add_enabled(
                has_instance_output,
                egui::Checkbox::new(&mut table_view.show_iri, "IRI"),
            );
            for column_desc in table_view.visible_predicates.iter_mut() {
                let predicate_str = rdf_data.node_data.predicate_display(
                    column_desc.predicate_index,
                    label_context,
                    &rdf_data.node_data.indexers,
                );
                ui.horizontal(|ui| {
                    ui.add_enabled(
                        has_output,
                        egui::Checkbox::new(&mut column_desc.visible, predicate_str.as_str()),
                    );
                    if !table_query
                        .predicate_filters
                        .iter()
                        .any(|f| f.predicate_iri == column_desc.predicate_index)
                        && ui.button("Add Filter").clicked() {
                            add_filter = Some(column_desc.predicate_index);
                        } 
                    // Disable the old kind of aggregation in ui only first. The user should be not confused here
                    /*
                    if ui
                        .add_enabled(has_output, egui::Button::new("Add Aggregation"))
                        .clicked()
                    {
                        add_aggregation = Some(column_desc.predicate_index);
                    }
                     */
                });
            }
            if let Some(predicate_iri) = add_filter {
                table_query.predicate_filters.push(PredicateFilter {
                    predicate_iri,
                    ..Default::default()
                });
            }
            if let Some(predicate_iri) = add_aggregation {
                *structure_updated = true;
                table_query.aggregations.push(PredicateAggregation {
                    predicate_iri,
                    ..Default::default()
                });
                table_view.aggregation_widths.push(150.0);
            }
            // Filters
            let mut remove_filter = None;
            for (filter_idx, filter) in table_query.predicate_filters.iter_mut().enumerate() {
                let predicate_str = rdf_data.node_data.predicate_display(
                    filter.predicate_iri,
                    label_context,
                    &rdf_data.node_data.indexers,
                );
                ui.horizontal(|ui| {
                    ui.label(predicate_str.as_str());
                    egui::ComboBox::from_id_salt(format!("filter_type_{}", predicate_str.as_str()))
                        .selected_text(filter.filter_type.to_string())
                        .show_ui(ui, |ui| {
                            use strum::IntoEnumIterator;
                            for filter_type in crate::domain::visual_query::FilterType::iter() {
                                if ui
                                    .selectable_label(
                                        filter.filter_type == filter_type,
                                        filter_type.to_string().as_str(),
                                    )
                                    .clicked()
                                {
                                    filter.filter_type = filter_type;
                                }
                            }
                        });
                    ui.add(egui::TextEdit::singleline(&mut filter.filter_value).desired_width(100.0));
                    if ui.button(ICON_CLEAN_ALL).clicked() {
                        remove_filter = Some(filter_idx);
                    }
                });
            }
            if let Some(filter_idx) = remove_filter {
                table_query.predicate_filters.remove(filter_idx);
            }
            let mut remove_degree = None;
            for (filter_idx, filter) in table_query.degree_filters.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    let direction_label = match filter.direction {
                        DegreeDirection::In => "In",
                        DegreeDirection::Out => "Out",
                        DegreeDirection::Total => "Total",
                    };
                    let reference_label = if let Some(predicate) = filter.predicate {
                        let label = rdf_data.node_data.predicate_display(
                            predicate,
                            label_context,
                            &rdf_data.node_data.indexers,
                        );
                        format!("{}: {}", direction_label, label.as_str())
                    } else {
                        format!("{}: all references", direction_label)
                    };
                    egui::ComboBox::from_id_salt(("degree_reference", table_query.id, filter_idx))
                        .selected_text(reference_label)
                        .show_ui(ui, |ui| {
                            for (direction, label) in [
                                (DegreeDirection::In, "In: all references"),
                                (DegreeDirection::Out, "Out: all references"),
                                (DegreeDirection::Total, "Total: all references"),
                            ] {
                                if ui
                                    .selectable_label(
                                        filter.direction == direction && filter.predicate.is_none(),
                                        label,
                                    )
                                    .clicked()
                                {
                                    filter.direction = direction;
                                    filter.predicate = None;
                                }
                            }
                            if let Some(type_data) = type_index.types.get(&table_query.type_iri) {
                                for (direction, references) in [
                                    (DegreeDirection::Out, &type_data.references),
                                    (DegreeDirection::In, &type_data.rev_references),
                                ] {
                                    for predicate in references.keys() {
                                        let label = rdf_data.node_data.predicate_display(
                                            *predicate,
                                            label_context,
                                            &rdf_data.node_data.indexers,
                                        );
                                        let prefix = if direction == DegreeDirection::Out { "Out" } else { "In" };
                                        if ui
                                            .selectable_label(
                                                filter.direction == direction && filter.predicate == Some(*predicate),
                                                format!("{}: {}", prefix, label.as_str()),
                                            )
                                            .clicked()
                                        {
                                            filter.direction = direction;
                                            filter.predicate = Some(*predicate);
                                        }
                                    }
                                }
                            }
                        });
                    let operators = [
                        (DegreeOperator::Eq, "="),
                        (DegreeOperator::Lt, "<"),
                        (DegreeOperator::Lte, "<="),
                        (DegreeOperator::Gt, ">"),
                        (DegreeOperator::Gte, ">="),
                    ];
                    let operator_label = match filter.operator {
                        DegreeOperator::Eq => "=",
                        DegreeOperator::Lt => "<",
                        DegreeOperator::Lte => "<=",
                        DegreeOperator::Gt => ">",
                        DegreeOperator::Gte => ">=",
                    };
                    egui::ComboBox::from_id_salt(("degree_operator", table_query.id, filter_idx))
                        .selected_text(operator_label)
                        .show_ui(ui, |ui| {
                            for (operator, label) in operators {
                                ui.selectable_value(&mut filter.operator, operator, label);
                            }
                        });
                    ui.add(egui::DragValue::new(&mut filter.value).range(0..=usize::MAX));
                    if ui
                        .small_button(ICON_DELETE)
                        .on_hover_text("Remove degree filter")
                        .clicked()
                    {
                        remove_degree = Some(filter_idx);
                    }
                });
            }
            if let Some(filter_idx) = remove_degree {
                table_query.degree_filters.remove(filter_idx);
            }
            // Aggregations
            let mut remove_aggregation = None;
            for (agg_idx, aggregation) in table_query.aggregations.iter_mut().enumerate() {
                let predicate_str = rdf_data.node_data.predicate_display(
                    aggregation.predicate_iri,
                    label_context,
                    &rdf_data.node_data.indexers,
                );
                ui.horizontal(|ui| {
                    ui.label(predicate_str.as_str());
                    egui::ComboBox::from_id_salt(format!("aggr_type_{}_{}", predicate_str.as_str(), agg_idx))
                        .selected_text(aggregation.aggregation_type.to_string())
                        .show_ui(ui, |ui| {
                            use strum::IntoEnumIterator;
                            for aggregation_type in AggregationType::iter() {
                                if ui
                                    .selectable_label(
                                        aggregation.aggregation_type == aggregation_type,
                                        aggregation_type.to_string().as_str(),
                                    )
                                    .clicked()
                                {
                                    aggregation.aggregation_type = aggregation_type;
                                }
                            }
                        });
                    if ui.button(ICON_CLEAN_ALL).clicked() {
                        remove_aggregation = Some(agg_idx);
                        *structure_updated = true;
                    }
                });
            }
            if let Some(agg_idx) = remove_aggregation {
                table_query.aggregations.remove(agg_idx);
                table_view.aggregation_widths.remove(agg_idx);
            }
        }
    }
}

pub fn layout_query_tree(
    viewport_width: f32,
    root: &mut TableQuery,
    table_views: &mut HashMap<TableQueryId, TableQueryView>,
) {
    layout_tree(
        viewport_width - PANEL_W,
        PANEL_H,
        root,
        table_views,
        Vec2::new(TABLE_W, TABLE_H),
        TABLE_H_GAP,
        TABLE_V_GAP,
    );
}

fn layout_tree(
    width: f32,
    height: f32,
    root: &mut TableQuery,
    table_views: &mut HashMap<TableQueryId, TableQueryView>,
    box_size: Vec2,
    h_gap: f32,
    v_gap: f32,
) {
    // 1️⃣ Measure required size
    let tree_width = measure_width(root, box_size.x, h_gap);
    let tree_height = measure_height(root, box_size.y, v_gap);

    // 2️⃣ Center if it fits, else top-left
    let offset_x = if tree_width < width {
        (width - tree_width) * 0.5
    } else {
        0.0
    };

    let offset_y = if tree_height < height {
        (height - tree_height) * 0.5
    } else {
        0.0
    };

    // 3️⃣ Assign positions
    assign_positions(root, table_views, offset_x, offset_y, box_size, h_gap, v_gap);
}

fn measure_width(node: &TableQuery, box_width: f32, h_gap: f32) -> f32 {
    if node.references.is_empty() {
        return box_width;
    }

    let max_child_width = node
        .references
        .iter()
        .map(|c| measure_width(&c.table_query, box_width, h_gap))
        .fold(0.0, f32::max);

    box_width + h_gap + max_child_width
}

fn measure_height(node: &TableQuery, box_height: f32, v_gap: f32) -> f32 {
    if node.references.is_empty() {
        return box_height;
    }

    let mut total = 0.0;

    for (i, child) in node.references.iter().enumerate() {
        if i > 0 {
            total += v_gap;
        }
        total += measure_height(&child.table_query, box_height, v_gap);
    }

    total.max(box_height)
}

fn assign_positions(
    node: &mut TableQuery,
    table_views: &mut HashMap<TableQueryId, TableQueryView>,
    start_x: f32,
    start_y: f32,
    box_size: Vec2,
    h_gap: f32,
    v_gap: f32,
) -> f32 {
    let subtree_height = measure_height(node, box_size.y, v_gap);

    // Center this node vertically in subtree
    let node_y = start_y + subtree_height * 0.5 - box_size.y * 0.5;
    table_views.get_mut(&node.id).unwrap().position = Pos2::new(start_x, node_y);

    if node.references.is_empty() {
        return subtree_height;
    }

    let mut current_y = start_y;

    for child in &mut node.references {
        let child_height = measure_height(&child.table_query, box_size.y, v_gap);

        assign_positions(
            &mut child.table_query,
            table_views,
            start_x + box_size.x + h_gap,
            current_y,
            box_size,
            h_gap,
            v_gap,
        );

        current_y += child_height + v_gap;
    }

    subtree_height
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{NodeData, prefix_manager::PrefixManager};
    use rdf_analytics::domain::type_index::TypeData;
    use rdf_core::IriDisplay;

    fn details_frame(
        context: &egui::Context,
        query: &mut TableQuery,
        views: &mut HashMap<TableQueryId, TableQueryView>,
        rdf_data: &RdfData,
        type_index: &TypeInstanceIndex,
        events: Vec<egui::Event>,
    ) -> HashMap<String, Rect> {
        let label_context = LabelContext::new(0, IriDisplay::Prefixed, &rdf_data.prefix_manager);
        let mut output = context.run_ui(
            egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0))),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    show_query_table_details(
                        ui,
                        query,
                        views,
                        rdf_data,
                        &label_context,
                        type_index,
                        Some(TableQueryId::default()),
                        &mut false,
                    );
                });
            },
        );
        output.textures_delta.clear();
        output
            .shapes
            .into_iter()
            .filter_map(|clipped| match clipped.shape {
                egui::Shape::Text(text) => Some((text.galley.job.text.clone(), text.visual_bounding_rect())),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn add_to_visual_graph_uses_joined_rows_and_preserves_existing_graph() {
        use crate::uistate::layout::NodeCommand;

        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        app.display_type = DisplayType::VisualQuery;
        app.visible_nodes.lock_layout = true;
        app.persistent_data.config_data.max_visible_nodes = 1;
        let (first, second, third, existing, predicate) = {
            let mut data = app.rdf_data.write().unwrap();
            let nodes = &mut data.node_data;
            let first = nodes.get_node_index_or_insert("ex:first", false);
            let second = nodes.get_node_index_or_insert("ex:second", false);
            let third = nodes.get_node_index_or_insert("ex:third", false);
            let existing = nodes.get_node_index_or_insert("ex:existing", false);
            let predicate = nodes.get_predicate_index("ex:related");
            nodes
                .get_node_by_index_mut(first)
                .unwrap()
                .1
                .references
                .push((predicate, second));
            nodes
                .get_node_by_index_mut(second)
                .unwrap()
                .1
                .reverse_references
                .push((predicate, first));
            (first, second, third, existing, predicate)
        };
        assert!(app.visible_nodes.add_by_index(existing));
        assert!(app.visible_nodes.add_by_index(first));
        let root = app.visual_query.allocate_table_id();
        app.visual_query.query.root_table = Some(TableQuery {
            id: root,
            ..Default::default()
        });
        app.visual_query.table_views.insert(root, TableQueryView::default());
        app.ui_state.visual_query.selected_type_iri = Some(0);
        app.visual_query.query.tables_pro_row = 2;
        app.visual_query.query.set_joined_rows(Vec::new(), Vec::new());
        app.visual_query.query.grouped_result = Some(crate::domain::visual_query::GroupedQueryResult {
            columns: vec![],
            rows: vec![vec![]],
        });
        app.ui_state.visual_query.show_grouped_results = true;

        let frame = |app: &mut RdfGlanceApp, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| app.show_visual_query(ui));
                },
            );
            output.textures_delta.clear();
            let mut add_button = None;
            let mut export_button = None;
            for clipped in output.shapes {
                if let egui::Shape::Text(text) = clipped.shape {
                    if text.galley.job.text == "Add to Visual Graph" {
                        add_button = Some(text.visual_bounding_rect().center());
                    } else if text.galley.job.text.ends_with(" Export CSV") {
                        export_button = Some(text.visual_bounding_rect().center());
                    }
                }
            }
            (add_button.unwrap(), export_button)
        };
        let click = |app: &mut RdfGlanceApp, pos| {
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(app, vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(app, vec![event(false)]);
        };

        let button = frame(&mut app, vec![]).0;
        click(&mut app, button);
        assert_eq!(app.display_type, DisplayType::VisualQuery);
        assert_eq!(app.visible_nodes.nodes.read().unwrap().len(), 2);

        app.visual_query
            .query
            .set_joined_rows(vec![first, second, first, third], Vec::new());
        app.visual_query.query.grouped_result = Some(Default::default());
        app.ui_state.visual_query.show_grouped_results = true;
        let (button, export) = frame(&mut app, vec![]);
        assert!(export.unwrap().x < button.x);
        click(&mut app, button);
        assert_eq!(app.display_type, DisplayType::Graph);
        let nodes = app.visible_nodes.nodes.read().unwrap();
        assert_eq!(
            nodes.iter().map(|node| node.node_index).collect::<Vec<_>>(),
            vec![first, second, third, existing]
        );
        let edges = app.visible_nodes.edges.read().unwrap();
        assert_eq!(edges.len(), 1);
        assert_eq!(
            (
                nodes[edges[0].from].node_index,
                nodes[edges[0].to].node_index,
                edges[0].predicate
            ),
            (first, second, predicate)
        );
        drop(edges);
        drop(nodes);
        assert_eq!(app.visible_nodes.undo_stack.len(), 3);
        match app.visible_nodes.undo_stack.last().unwrap() {
            NodeCommand::AddElements(added) => {
                let mut added = added.clone();
                added.sort_unstable();
                assert_eq!(added, vec![second, third]);
            }
            _ => panic!("expected a single add-nodes undo command"),
        }
        app.add_joined_query_to_graph();
        assert_eq!(app.visible_nodes.undo_stack.len(), 3);
        assert_eq!(app.visible_nodes.edges.read().unwrap().len(), 1);
        app.visible_nodes
            .undo(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
        assert_eq!(app.visible_nodes.nodes.read().unwrap().len(), 2);
        assert!(app.visible_nodes.edges.read().unwrap().is_empty());
        app.visible_nodes
            .redo(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
        assert_eq!(app.visible_nodes.nodes.read().unwrap().len(), 4);
        assert_eq!(app.visible_nodes.edges.read().unwrap().len(), 1);
    }

    #[test]
    fn running_grouping_selects_grouped_results_and_joined_rows_remain_available() {
        use crate::domain::visual_query::{QueryAggregation, ResultAggregate};

        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        app.ui_state.visual_query.selected_type_iri = Some(0);
        let id = app.visual_query.allocate_table_id();
        app.visual_query.query.root_table = Some(TableQuery {
            id,
            ..Default::default()
        });
        app.visual_query.table_views.insert(id, TableQueryView::default());
        app.visual_query.query.tables_pro_row = 1;
        app.visual_query.query.set_joined_rows(Vec::new(), Vec::new());
        app.visual_query.query.grouping = Some(QueryAggregation {
            aggregates: vec![ResultAggregate::CountRows],
            ..Default::default()
        });

        let mut frame = |events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| app.show_visual_query(ui));
                },
            );
            output.textures_delta.clear();
            let text: HashMap<_, _> = output
                .shapes
                .into_iter()
                .filter_map(|clipped| match clipped.shape {
                    egui::Shape::Text(text) => {
                        Some((text.galley.job.text.clone(), text.visual_bounding_rect().center()))
                    }
                    _ => None,
                })
                .collect();
            (text, app.ui_state.visual_query.show_grouped_results)
        };
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let mut click = |pos| {
            frame(vec![egui::Event::PointerMoved(pos), event(pos, true)]);
            frame(vec![event(pos, false)]);
            frame(vec![])
        };

        let (text, _) = click(Pos2::ZERO);
        let (text, _) = click(text["Edit grouping"]);
        let (text, grouped) = click(text["Run grouping"]);
        assert!(grouped);
        assert!(text.contains_key("Grouped results: 1"));
        assert!(text.contains_key("0"));
        assert!(text.keys().any(|label| label.ends_with(" Export CSV")));

        let (text, grouped) = click(text["Joined rows: 0"]);
        assert!(!grouped);
        assert!(!text.contains_key("0"));
        assert!(!text.keys().any(|label| label.ends_with(" Export CSV")));
        let (text, grouped) = click(text["Grouped results: 1"]);
        assert!(grouped);
        assert!(text.contains_key("0"));
    }

    #[test]
    fn dragging_iri_header_separator_resizes_only_that_query_table() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        let first = app.visual_query.allocate_table_id();
        let second = app.visual_query.allocate_table_id();
        app.visual_query.query.root_table = Some(TableQuery {
            id: first,
            references: vec![QueryReference {
                table_query: TableQuery {
                    id: second,
                    row_index: 1,
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        });
        app.visual_query.query.tables_pro_row = 2;
        for (id, iri_width) in [(first, 120.0), (second, 160.0)] {
            app.visual_query.table_views.insert(
                id,
                TableQueryView {
                    show_iri: true,
                    iri_width,
                    ..Default::default()
                },
            );
        }

        let mut frame = |events| {
            let mut origin = Pos2::ZERO;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 400.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        origin = ui.max_rect().left_top();
                        app.show_query_result(ui, &mut NodeAction::None);
                    });
                },
            );
            output.textures_delta.clear();
            origin
        };
        let separator = frame(vec![]) + Vec2::new(120.0 + COLUMN_GAP + 160.0, ROW_HIGHT / 2.0);
        let end = separator + Vec2::new(60.0, 0.0);
        let event = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(separator), event(separator, true)]);
        frame(vec![egui::Event::PointerMoved(end)]);
        frame(vec![event(end, false)]);

        assert_eq!(app.visual_query.table_views[&first].iri_width, 120.0);
        assert_eq!(app.visual_query.table_views[&second].iri_width, 220.0);
    }

    #[test]
    fn iri_checkbox_defaults_on_without_properties_and_can_hide_column() {
        let context = egui::Context::default();
        let rdf_data = RdfData {
            node_data: NodeData::new(),
            prefix_manager: PrefixManager::new(),
        };
        let type_index = TypeInstanceIndex::default();
        let mut query = TableQuery::default();
        let id = query.id;
        let mut views = HashMap::from([(id, TableQueryView::with_predicates(Vec::new()))]);
        assert!(views[&id].show_iri);

        let mut frame = |events| details_frame(&context, &mut query, &mut views, &rdf_data, &type_index, events);
        let pos = frame(vec![])["IRI"].center();
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), event(true)]);
        frame(vec![event(false)]);
        assert!(!views[&id].show_iri);
    }

    #[test]
    fn degree_filter_controls_add_edit_and_remove() {
        let context = egui::Context::default();
        let mut rdf_data = RdfData {
            node_data: NodeData::new(),
            prefix_manager: PrefixManager::new(),
        };
        let predicate = rdf_data.node_data.get_predicate_index("ex:knows");
        let mut type_data = TypeData::new(0);
        type_data.references.insert(predicate, Default::default());
        type_data.rev_references.insert(predicate, Default::default());
        let mut type_index = TypeInstanceIndex::default();
        type_index.types.insert(0, type_data);
        let mut query = TableQuery::default();
        let mut views = HashMap::from([(query.id, TableQueryView::default())]);
        let mut frame = |events| details_frame(&context, &mut query, &mut views, &rdf_data, &type_index, events);
        let mut shapes = frame(vec![]);
        let mut click = |shapes: &HashMap<String, Rect>, text: &str| {
            let pos = shapes
                .get(text)
                .unwrap_or_else(|| panic!("missing UI text: {text}; available: {:?}", shapes.keys()))
                .center();
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(vec![event(false)]);
            frame(vec![])
        };
        shapes = click(&shapes, "Add degree filter");
        shapes = click(&shapes, "Total: all references");
        shapes = click(&shapes, "Out: ex:knows");
        shapes = click(&shapes, ">=");
        shapes = click(&shapes, "<");
        click(&shapes, "1");
        drop(click);
        let select_all = egui::Modifiers {
            ctrl: true,
            command: true,
            ..Default::default()
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        shapes = frame(vec![
            key(egui::Key::A, select_all),
            egui::Event::Text("3".to_owned()),
            key(egui::Key::Enter, egui::Modifiers::NONE),
        ]);
        drop(frame);
        assert_eq!(query.degree_filters.len(), 1);
        assert_eq!(query.degree_filters[0].direction, DegreeDirection::Out);
        assert_eq!(query.degree_filters[0].predicate, Some(predicate));
        assert_eq!(query.degree_filters[0].operator, DegreeOperator::Lt);
        assert_eq!(query.degree_filters[0].value, 3);

        let pos = shapes[ICON_DELETE].center();
        let mut frame = |events| details_frame(&context, &mut query, &mut views, &rdf_data, &type_index, events);
        let event = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(vec![egui::Event::PointerMoved(pos), event(true)]);
        frame(vec![event(false)]);
        assert!(query.degree_filters.is_empty());
    }

    #[test]
    fn reference_label_click_toggles_not_exists() {
        let context = egui::Context::default();
        let mut reference = QueryReference::default();
        let mut structure_updated = false;
        let mut label_rect = Rect::NOTHING;
        let mut frame = |events: Vec<egui::Event>| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::splat(300.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        label_rect = draw_reference_label(
                            ui,
                            "predicate",
                            &NodeStyle::default(),
                            Pos2::new(150.0, 150.0),
                            &mut reference,
                            &mut structure_updated,
                        )
                        .rect;
                    });
                },
            );
            output.textures_delta.clear();
            (label_rect, reference.not_exists, structure_updated)
        };
        let (rect, _, _) = frame(vec![]);
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let outside = Pos2::new(10.0, 10.0);
        frame(vec![egui::Event::PointerMoved(outside), click(outside, true)]);
        let (_, not_exists, updated) = frame(vec![click(outside, false)]);
        assert!(!not_exists);
        assert!(!updated);
        let inside = rect.center();
        frame(vec![egui::Event::PointerMoved(inside), click(inside, true)]);
        let (_, not_exists, updated) = frame(vec![click(inside, false)]);
        assert!(not_exists);
        assert!(updated);
        frame(vec![click(inside, true)]);
        let (_, not_exists, updated) = frame(vec![click(inside, false)]);
        assert!(!not_exists);
        assert!(updated);
    }
}
