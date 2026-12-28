use std::cmp::Ordering;

use egui::{Color32, CursorIcon, Popup, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use egui_extras::{Size, StripBuilder};
use rdf_core::{Literal, NodeData};

use crate::{
    RdfGlanceApp,
    domain::{
        LabelContext,
        visual_query::{
            GroupedQueryResult, GroupedResultColumn, GroupedResultValue, HavingFilter, HavingOperator,
            QueryAggregation, ResultAggregate, ResultColumn, TableQueryId, VisualQuery,
        },
    },
    integration::visual_query::{
        GroupingTable, aggregate_parts, column_label, grouped_column_label, grouped_value_text, grouping_tables,
    },
    support::uitools::{ScrollBar, popup_at},
    ui::{
        style::ICON_DELETE,
        table_view::{COLUMN_GAP, ROW_HIGHT, text_wrapped},
    },
    uistate::actions::NodeAction,
};

pub(super) fn group_query_column(
    query: &mut VisualQuery,
    table_index: usize,
    column: impl FnOnce(TableQueryId) -> ResultColumn,
) -> bool {
    let Some(table) = query.root_table.as_ref().and_then(|root| {
        root.iter_tables()
            .take_while(|table| table.aggregations.is_empty())
            .nth(table_index)
    }) else {
        return false;
    };
    let key = column(table.id);
    if add_group_key(query.grouping.get_or_insert_with(Default::default), key) {
        query.grouped_result = None;
    }
    true
}

impl RdfGlanceApp {
    pub(super) fn show_query_grouping_dialog(&mut self, ctx: &egui::Context) {
        if !self.ui_state.visual_query.grouping_open {
            return;
        }
        if self.visual_query.query.root_table.is_none() {
            self.ui_state.visual_query.grouping_open = false;
            return;
        }
        let Ok(data) = self.rdf_data.read() else {
            return;
        };
        let labels = LabelContext::new(
            self.ui_state.display_language,
            self.persistent_data.config_data.iri_display,
            &data.prefix_manager,
        );
        let tables = grouping_tables(&self.visual_query, &data.node_data, &labels);
        let query = &mut self.visual_query.query;
        let state = &mut self.ui_state.visual_query;
        let type_index = &self.type_index.type_instance_index;
        let modal = egui::Modal::new(egui::Id::unique("visual_query_grouping")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width().min(1100.0) - 32.0).max(0.0));
            ui.heading("Group results");
            ui.label("Grouping uses the current joined rows.");
            let changed = egui::ScrollArea::vertical()
                .max_height((ctx.content_rect().height() - 160.0).max(80.0))
                .show(ui, |ui| {
                    grouping_editor(ui, query.grouping.get_or_insert_with(Default::default), &tables)
                })
                .inner;
            if changed {
                query.grouped_result = None;
                state.show_grouped_results = false;
                state.grouping_error = None;
            }
            ui.separator();
            let validation = query.validate_grouping(type_index);
            if let Some(error) = validation.as_ref().err().or(state.grouping_error.as_ref()) {
                ui.label(error);
            }
            ui.horizontal(|ui| {
                let run = ui
                    .add_enabled(validation.is_ok(), egui::Button::new("Run grouping"))
                    .clicked();
                (run, ui.button("Done").clicked())
            })
            .inner
        });
        if modal.inner.0 {
            match query.run_grouping(
                &data.node_data,
                type_index,
                &data.prefix_manager,
                self.ui_state.display_language,
            ) {
                Ok(()) => {
                    state.grouping_open = false;
                    state.show_grouped_results = true;
                    state.grouping_error = None;
                    state.grouped_scroll_pos = 0.0;
                    state.grouped_scroll_drag = None;
                    state.grouped_column_widths.clear();
                    state.grouped_column_resize = None;
                    state.grouped_column_menu = None;
                    ctx.request_repaint();
                    return;
                }
                Err(error) => state.grouping_error = Some(error),
            }
        }
        if modal.inner.1 || modal.should_close() {
            state.grouping_open = false;
            state.grouping_error = None;
            if query.grouping.as_ref().is_some_and(|grouping| {
                grouping.group_by.is_empty() && grouping.aggregates.is_empty() && grouping.having.is_empty()
            }) {
                query.grouping = None;
            }
        }
    }

    pub(super) fn show_grouped_query_result(&mut self, ui: &mut Ui, node_action: &mut NodeAction) {
        let Some(result) = &self.visual_query.query.grouped_result else {
            return;
        };
        let Ok(data) = self.rdf_data.read() else { return };
        let nodes = &data.node_data;
        let labels = LabelContext::new(
            self.ui_state.display_language,
            self.persistent_data.config_data.iri_display,
            &data.prefix_manager,
        );
        let tables = grouping_tables(&self.visual_query, nodes, &labels);
        let state = &mut self.ui_state.visual_query;
        state.grouped_column_widths.resize(result.columns.len(), 210.0);
        let height = ui.available_height();
        let needed_len = (result.rows.len() + 2) as f32 * ROW_HIGHT;
        state.grouped_scroll_pos = state.grouped_scroll_pos.clamp(0.0, (needed_len - height).max(0.0));
        let popup_id = ui.make_persistent_id("grouped_query_column_menu");
        StripBuilder::new(ui)
            .size(Size::remainder())
            .size(Size::exact(20.0))
            .horizontal(|mut strip| {
                strip.cell(|ui| {
                    let rect = ui.max_rect();
                    let (_, response) = ui.allocate_at_least(ui.available_size(), Sense::click_and_drag());
                    let mouse = response.hover_pos().unwrap_or(Pos2::new(0.0, 0.0));
                    if response.clicked() {
                        state.grouped_column_menu = None;
                        Popup::close_id(ui.ctx(), popup_id);
                    }
                    if response.drag_stopped() {
                        state.grouped_column_resize = None;
                    }
                    if response.dragged()
                        && let Some((index, start_x)) = state.grouped_column_resize
                        && let Some(width) = state.grouped_column_widths.get_mut(index)
                    {
                        *width = (mouse.x - start_x).max(75.0);
                        ui.output_mut(|output| output.cursor_icon = CursorIcon::ResizeHorizontal);
                    }

                    let painter = ui.painter();
                    painter.rect_filled(
                        Rect::from_min_size(rect.left_top(), Vec2::new(rect.width(), ROW_HIGHT)),
                        0.0,
                        ui.visuals().code_bg_color,
                    );
                    let mut xpos = 0.0;
                    for (index, (column, width)) in result.columns.iter().zip(&state.grouped_column_widths).enumerate()
                    {
                        let label = grouped_column_label(*column, &tables);
                        let top_left = rect.left_top() + Vec2::new(xpos, 0.0);
                        text_wrapped(&label, *width, painter, top_left, false, true, ui.visuals());
                        let header_rect = Rect::from_min_size(top_left, Vec2::new(*width, ROW_HIGHT)).intersect(rect);
                        if response.secondary_clicked() && header_rect.contains(mouse) {
                            state.grouped_column_menu = Some((mouse, index));
                            Popup::open_id(ui.ctx(), popup_id);
                        } else if header_rect.contains(mouse) {
                            ui.output_mut(|output| output.cursor_icon = CursorIcon::ContextMenu);
                        }
                        ui.interact(
                            header_rect,
                            ui.make_persistent_id(("grouped_header", index)),
                            Sense::hover(),
                        )
                        .on_hover_text(label);
                        let separator =
                            Rect::from_min_size(top_left + Vec2::new(*width - 3.0, 0.0), Vec2::new(6.0, ROW_HIGHT));
                        if separator.contains(mouse) {
                            ui.output_mut(|output| output.cursor_icon = CursorIcon::ResizeHorizontal);
                            if ui.input(|input| input.pointer.button_pressed(egui::PointerButton::Primary))
                                && state.grouped_column_resize.is_none()
                            {
                                state.grouped_column_resize = Some((index, mouse.x - width));
                            }
                        }
                        xpos += width + COLUMN_GAP;
                    }

                    let first = (state.grouped_scroll_pos / ROW_HIGHT) as usize;
                    let capacity = ((height / ROW_HIGHT) as usize).max(2) - 1;
                    let mut ypos = ROW_HIGHT;
                    for (index, row) in result.rows.iter().enumerate().skip(first).take(capacity) {
                        if index.is_multiple_of(2) {
                            painter.rect_filled(
                                Rect::from_min_size(
                                    rect.left_top() + Vec2::new(0.0, ypos),
                                    Vec2::new(rect.width(), ROW_HIGHT),
                                ),
                                0.0,
                                ui.visuals().faint_bg_color,
                            );
                        }
                        let mut xpos = 0.0;
                        for (column_index, (value, width)) in row.iter().zip(&state.grouped_column_widths).enumerate() {
                            let top_left = rect.left_top() + Vec2::new(xpos, ypos);
                            let cell_rect = Rect::from_min_size(top_left, Vec2::new(*width, ROW_HIGHT)).intersect(rect);
                            let iri_hovered = matches!(value, GroupedResultValue::Iri(id)
                                if nodes.get_node_by_index(*id).is_some() && cell_rect.contains(mouse));
                            if iri_hovered
                                && response.clicked()
                                && let GroupedResultValue::Iri(id) = value
                            {
                                *node_action = NodeAction::BrowseNode(*id);
                            }
                            let text = grouped_value_text(value, nodes);
                            text_wrapped(
                                text.as_ref(),
                                *width,
                                painter,
                                top_left,
                                iri_hovered,
                                false,
                                ui.visuals(),
                            );
                            ui.interact(
                                cell_rect,
                                ui.make_persistent_id(("grouped_cell", index, column_index)),
                                Sense::hover(),
                            )
                            .on_hover_text(text.as_ref());
                            xpos += width + COLUMN_GAP;
                            if xpos > rect.width() {
                                break;
                            }
                        }
                        ypos += ROW_HIGHT;
                    }
                    let mut xpos = 0.0;
                    for width in &state.grouped_column_widths {
                        xpos += width;
                        painter.line(
                            vec![
                                Pos2::new(rect.left() + xpos, rect.top()),
                                Pos2::new(rect.left() + xpos, rect.top() + ypos),
                            ],
                            Stroke::new(1.0, Color32::DARK_GRAY),
                        );
                        xpos += COLUMN_GAP;
                    }
                });
                strip.cell(|ui| {
                    ui.add(ScrollBar::new(
                        &mut state.grouped_scroll_pos,
                        &mut state.grouped_scroll_drag,
                        needed_len,
                        height,
                    ));
                    state.grouped_scroll_pos = state.grouped_scroll_pos.clamp(0.0, (needed_len - height).max(0.0));
                });
            });
        if let Some((pos, column)) = state.grouped_column_menu {
            let mut sort = None;
            popup_at(ui, popup_id, pos, 200.0, |ui| {
                for (label, ascending) in [("Sort Asc", true), ("Sort Desc", false)] {
                    if ui.button(label).clicked() {
                        sort = Some(ascending);
                    }
                }
            });
            if let Some(ascending) = sort {
                if let Some(result) = self.visual_query.query.grouped_result.as_mut() {
                    sort_grouped_result(result, column, ascending, nodes);
                }
                state.grouped_scroll_pos = 0.0;
                state.grouped_scroll_drag = None;
                state.grouped_column_menu = None;
                Popup::close_id(ui.ctx(), popup_id);
                ui.ctx().request_repaint();
            } else if !Popup::is_id_open(ui.ctx(), popup_id) {
                state.grouped_column_menu = None;
            }
        }
    }
}

#[derive(Clone, Copy)]
enum SortNumber {
    Int(i64),
    Float(f64),
}

#[derive(Clone, Copy)]
enum SortValue<'a> {
    Missing,
    Number(SortNumber),
    Text(&'a str),
}

fn sort_value<'a>(value: Option<&'a GroupedResultValue>, nodes: &'a NodeData) -> SortValue<'a> {
    match value {
        None | Some(GroupedResultValue::Missing | GroupedResultValue::Literal(Literal::NoValue())) => {
            SortValue::Missing
        }
        Some(GroupedResultValue::Int(value)) => SortValue::Number(SortNumber::Int(*value)),
        Some(GroupedResultValue::Float(value)) => SortValue::Number(SortNumber::Float(*value)),
        Some(GroupedResultValue::Iri(id)) => {
            SortValue::Text(nodes.get_node_by_index(*id).map_or("", |(iri, _)| iri.as_ref()))
        }
        Some(GroupedResultValue::Literal(literal)) => {
            let text = literal.as_str_ref(&nodes.indexers);
            if let Ok(value) = text.trim().parse::<i64>() {
                SortValue::Number(SortNumber::Int(value))
            } else if let Ok(value) = text.trim().parse::<f64>()
                && value.is_finite()
            {
                SortValue::Number(SortNumber::Float(value))
            } else {
                SortValue::Text(text)
            }
        }
    }
}

fn compare_int_float(integer: i64, float: f64) -> Ordering {
    if float.is_nan() || float >= 9_223_372_036_854_775_808.0 {
        return Ordering::Less;
    }
    if float < i64::MIN as f64 {
        return Ordering::Greater;
    }
    match integer.cmp(&(float as i64)) {
        Ordering::Equal if float.fract() > 0.0 => Ordering::Less,
        Ordering::Equal if float.fract() < 0.0 => Ordering::Greater,
        order => order,
    }
}

fn compare_sort_values(a: SortValue<'_>, b: SortValue<'_>) -> Ordering {
    use SortNumber::{Float, Int};
    use SortValue::{Missing, Number, Text};
    match (a, b) {
        (Missing, Missing) => Ordering::Equal,
        (Missing, _) | (Number(_), Text(_)) => Ordering::Less,
        (_, Missing) | (Text(_), Number(_)) => Ordering::Greater,
        (Text(a), Text(b)) => a.cmp(b),
        (Number(Int(a)), Number(Int(b))) => a.cmp(&b),
        (Number(Int(a)), Number(Float(b))) => compare_int_float(a, b),
        (Number(Float(a)), Number(Int(b))) => compare_int_float(b, a).reverse(),
        (Number(Float(a)), Number(Float(b))) => match (a.is_nan(), b.is_nan()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => a.partial_cmp(&b).unwrap(),
        },
    }
}

pub fn sort_grouped_result(result: &mut GroupedQueryResult, column: usize, ascending: bool, nodes: &NodeData) {
    if column >= result.columns.len() {
        return;
    }
    result.rows.sort_by(|a, b| {
        let order = compare_sort_values(sort_value(a.get(column), nodes), sort_value(b.get(column), nodes));
        if ascending { order } else { order.reverse() }
    });
}

fn grouping_editor(ui: &mut Ui, grouping: &mut QueryAggregation, tables: &[GroupingTable]) -> bool {
    ui.columns(3, |columns| {
        let mut changed = false;
        let left = &mut columns[0];
        left.heading("Group by");
        if let Some(key) = pick_column(left, "Add grouping property", tables) {
            changed |= add_group_key(grouping, key);
        }
        let mut remove_key = None;
        for (index, key) in grouping.group_by.iter().enumerate() {
            left.push_id(index, |ui| {
                if removable_item_label(ui, &column_label(*key, tables), "Remove group key") {
                    remove_key = Some(index);
                }
            });
        }
        if let Some(index) = remove_key {
            grouping.group_by.remove(index);
            changed = true;
        }
        if grouping.group_by.is_empty() {
            left.label("No group keys: summarize all joined rows.");
        }

        let middle = &mut columns[1];
        middle.heading("Aggregates");
        if let Some(column) = pick_column(middle, "Add aggregate", tables) {
            aggregate_for_column(grouping, column);
            changed = true;
        }
        if middle.button("Add count of rows").clicked() && !grouping.aggregates.contains(&ResultAggregate::CountRows) {
            grouping.aggregates.push(ResultAggregate::CountRows);
            changed = true;
        }
        let mut remove_aggregate_index = None;
        for (index, aggregate) in grouping.aggregates.iter_mut().enumerate() {
            middle.push_id(index, |ui| {
                ui.separator();
                let (name, column) = aggregate_parts(*aggregate);
                let label = column.map_or_else(|| name.to_string(), |column| column_label(column, tables));
                if removable_item_label(ui, &label, "Remove aggregate") {
                    remove_aggregate_index = Some(index);
                }
                if let Some(column) = column {
                    egui::ComboBox::from_id_salt("operation")
                        .selected_text(name)
                        .show_ui(ui, |ui| {
                            for option in [
                                ResultAggregate::Count(column),
                                ResultAggregate::CountDistinct(column),
                                ResultAggregate::Sum(column),
                                ResultAggregate::Avg(column),
                                ResultAggregate::Min(column),
                                ResultAggregate::Max(column),
                            ] {
                                if matches!(column, ResultColumn::Iri(_))
                                    && !matches!(option, ResultAggregate::Count(_) | ResultAggregate::CountDistinct(_))
                                {
                                    continue;
                                }
                                changed |= ui
                                    .selectable_value(aggregate, option, aggregate_parts(option).0)
                                    .changed();
                            }
                        });
                }
            });
        }
        if let Some(index) = remove_aggregate_index {
            remove_aggregate(grouping, index);
            changed = true;
        }
        if grouping.aggregates.is_empty() {
            middle.label("Add at least one aggregate.");
        }

        let right = &mut columns[2];
        right.heading("HAVING filters");
        let mut add_having_index = None;
        let mut add_having_column = None;
        right.menu_button("Add HAVING filter", |ui| {
            for (index, aggregate) in grouping.aggregates.iter().enumerate() {
                let label = grouped_column_label(GroupedResultColumn::Aggregate(*aggregate), tables);
                if ui.button(label).clicked() {
                    add_having_index = Some(index);
                    ui.close_kind(egui::UiKind::Menu);
                }
            }
            if let Some(column) = pick_column(ui, "New aggregate for property", tables) {
                add_having_column = Some(column);
                ui.close_kind(egui::UiKind::Menu);
            }
        });
        if let Some(column) = add_having_column {
            add_having_index = Some(aggregate_for_column(grouping, column));
        }
        if let Some(index) = add_having_index {
            add_having(grouping, index);
            changed = true;
        }
        let mut remove_having_index = None;
        for (index, filter) in grouping.having.iter_mut().enumerate() {
            right.push_id(index, |ui| {
                ui.separator();
                let label = grouping
                    .aggregates
                    .get(filter.aggregate_index)
                    .map(|aggregate| grouped_column_label(GroupedResultColumn::Aggregate(*aggregate), tables))
                    .unwrap_or_else(|| "Unavailable aggregate".to_string());
                if removable_item_label(ui, &label, "Remove HAVING filter") {
                    remove_having_index = Some(index);
                }
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt("operator")
                        .selected_text(operator_label(filter.operator))
                        .show_ui(ui, |ui| {
                            for op in [
                                HavingOperator::Eq,
                                HavingOperator::Ne,
                                HavingOperator::Lt,
                                HavingOperator::Lte,
                                HavingOperator::Gt,
                                HavingOperator::Gte,
                            ] {
                                changed |= ui
                                    .selectable_value(&mut filter.operator, op, operator_label(op))
                                    .changed();
                            }
                        });
                    changed |= ui
                        .add(
                            egui::TextEdit::singleline(&mut filter.value)
                                .hint_text("Value")
                                .desired_width(100.0),
                        )
                        .changed();
                });
            });
        }
        if let Some(index) = remove_having_index {
            grouping.having.remove(index);
            changed = true;
        }
        changed
    })
}

fn removable_item_label(ui: &mut Ui, label: &str, tooltip: &str) -> bool {
    ui.horizontal(|ui| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let remove = ui.small_button(ICON_DELETE).on_hover_text(tooltip).clicked();
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(label).truncate()).on_hover_text(label);
            });
            remove
        })
        .inner
    })
    .inner
}

fn pick_column(ui: &mut Ui, label: &str, tables: &[GroupingTable]) -> Option<ResultColumn> {
    let mut selected = None;
    ui.add_enabled_ui(!tables.is_empty(), |ui| {
        ui.menu_button(label, |ui| {
            for table in tables {
                ui.menu_button(&table.label, |ui| {
                    for (column, label) in &table.columns {
                        if ui.button(label).clicked() {
                            selected = Some(*column);
                            ui.close_kind(egui::UiKind::Menu);
                        }
                    }
                });
            }
            if selected.is_some() {
                ui.close_kind(egui::UiKind::Menu);
            }
        });
    });
    selected
}

fn add_group_key(grouping: &mut QueryAggregation, key: ResultColumn) -> bool {
    if grouping.group_by.contains(&key) {
        return false;
    }
    grouping.group_by.push(key);
    true
}

fn aggregate_for_column(grouping: &mut QueryAggregation, column: ResultColumn) -> usize {
    let aggregate = match column {
        ResultColumn::Iri(_) => ResultAggregate::CountDistinct(column),
        ResultColumn::Property { .. } => ResultAggregate::Count(column),
    };
    if let Some(index) = grouping.aggregates.iter().position(|existing| *existing == aggregate) {
        return index;
    }
    let index = grouping.aggregates.len();
    grouping.aggregates.push(aggregate);
    index
}

fn add_having(grouping: &mut QueryAggregation, aggregate_index: usize) {
    grouping.having.push(HavingFilter {
        aggregate_index,
        operator: HavingOperator::Gte,
        value: String::new(),
    });
}

fn remove_aggregate(grouping: &mut QueryAggregation, index: usize) {
    grouping.aggregates.remove(index);
    grouping.having.retain(|filter| filter.aggregate_index != index);
    for filter in &mut grouping.having {
        if filter.aggregate_index > index {
            filter.aggregate_index -= 1;
        }
    }
}

fn operator_label(operator: HavingOperator) -> &'static str {
    match operator {
        HavingOperator::Eq => "=",
        HavingOperator::Ne => "!=",
        HavingOperator::Lt => "<",
        HavingOperator::Lte => "<=",
        HavingOperator::Gt => ">",
        HavingOperator::Gte => ">=",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::visual_query::{
        GroupedQueryResult, GroupedResultColumn, QueryReference, TableQuery, TableQueryView,
    };

    #[test]
    fn grouping_editor_uses_three_columns_and_manages_having_filters() {
        let context = egui::Context::default();
        let table = TableQueryId(1);
        let iri = ResultColumn::Iri(table);
        let property = ResultColumn::Property { table, predicate: 1 };
        let tables = vec![GroupingTable {
            label: "T".into(),
            columns: vec![(iri, "IRI".into()), (property, "p".into())],
        }];
        let mut grouping = QueryAggregation {
            group_by: vec![iri],
            aggregates: vec![ResultAggregate::CountRows, ResultAggregate::Count(property)],
            having: vec![HavingFilter {
                aggregate_index: 1,
                operator: HavingOperator::Gt,
                value: "7".into(),
            }],
        };
        let frame = |grouping: &mut QueryAggregation, events| {
            let mut changed = false;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 500.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        changed = grouping_editor(ui, grouping, &tables);
                    });
                },
            );
            output.textures_delta.clear();
            let text: Vec<_> = output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) => Some((text.galley.job.text.clone(), text.visual_bounding_rect())),
                    _ => None,
                })
                .collect();
            (changed, text)
        };
        let click = |grouping: &mut QueryAggregation, pos| {
            let event = |pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            frame(grouping, vec![egui::Event::PointerMoved(pos), event(true)]);
            frame(grouping, vec![event(false)])
        };
        let find = |text: &[(String, Rect)], name: &str| text.iter().find(|(label, _)| label == name).unwrap().1;

        let (_, text) = frame(&mut grouping, vec![]);
        let group_heading = find(&text, "Group by");
        let aggregate_heading = find(&text, "Aggregates");
        let having_heading = find(&text, "HAVING filters");
        assert!(group_heading.left() < aggregate_heading.left());
        assert!(aggregate_heading.left() < having_heading.left());
        let mut trash: Vec<_> = text
            .iter()
            .filter_map(|(label, rect)| (label == ICON_DELETE).then_some(*rect))
            .collect();
        trash.sort_by(|a, b| {
            a.center()
                .x
                .total_cmp(&b.center().x)
                .then(a.center().y.total_cmp(&b.center().y))
        });
        assert_eq!(trash.len(), 4);
        assert!(trash[0].left() > find(&text, "T - IRI").right());
        assert!(trash[1].left() > find(&text, "Count rows").right());
        assert!(trash[3].left() > find(&text, "Count (T - p)").right());

        let menu = find(&text, "Add HAVING filter").center();
        click(&mut grouping, menu);
        let (_, text) = frame(&mut grouping, vec![]);
        let count_rows = text
            .iter()
            .find(|(label, rect)| label == "Count rows" && rect.left() > having_heading.left())
            .unwrap()
            .1
            .center();
        let (changed, _) = click(&mut grouping, count_rows);
        assert!(changed);
        assert_eq!(grouping.having.len(), 2);
        assert_eq!(grouping.having[1].aggregate_index, 0);

        let (changed, _) = click(&mut grouping, trash[0].center());
        assert!(changed);
        assert!(grouping.group_by.is_empty());

        let (_, text) = frame(&mut grouping, vec![]);
        let mut aggregate_trash: Vec<_> = text
            .iter()
            .filter_map(|(label, rect)| {
                (label == ICON_DELETE && rect.left() > aggregate_heading.left() && rect.left() < having_heading.left())
                    .then_some(*rect)
            })
            .collect();
        aggregate_trash.sort_by(|a, b| a.center().y.total_cmp(&b.center().y));
        let (changed, _) = click(&mut grouping, aggregate_trash[1].center());
        assert!(changed);
        assert_eq!(grouping.aggregates, [ResultAggregate::CountRows]);
        assert_eq!(grouping.having.len(), 1);
        assert_eq!(grouping.having[0].aggregate_index, 0);

        let (_, text) = frame(&mut grouping, vec![]);
        let having_trash = text
            .iter()
            .find(|(label, rect)| label == ICON_DELETE && rect.left() > having_heading.left())
            .unwrap()
            .1;
        let (changed, _) = click(&mut grouping, having_trash.center());
        assert!(changed);
        assert!(grouping.having.is_empty());

        click(&mut grouping, menu);
        let (_, text) = frame(&mut grouping, vec![]);
        click(&mut grouping, find(&text, "New aggregate for property").center());
        let (_, text) = frame(&mut grouping, vec![]);
        click(&mut grouping, find(&text, "T").center());
        let (_, text) = frame(&mut grouping, vec![]);
        let (changed, _) = click(&mut grouping, find(&text, "p").center());
        assert!(changed);
        assert_eq!(
            grouping.aggregates,
            [ResultAggregate::CountRows, ResultAggregate::Count(property)]
        );
        assert_eq!(grouping.having[0].aggregate_index, 1);

        let (_, text) = frame(&mut grouping, vec![]);
        click(&mut grouping, find(&text, ">=").center());
        let (_, text) = frame(&mut grouping, vec![]);
        let (changed, _) = click(&mut grouping, find(&text, "<").center());
        assert!(changed);
        assert_eq!(grouping.having[0].operator, HavingOperator::Lt);
        let (_, text) = frame(&mut grouping, vec![]);
        click(&mut grouping, find(&text, "Value").center());
        let (changed, _) = frame(&mut grouping, vec![egui::Event::Text("12".into())]);
        assert!(changed);
        assert_eq!(grouping.having[0].value, "12");
    }

    #[test]
    fn grouped_iri_cells_highlight_and_browse_the_selected_node() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        let (first, second, literal) = {
            let mut data = app.rdf_data.write().unwrap();
            let nodes = &mut data.node_data;
            (
                nodes.node_cache.get_node_index_or_insert("ex:first", false),
                nodes.node_cache.get_node_index_or_insert("ex:second", false),
                Literal::String(nodes.indexers.literal_cache.push_str("example literal")),
            )
        };
        let table = app.visual_query.allocate_table_id();
        app.visual_query.query.root_table = Some(TableQuery {
            id: table,
            ..Default::default()
        });
        app.visual_query.table_views.insert(table, TableQueryView::default());
        app.visual_query.query.grouped_result = Some(GroupedQueryResult {
            columns: vec![
                GroupedResultColumn::GroupKey(ResultColumn::Iri(table)),
                GroupedResultColumn::Aggregate(ResultAggregate::CountRows),
                GroupedResultColumn::GroupKey(ResultColumn::Iri(table)),
            ],
            rows: vec![vec![
                GroupedResultValue::Iri(first),
                GroupedResultValue::Literal(literal),
                GroupedResultValue::Iri(second),
            ]],
        });
        app.ui_state.visual_query.show_grouped_results = true;
        let frame = |app: &mut RdfGlanceApp, events| {
            let mut action = NodeAction::None;
            let mut selection_color = Color32::TRANSPARENT;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1000.0, 700.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        selection_color = ui.visuals().selection.stroke.color;
                        action = app.show_visual_query(ui);
                    });
                },
            );
            output.textures_delta.clear();
            let text: std::collections::HashMap<_, _> = output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) => Some((
                        text.galley.job.text.clone(),
                        (
                            text.visual_bounding_rect().center(),
                            text.galley.job.sections[0].format.color,
                        ),
                    )),
                    _ => None,
                })
                .collect();
            (action, text, selection_color)
        };
        let click = |pos, button, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (_, initial, _) = frame(&mut app, vec![]);
        let (first_pos, normal_color) = initial["ex:first"];
        let second_pos = initial["ex:second"].0;
        let literal_pos = initial["example literal"].0;
        let (_, hovered, selection_color) = frame(&mut app, vec![egui::Event::PointerMoved(first_pos)]);
        assert_eq!(hovered["ex:first"].1, selection_color);
        assert_ne!(hovered["ex:first"].1, normal_color);
        let (_, hovered_literal, _) = frame(&mut app, vec![egui::Event::PointerMoved(literal_pos)]);
        assert_eq!(hovered_literal["example literal"].1, normal_color);

        for (pos, expected) in [(first_pos, first), (second_pos, second)] {
            frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(pos),
                    click(pos, egui::PointerButton::Primary, true),
                ],
            );
            let (action, _, _) = frame(&mut app, vec![click(pos, egui::PointerButton::Primary, false)]);
            assert!(matches!(action, NodeAction::BrowseNode(id) if id == expected));
        }
        for (pos, button) in [
            (literal_pos, egui::PointerButton::Primary),
            (first_pos, egui::PointerButton::Secondary),
        ] {
            frame(&mut app, vec![egui::Event::PointerMoved(pos), click(pos, button, true)]);
            let (action, _, _) = frame(&mut app, vec![click(pos, button, false)]);
            assert!(matches!(action, NodeAction::None));
        }
    }

    #[test]
    fn grouped_sort_orders_numeric_literals_aggregates_text_and_missing() {
        let mut nodes = NodeData::new();
        let number_type = nodes.indexers.get_data_type_index("xsd:integer");
        let typed_two = Literal::TypedString(number_type, nodes.indexers.literal_cache.push_str("2"));
        let typed_ten = Literal::TypedString(number_type, nodes.indexers.literal_cache.push_str("10"));
        let text_z = Literal::String(nodes.indexers.literal_cache.push_str("zebra"));
        let text_a = Literal::String(nodes.indexers.literal_cache.push_str("apple"));
        let iri = nodes.node_cache.get_node_index_or_insert("ex:banana", false);
        let mut result = GroupedQueryResult {
            columns: vec![
                GroupedResultColumn::Aggregate(ResultAggregate::CountRows),
                GroupedResultColumn::Aggregate(ResultAggregate::CountRows),
            ],
            rows: vec![
                vec![GroupedResultValue::Literal(typed_ten), GroupedResultValue::Int(0)],
                vec![GroupedResultValue::Missing, GroupedResultValue::Int(1)],
                vec![GroupedResultValue::Float(2.5), GroupedResultValue::Int(2)],
                vec![GroupedResultValue::Literal(text_z), GroupedResultValue::Int(3)],
                vec![GroupedResultValue::Literal(typed_two), GroupedResultValue::Int(4)],
                vec![GroupedResultValue::Int(-3), GroupedResultValue::Int(5)],
                vec![GroupedResultValue::Literal(text_a), GroupedResultValue::Int(6)],
                vec![GroupedResultValue::Iri(iri), GroupedResultValue::Int(7)],
                vec![
                    GroupedResultValue::Int(9_007_199_254_740_993),
                    GroupedResultValue::Int(8),
                ],
                vec![
                    GroupedResultValue::Float(9_007_199_254_740_992.0),
                    GroupedResultValue::Int(9),
                ],
                vec![GroupedResultValue::Float(-3.2), GroupedResultValue::Int(10)],
                vec![GroupedResultValue::Float(-2.5), GroupedResultValue::Int(11)],
            ],
        };
        let order = |result: &GroupedQueryResult| {
            result
                .rows
                .iter()
                .map(|row| match row[1] {
                    GroupedResultValue::Int(id) => id,
                    _ => unreachable!(),
                })
                .collect::<Vec<_>>()
        };
        sort_grouped_result(&mut result, 0, true, &nodes);
        assert_eq!(order(&result), [1, 10, 5, 11, 4, 2, 0, 9, 8, 6, 7, 3]);
        sort_grouped_result(&mut result, 0, false, &nodes);
        assert_eq!(order(&result), [3, 7, 6, 8, 9, 0, 2, 4, 11, 5, 10, 1]);
    }

    #[test]
    fn grouped_header_menu_sorts_selected_column_in_both_directions() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        app.visual_query.query.grouped_result = Some(GroupedQueryResult {
            columns: vec![
                GroupedResultColumn::Aggregate(ResultAggregate::CountRows),
                GroupedResultColumn::Aggregate(ResultAggregate::CountRows),
            ],
            rows: vec![
                vec![GroupedResultValue::Int(1), GroupedResultValue::Int(10)],
                vec![GroupedResultValue::Int(2), GroupedResultValue::Int(2)],
            ],
        });
        let frame = |app: &mut RdfGlanceApp, events| {
            let mut rect = Rect::NOTHING;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 250.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        rect = ui.max_rect();
                        app.show_grouped_query_result(ui, &mut NodeAction::None);
                    });
                },
            );
            output.textures_delta.clear();
            let text: std::collections::HashMap<_, _> = output
                .shapes
                .into_iter()
                .filter_map(|shape| match shape.shape {
                    egui::Shape::Text(text) => {
                        Some((text.galley.job.text.clone(), text.visual_bounding_rect().center()))
                    }
                    _ => None,
                })
                .collect();
            (rect, text)
        };
        let click = |pos, button, pressed| egui::Event::PointerButton {
            pos,
            button,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let (rect, _) = frame(&mut app, vec![]);
        let header = rect.left_top() + Vec2::new(220.0, ROW_HIGHT / 2.0);
        for (label, expected) in [("Sort Asc", 2), ("Sort Desc", 10)] {
            frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(header),
                    click(header, egui::PointerButton::Secondary, true),
                ],
            );
            frame(&mut app, vec![click(header, egui::PointerButton::Secondary, false)]);
            let (_, menu) = frame(&mut app, vec![]);
            let button = menu[label];
            frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(button),
                    click(button, egui::PointerButton::Primary, true),
                ],
            );
            frame(&mut app, vec![click(button, egui::PointerButton::Primary, false)]);
            frame(&mut app, vec![]);
            assert!(matches!(
                app.visual_query.query.grouped_result.as_ref().unwrap().rows[0][1],
                GroupedResultValue::Int(value) if value == expected
            ));
        }
    }

    #[test]
    fn grouped_table_keeps_header_fixed_and_resizes_and_scrolls_independently() {
        let context = egui::Context::default();
        let mut app = RdfGlanceApp::new(None, Vec::new());
        app.visual_query.instance_view.pos = 34.0;
        app.visual_query.query.grouped_result = Some(GroupedQueryResult {
            columns: vec![GroupedResultColumn::Aggregate(ResultAggregate::CountRows)],
            rows: (0..100).map(|i| vec![GroupedResultValue::Int(i)]).collect(),
        });
        let frame = |app: &mut RdfGlanceApp, events| {
            let mut rect = Rect::NOTHING;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 160.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        rect = ui.max_rect();
                        app.show_grouped_query_result(ui, &mut NodeAction::None);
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
            (rect, text)
        };
        let click = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };

        let (rect, initial) = frame(&mut app, vec![]);
        assert!(initial.contains_key("0"));
        let separator = rect.left_top() + Vec2::new(210.0, ROW_HIGHT / 2.0);
        let end = separator + Vec2::new(40.0, 0.0);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(separator), click(separator, true)],
        );
        frame(&mut app, vec![egui::Event::PointerMoved(end)]);
        frame(&mut app, vec![click(end, false)]);
        assert_eq!(app.ui_state.visual_query.grouped_column_widths, [250.0]);

        let scrollbar_bottom = Pos2::new(rect.right() - 10.0, rect.bottom() - 2.0);
        frame(
            &mut app,
            vec![
                egui::Event::PointerMoved(scrollbar_bottom),
                click(scrollbar_bottom, true),
            ],
        );
        frame(&mut app, vec![click(scrollbar_bottom, false)]);
        let (_, scrolled) = frame(&mut app, vec![]);
        assert!(app.ui_state.visual_query.grouped_scroll_pos > 0.0);
        assert_eq!(app.visual_query.instance_view.pos, 34.0);
        assert_eq!(initial["Count rows"].top(), scrolled["Count rows"].top());
        assert!(!scrolled.contains_key("0"));
        assert!(scrolled.contains_key("99"));

        app.visual_query.query.grouped_result.as_mut().unwrap().rows.clear();
        let (_, empty) = frame(&mut app, vec![]);
        assert_eq!(app.ui_state.visual_query.grouped_scroll_pos, 0.0);
        assert!(empty.contains_key("Count rows"));
    }

    #[test]
    fn group_by_shortcut_uses_the_selected_table_occurrence_without_changing_joined_rows() {
        let mut query = VisualQuery::default();
        query.root_table = Some(TableQuery {
            id: TableQueryId(4),
            references: vec![QueryReference {
                table_query: TableQuery {
                    id: TableQueryId(7),
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        });
        query.tables_pro_row = 2;
        query.set_joined_rows(vec![1, 2], Vec::new());
        query.grouped_result = Some(GroupedQueryResult::default());

        assert!(group_query_column(&mut query, 1, ResultColumn::Iri));
        assert!(group_query_column(&mut query, 1, ResultColumn::Iri));
        assert_eq!(query.grouping.unwrap().group_by, [ResultColumn::Iri(TableQueryId(7))]);
        assert_eq!(query.instances, [1, 2]);
        assert!(query.grouped_result.is_none());
    }

    #[test]
    fn removing_an_aggregate_only_removes_its_having_filters() {
        let mut grouping = QueryAggregation::default();
        let iri = aggregate_for_column(&mut grouping, ResultColumn::Iri(TableQueryId(1)));
        let property = aggregate_for_column(
            &mut grouping,
            ResultColumn::Property {
                table: TableQueryId(1),
                predicate: 3,
            },
        );
        add_having(&mut grouping, iri);
        add_having(&mut grouping, property);
        grouping.having[1].value = "2024-01-01".into();

        remove_aggregate(&mut grouping, iri);

        assert_eq!(grouping.having.len(), 1);
        assert_eq!(grouping.having[0].aggregate_index, 0);
        assert_eq!(grouping.having[0].value, "2024-01-01");
    }
}
