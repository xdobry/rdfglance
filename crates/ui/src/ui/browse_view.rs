use const_format::concatcp;
use egui::Key;
use egui_extras::{Column, StripBuilder, TableBuilder};

use crate::{
    IriIndex, RdfGlanceApp,
    domain::{LabelContext, Literal, NObject, NodeData, graph_styles::GVisualizationStyle},
    support::uitools::{find_shortcut_pressed, primary_color},
    ui::{
        style::{ICON_FILTER, ICON_GRAPH},
        table_view::TABLES_UPPER_AREA_HEIGHT,
    },
    uistate::UIState,
    uistate::actions::NodeAction,
    uistate::actions::ReferenceAction,
    uistate::ref_selection::RefSelection,
};

impl RdfGlanceApp {
    pub fn show_table(&mut self, ui: &mut egui::Ui) -> NodeAction {
        let mut action_type_index: NodeAction = NodeAction::None;
        ui.horizontal(|ui| {
            ui.horizontal(|ui| {
                ui.add_enabled_ui(self.nav_pos > 0, |ui| {
                    if (ui.button("\u{2b05}").clicked()
                        || ui.input(|i| i.modifiers.alt && i.key_pressed(egui::Key::ArrowLeft)))
                        && self.nav_pos > 0
                    {
                        self.nav_pos -= 1;
                        let object_iri_index = self.nav_history[self.nav_pos];
                        self.show_object_by_index(object_iri_index, false);
                    }
                });
                ui.add_enabled_ui(
                    !self.nav_history.is_empty() && self.nav_pos < self.nav_history.len() - 1,
                    |ui| {
                        if (ui.button("\u{27a1}").clicked()
                            || ui.input(|i| i.modifiers.alt && i.key_pressed(egui::Key::ArrowRight)))
                            && !self.nav_history.is_empty()
                            && self.nav_pos < self.nav_history.len() - 1
                        {
                            self.nav_pos += 1;
                            let object_iri_index = self.nav_history[self.nav_pos];
                            self.show_object_by_index(object_iri_index, false);
                        }
                    },
                );
            });
            egui::TextEdit::singleline(&mut self.object_iri).show(ui);
            if ui.button("Load Object").clicked() {
                tracing::info!("load object: {}", self.object_iri);
                self.show_object();
            }
            let search_field = ui.add(egui::TextEdit::singleline(&mut self.search_string).hint_text("Search"));
            if find_shortcut_pressed(ui) {
                search_field.request_focus();
            }
            // a single line text field gives up the focus on enter,
            // consume it so that it does not also open the selected reference
            let enter_pressed =
                search_field.lost_focus() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
            if ui.button("Search").clicked() || enter_pressed {
                self.search_nodes();
            }
            if ui
                .checkbox(&mut self.search_case_sensitive, "Aa")
                .on_hover_text("case sensitive")
                .changed()
            {
                self.search_nodes();
            }
        });
        self.ui_state.screenshot_content_rect = Some(ui.available_rect_before_wrap().intersect(ui.clip_rect()));
        let mut node_to_click: ReferenceAction = ReferenceAction::None;
        if !self.search_results.is_empty() {
            ui.horizontal(|ui| {
                ui.heading(format!("Search Results ({})", self.search_results.len()));
                if ui.button("Reset Search").clicked() {
                    self.search_results.clear();
                }
            });
            if !self.search_results.is_empty()
                && let Ok(rdf_data) = self.rdf_data.read() {
                    TableBuilder::new(ui)
                        .striped(true)
                        .column(Column::remainder())
                        .column(Column::remainder())
                        .column(Column::remainder())
                        .max_scroll_height(TABLES_UPPER_AREA_HEIGHT)
                        .header(20.0, |mut header| {
                            header.col(|ui| {
                                ui.strong("Node");
                            });
                            header.col(|ui| {
                                ui.strong("Found property");
                            });
                            header.col(|ui| {
                                ui.strong("Found value");
                            });
                        })
                        .body(|body| {
                            body.rows(20.0, self.search_results.len(), |mut row| {
                                let result = self.search_results[row.index()];
                                row.col(|ui| {
                                    if let Some((iri, _)) = rdf_data.node_data.get_node_by_index(result.node_index) {
                                        if ui.link(iri.as_ref()).clicked() {
                                            action_type_index = NodeAction::BrowseNode(result.node_index);
                                        }
                                    } else {
                                        ui.label("<unknown node>");
                                    }
                                });
                                row.col(|ui| {
                                    let predicate = rdf_data
                                        .node_data
                                        .get_predicate(result.found_property_index)
                                        .unwrap_or("<unknown property>");
                                    ui.label(predicate);
                                });
                                row.col(|ui| {
                                    if let Some(value) = result.matched_value(&rdf_data.node_data) {
                                        ui.add(egui::Label::new(value).truncate().show_tooltip_when_elided(false))
                                            .on_hover_text(value);
                                    } else {
                                        ui.label("<unknown value>");
                                    }
                                });
                            });
                        });
                }
        }
        if let Some(current_iri_index) = self.current_iri {
            if let Ok(rdf_data) = self.rdf_data.read() {
                let current_node = rdf_data.node_data.get_node_by_index(current_iri_index);
                if let Some((iri, current_node)) = current_node {
                    let full_iri = rdf_data.prefix_manager.get_full_opt(iri).unwrap_or(iri.clone());
                    ui.horizontal(|ui| {
                        ui.strong("full iri:");
                        ui.label(full_iri);
                    });
                    let button_text = egui::RichText::new(concatcp!(ICON_GRAPH, " See in Visual Graph (G)")).size(16.0);
                    let nav_but = egui::Button::new(button_text).fill(primary_color(ui.visuals()));
                    let b_resp = ui.add(nav_but);
                    if b_resp.clicked()
                        || (!ui.ctx().text_edit_focused()
                            && ui.input(|i| i.modifiers.is_none() && i.key_pressed(egui::Key::G)))
                    {
                        action_type_index = NodeAction::ShowVisual(current_iri_index);
                    }
                    b_resp.on_hover_text("This will add the node to the visual graph and switch to visual graph view. The node will be selected.");
                    let label_context = LabelContext::new(
                        self.ui_state.display_language,
                        self.persistent_data.config_data.iri_display,
                        &rdf_data.prefix_manager,
                    );
                    ui.horizontal(|ui| {
                        ui.strong("types:");
                        for type_index in &current_node.types {
                            let type_label = rdf_data.node_data.type_display(
                                *type_index,
                                &label_context,
                                &rdf_data.node_data.indexers,
                            );
                            if ui.button(type_label.as_str()).clicked() {
                                action_type_index = NodeAction::ShowType(*type_index);
                            }
                        }
                    });
                    if current_node.properties.is_empty() {
                        let h = (ui.available_height() - 40.0).max(300.0);
                        node_to_click = show_refs_table(
                            ui,
                            current_node,
                            &rdf_data.node_data,
                            &self.visualization_style,
                            &self.ui_state,
                            h,
                            &label_context,
                            &mut self.ref_selection,
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                            .show(ui, |ui| {
                                ui.heading("Data Property");
                                let avialable_width = (ui.available_width() - 100.0).max(200.0);
                                egui::Grid::new("properties")
                                    .striped(true)
                                    .max_col_width(avialable_width)
                                    .show(ui, |ui| {
                                        for (predicate_index, prop_value) in &current_node.properties {
                                            if self.persistent_data.config_data.suppress_other_language_data
                                                && let Literal::LangString(lang, _) = prop_value
                                                    && *lang != self.ui_state.display_language {
                                                        if *lang == 0 && self.ui_state.display_language != 0 {
                                                            // it is fallback language so display if reall language could not be found
                                                            let mut found = false;
                                                            for (predicate_index2, prop_value2) in
                                                                &current_node.properties
                                                            {
                                                                if predicate_index2 == predicate_index
                                                                    && prop_value2 != prop_value
                                                                    && let Literal::LangString(lang, _) = prop_value2
                                                                        && *lang == self.ui_state.display_language {
                                                                            found = true;
                                                                            break;
                                                                        }
                                                            }
                                                            if found {
                                                                continue;
                                                            }
                                                        } else {
                                                            continue;
                                                        }
                                                    }
                                            let predicate_label = rdf_data.node_data.predicate_display(
                                                *predicate_index,
                                                &label_context,
                                                &rdf_data.node_data.indexers,
                                            );
                                            ui.label(predicate_label.as_str());
                                            ui.label(prop_value.as_str_ref(&rdf_data.node_data.indexers));
                                            ui.end_row();
                                        }
                                    });
                                let h = (ui.available_height() - 40.0).max(300.0);
                                node_to_click = show_refs_table(
                                    ui,
                                    current_node,
                                    &rdf_data.node_data,
                                    &self.visualization_style,
                                    &self.ui_state,
                                    h,
                                    &label_context,
                                    &mut self.ref_selection,
                                );
                            });
                    }
                }
            }
        } else {
            ui.heading("No node selected. Please enter Node IRI or click node link from table or graph view.");
        }
        match node_to_click {
            ReferenceAction::None => {}
            ReferenceAction::ShowNode(iri_index) => {
                action_type_index = NodeAction::BrowseNode(iri_index);
            }
            ReferenceAction::Filter(node_type, instances) => {
                action_type_index = NodeAction::ShowTypeInstances(node_type, instances);
            }
        }
        action_type_index
    }
}

pub fn show_refs_table(
    ui: &mut egui::Ui,
    current_node: &NObject,
    node_data: &NodeData,
    color_cache: &GVisualizationStyle,
    layout_data: &UIState,
    h: f32,
    label_context: &LabelContext,
    ref_selection: &mut RefSelection,
) -> ReferenceAction {
    let mut node_to_click: ReferenceAction = ReferenceAction::None;
    if !matches!(ref_selection, RefSelection::None) {
        ui.input(|i| {
            if i.key_pressed(Key::ArrowDown) {
                ref_selection.move_down(current_node);
            } else if i.key_pressed(Key::ArrowUp) {
                ref_selection.move_up();
            } else if i.key_pressed(Key::ArrowRight) {
                ref_selection.move_right(current_node);
            } else if i.key_pressed(Key::ArrowLeft) {
                ref_selection.move_left(current_node);
            }
        });
    }
    StripBuilder::new(ui)
        .size(egui_extras::Size::exact(600.0))
        .size(egui_extras::Size::exact(600.0)) // Two resizable panels with equal initial width
        .horizontal(|mut strip| {
            strip.cell(|ui| {
                let ref_result = show_references(
                    node_data,
                    color_cache,
                    ui,
                    "References",
                    &current_node.references,
                    layout_data,
                    h,
                    "ref",
                    label_context,
                    ref_selection.ref_index(false),
                );
                if ref_result != ReferenceAction::None {
                    node_to_click = ref_result;
                }
            });
            strip.cell(|ui| {
                ui.push_id("ref2", |ui| {
                    let ref_result = show_references(
                        node_data,
                        color_cache,
                        ui,
                        "Referenced by",
                        &current_node.reverse_references,
                        layout_data,
                        h,
                        "ref_by",
                        label_context,
                        ref_selection.ref_index(true),
                    );
                    if ref_result != ReferenceAction::None {
                        node_to_click = ref_result;
                    }
                });
            });
        });
    node_to_click
}

pub fn show_references(
    node_data: &NodeData,
    color_cache: &GVisualizationStyle,
    ui: &mut egui::Ui,
    label: &str,
    references: &[(IriIndex, IriIndex)],
    layout_data: &UIState,
    height: f32,
    id_salt: &str,
    label_context: &LabelContext,
    selected_idx: Option<usize>,
) -> ReferenceAction {
    let mut node_to_click: ReferenceAction = ReferenceAction::None;
    if !references.is_empty() {
        ui.heading(label);
        let mut has_enter = false;
        let mut has_find = false;
        if !ui.ctx().text_edit_focused() {
            ui.input(|i| {
                if i.key_pressed(Key::Enter) {
                    has_enter = true;
                } else if i.modifiers.is_none() && i.key_pressed(Key::F) {
                    has_find = true;
                }
            });
        }
        let text_height = egui::TextStyle::Body
            .resolve(ui.style())
            .size
            .max(ui.spacing().interact_size.y);

        let table: TableBuilder<'_> = TableBuilder::new(ui)
            .striped(true)
            .id_salt(id_salt)
            .resizable(true)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(100.0).at_least(30.0).at_most(300.0))
            .column(Column::exact(200.0).at_least(30.0).at_most(300.0))
            .column(Column::exact(100.0).at_least(30.0).at_most(300.0))
            .column(Column::exact(100.0).at_least(30.0).at_most(300.0))
            .column(Column::exact(20.0))
            .min_scrolled_height(height)
            .max_scroll_height(height);

        table
            .header(20.0, |mut header| {
                header.col(|ui| {
                    ui.strong("Predicate");
                });
                header.col(|ui| {
                    ui.strong("Iri");
                });
                header.col(|ui| {
                    ui.strong("Type");
                });
                header.col(|ui| {
                    ui.strong("Label");
                });
                header.col(|ui| {
                    ui.strong("F");
                });
            })
            .body(|body| {
                body.rows(text_height, references.len(), |mut row| {
                    let (predicate_index, ref_index) = references.get(row.index()).unwrap();
                    row.col(|ui| {
                        let predicate_label =
                            node_data.predicate_display(*predicate_index, label_context, &node_data.indexers);
                        ui.label(predicate_label.as_str());
                    });
                    let mut row_selected = false;
                    if selected_idx == Some(row.index()) {
                        row.set_selected(true);
                        row_selected = true;
                        if has_enter {
                            node_to_click = ReferenceAction::ShowNode(*ref_index);
                        }
                    }
                    if let Some((ref_iri, ref_node)) = node_data.get_node_by_index(*ref_index) {
                        row.col(|ui| {
                            if ui.link(ref_iri).clicked() {
                                node_to_click = ReferenceAction::ShowNode(*ref_index);
                            }
                        });
                        row.col(|ui| {
                            let mut types_label: String = String::new();
                            ref_node.types.iter().for_each(|type_index| {
                                if !types_label.is_empty() {
                                    types_label.push_str(", ");
                                }
                                types_label.push_str(
                                    node_data
                                        .type_display(*type_index, label_context, &node_data.indexers)
                                        .as_str(),
                                );
                            });
                            ui.label(types_label);
                        });
                        row.col(|ui| {
                            let label =
                                ref_node.node_label_opt(color_cache, layout_data.display_language, &node_data.indexers);
                            if let Some(label) = label {
                                ui.label(label);
                            }
                        });
                        row.col(|ui| {
                            if ref_node.types.is_empty() {
                                ui.label("?");
                            } else {
                                if (row_selected && has_find) || ui.button(ICON_FILTER).clicked() {
                                    let node_type = ref_node.types.first().unwrap();
                                    // collected all instance of same predicate and type
                                    let instances: Vec<IriIndex> = references
                                        .iter()
                                        .filter(|(pred, iref_index)| {
                                            if pred == predicate_index {
                                                if let Some((_iri, nobject)) = node_data.get_node_by_index(*iref_index)
                                                {
                                                    nobject.types.contains(node_type)
                                                } else {
                                                    false
                                                }
                                            } else {
                                                false
                                            }
                                        })
                                        .map(|(_pred, iref_index)| *iref_index)
                                        .collect();
                                    node_to_click = ReferenceAction::Filter(*node_type, instances);
                                }
                            }
                        });
                    }
                });
            });
    }
    node_to_click
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Pos2, Rect, Vec2};

    #[test]
    fn search_value_hover_shows_one_full_tooltip_for_long_and_short_values() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        let long = format!("needle {}", "a long value ".repeat(40));
        let short = "needle short";
        {
            let mut data = app.rdf_data.write().unwrap();
            let nodes = &mut data.node_data;
            let long_property = nodes.get_predicate_index("ex:long");
            let short_property = nodes.get_predicate_index("ex:short");
            let long_value = nodes.indexers.literal_cache.push_str(&long);
            let short_value = nodes.indexers.literal_cache.push_str(short);
            nodes.put_node(
                "ex:node",
                NObject {
                    types: Vec::new(),
                    properties: vec![
                        (long_property, Literal::String(long_value)),
                        (short_property, Literal::String(short_value)),
                    ],
                    references: Vec::new(),
                    reverse_references: Vec::new(),
                    has_subject: true,
                    is_blank_node: false,
                },
            );
        }
        app.search_string = "needle".into();
        app.search_nodes();
        let frame = |app: &mut RdfGlanceApp, time, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))),
                    time: Some(time),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        app.show_table(ui);
                    });
                },
            );
            output.textures_delta.clear();
            output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) => Some((
                        text.galley.job.text.clone(),
                        text.visual_bounding_rect(),
                        text.galley.elided,
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        let initial = frame(&mut app, 0.0, vec![]);
        let long_cell = initial.iter().find(|(text, _, _)| text == &long).unwrap();
        assert!(long_cell.2);
        frame(&mut app, 0.1, vec![egui::Event::PointerMoved(long_cell.1.center())]);
        for time in [0.2, 0.3, 0.5, 0.8] {
            frame(&mut app, time, vec![]);
        }
        let hovered = frame(&mut app, 1.0, vec![]);
        assert_eq!(
            hovered.iter().filter(|(text, _, _)| text == &long).count(),
            2,
            "expected one label and one tooltip"
        );

        let short_cell = initial.iter().find(|(text, _, _)| text == short).unwrap();
        assert!(!short_cell.2);
        frame(&mut app, 1.1, vec![egui::Event::PointerMoved(short_cell.1.center())]);
        for time in [1.2, 1.3, 1.5, 1.8] {
            frame(&mut app, time, vec![]);
        }
        let hovered = frame(&mut app, 2.0, vec![]);
        assert_eq!(hovered.iter().filter(|(text, _, _)| text == short).count(), 2);
    }

    #[test]
    fn enter_in_search_field_runs_the_node_search() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        {
            let mut data = app.rdf_data.write().unwrap();
            let nodes = &mut data.node_data;
            let property = nodes.get_predicate_index("ex:property");
            let value = nodes.indexers.literal_cache.push_str("needle");
            nodes.put_node(
                "ex:node",
                NObject {
                    types: Vec::new(),
                    properties: vec![(property, Literal::String(value))],
                    references: Vec::new(),
                    reverse_references: Vec::new(),
                    has_subject: true,
                    is_blank_node: false,
                },
            );
        }
        app.search_string = "needle".into();

        let frame = |app: &mut RdfGlanceApp, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        app.show_table(ui);
                    });
                },
            );
            output.textures_delta.clear();
            output.shapes.into_iter().find_map(|shape| match shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "needle" => {
                    Some(text.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        let enter = || egui::Event::Key {
            key: Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let pos = frame(&mut app, vec![]).unwrap();
        frame(&mut app, vec![enter()]);
        assert!(app.search_results.is_empty(), "the search field is not focused");

        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, vec![egui::Event::PointerMoved(pos), click(true)]);
        frame(&mut app, vec![click(false)]);
        frame(&mut app, vec![enter()]);
        assert_eq!(app.search_results.len(), 1);
    }

    #[test]
    fn find_shortcut_focuses_search_field_and_typing_stays_in_browse_view() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        let node_index = {
            let mut data = app.rdf_data.write().unwrap();
            let nodes = &mut data.node_data;
            let type_index = nodes.get_type_index("ex:Type");
            let predicate = nodes.get_predicate_index("ex:knows");
            let node = |references| NObject {
                types: vec![type_index],
                properties: Vec::new(),
                references,
                reverse_references: Vec::new(),
                has_subject: true,
                is_blank_node: false,
            };
            let target = nodes.put_node("ex:target", node(Vec::new()));
            nodes.put_node("ex:source", node(vec![(predicate, target)]))
        };
        app.show_object_by_index(node_index, true);

        let frame = |app: &mut RdfGlanceApp, mut events: Vec<egui::Event>| {
            let mut action = NodeAction::None;
            if let Some(egui::Event::Key { modifiers, .. }) = events.first() {
                events.insert(0, egui::Event::ModifiersChanged(*modifiers));
            }
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        action = app.show_table(ui);
                    });
                },
            );
            output.textures_delta.clear();
            action
        };
        let key = |key, modifiers| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        };
        frame(&mut app, vec![]);
        let action = frame(&mut app, vec![key(Key::F, egui::Modifiers::COMMAND)]);
        assert!(matches!(action, NodeAction::None));

        for (letter, text) in [(Key::F, "f"), (Key::G, "g")] {
            let action = frame(
                &mut app,
                vec![key(letter, egui::Modifiers::NONE), egui::Event::Text(text.into())],
            );
            assert!(matches!(action, NodeAction::None));
        }
        assert_eq!(app.search_string, "fg");
        let action = frame(&mut app, vec![key(Key::Enter, egui::Modifiers::NONE)]);
        assert!(matches!(action, NodeAction::None));
    }

    #[test]
    fn node_search_case_checkbox_reapplies_the_search() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        {
            let mut data = app.rdf_data.write().unwrap();
            let nodes = &mut data.node_data;
            let property = nodes.get_predicate_index("ex:property");
            let value = nodes.indexers.literal_cache.push_str("Needle");
            nodes.put_node(
                "ex:node",
                NObject {
                    types: Vec::new(),
                    properties: vec![(property, Literal::String(value))],
                    references: Vec::new(),
                    reverse_references: Vec::new(),
                    has_subject: true,
                    is_blank_node: false,
                },
            );
        }
        app.search_string = "needle".into();
        app.search_nodes();
        assert_eq!(app.search_results.len(), 1);
        assert!(!app.search_case_sensitive);

        let frame = |app: &mut RdfGlanceApp, events| {
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        app.show_table(ui);
                    });
                },
            );
            output.textures_delta.clear();
            output.shapes.into_iter().find_map(|shape| match shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == "Aa" => Some(text.visual_bounding_rect().center()),
                _ => None,
            })
        };
        let pos = frame(&mut app, vec![]).unwrap();
        let click = |app: &mut RdfGlanceApp| {
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(app, vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(app, vec![event(false)]);
        };
        click(&mut app);
        assert!(app.search_case_sensitive);
        assert!(app.search_results.is_empty());
        click(&mut app);
        assert!(!app.search_case_sensitive);
        assert_eq!(app.search_results.len(), 1);
    }

    #[test]
    fn search_results_show_matched_values_in_a_bounded_scrollable_table() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        let first = {
            let mut data = app.rdf_data.write().unwrap();
            let nodes = &mut data.node_data;
            let property = nodes.get_predicate_index("ex:property");
            let non_matching = nodes.indexers.literal_cache.push_str("unrelated value");
            let mut first = None;
            for index in 0..60 {
                let matching = nodes.indexers.literal_cache.push_str(&format!("needle value {index}"));
                let id = nodes.put_node(
                    &format!("ex:node{index:02}"),
                    NObject {
                        types: Vec::new(),
                        properties: vec![
                            (property, Literal::String(non_matching)),
                            (property, Literal::String(matching)),
                        ],
                        references: Vec::new(),
                        reverse_references: Vec::new(),
                        has_subject: true,
                        is_blank_node: false,
                    },
                );
                first.get_or_insert(id);
            }
            first.unwrap()
        };
        app.search_string = "needle".into();
        app.search_nodes();
        assert_eq!(app.search_results.len(), 60);
        app.search_string = "edited search".into();

        let frame = |app: &mut RdfGlanceApp, events| {
            let mut action = NodeAction::None;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(900.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        action = app.show_table(ui);
                    });
                },
            );
            output.textures_delta.clear();
            let text: std::collections::HashMap<_, _> = output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) => Some((text.galley.job.text.clone(), text.visual_bounding_rect())),
                    _ => None,
                })
                .collect();
            (action, text)
        };
        let (_, text) = frame(&mut app, vec![]);
        let value_header = text["Found value"];
        assert!(text.contains_key("needle value 0"));
        assert!(!text.contains_key("unrelated value"));
        assert!(!text.contains_key("needle value 59"));
        let no_node = text["No node selected. Please enter Node IRI or click node link from table or graph view."];
        assert!(no_node.top() - value_header.top() <= TABLES_UPPER_AREA_HEIGHT + 35.0);

        let pos = text["ex:node00"].center();
        let click = |pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        frame(&mut app, vec![egui::Event::PointerMoved(pos), click(true)]);
        let (action, _) = frame(&mut app, vec![click(false)]);
        assert!(matches!(action, NodeAction::BrowseNode(id) if id == first));

        frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(value_header.center() + Vec2::new(0.0, 50.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: Vec2::new(0.0, -180.0),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let (_, scrolled) = frame(&mut app, vec![]);
        assert!(
            scrolled
                .get("needle value 0")
                .is_none_or(|rect| rect.top() < text["needle value 0"].top())
        );
    }
}
