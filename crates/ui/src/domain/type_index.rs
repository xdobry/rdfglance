use egui::Pos2;
use ordered_float::OrderedFloat;
use rdf_analytics::domain::type_index::{TypeData, TypeInstanceIndex, ValueStatistics};
use rdf_core::{LangIndex, ValueTypes};
use std::collections::HashMap;
use rayon::prelude::*;


use crate::{IriIndex, domain::NodeData, ui::table_view::CHAR_WIDTH, uistate::ref_selection::RefSelection};

pub const IRI_WIDTH: f32 = 300.0;
pub const REF_COUNT_WIDTH: f32 = 80.0;
const DEFAULT_COLUMN_WIDTH: f32 = 220.0;

pub struct TypeInstanceIndexView {
    pub type_instance_index: TypeInstanceIndex,
    pub selected_type: Option<IriIndex>,
    pub type_cell_action: TypeCellAction,
    pub instance_views: HashMap<IriIndex, InstanceView>,
}

impl Default for TypeInstanceIndexView {
    fn default() -> Self {
        Self {
            type_instance_index: TypeInstanceIndex::default(),
            type_cell_action: TypeCellAction::None,
            instance_views: HashMap::new(),
            selected_type: None,
        }
    }
}

impl TypeInstanceIndexView {
    pub fn update(&mut self, node_data: &NodeData) {
        self.type_instance_index.update(node_data);
        if self.type_instance_index.types_order.is_empty() {
            self.selected_type = None;
        } else {
            self.selected_type = Some(self.type_instance_index.types_order[0]);
        }
        for (type_index, type_data) in &self.type_instance_index.types {
            let mut instance_view = InstanceView::default();
            for (predicate_index, data_characteristics) in type_data.properties.iter() {
                if instance_view.get_column(*predicate_index).is_none() {
                    let predicate_str = node_data.get_predicate(*predicate_index);
                    let column_desc = ColumnDesc {
                        predicate_index: *predicate_index,
                        width: (((data_characteristics.max_len + 1).max(3) as f32) * CHAR_WIDTH)
                            .min(DEFAULT_COLUMN_WIDTH),
                        visible: true,
                    };
                    if let Some(predicate_str) = predicate_str
                        && predicate_str.contains("label") {
                            instance_view.display_properties.insert(0, column_desc);
                            continue;
                        }
                    instance_view.display_properties.push(column_desc);
                }
            }
            if !type_data.instances.is_empty() {
                instance_view.selected_idx = Some((type_data.instances[0], 0));
            }
            instance_view.filtered_instances = type_data.instances.clone();
            self.instance_views.insert(*type_index, instance_view);
        }
    }
    pub fn clean(&mut self) {
        self.type_instance_index.clean();
        self.instance_views.clear();
    }
}

pub enum TypeCellAction {
    None,
    ShowRefTypes(Pos2, IriIndex),
    ShowValueStatistics(Pos2),
}

impl TypeCellAction {
    pub fn pos(&self) -> Pos2 {
        match self {
            TypeCellAction::ShowRefTypes(pos, _) => *pos,
            TypeCellAction::ShowValueStatistics(pos) => *pos,
            TypeCellAction::None => Pos2::new(0.0, 0.0),
        }
    }
}

pub struct InstanceView {
    // Used for Y ScrollBar
    pub filtered_instances: Vec<IriIndex>,
    pub pos: f32,
    pub drag_pos: Option<f32>,
    pub display_properties: Vec<ColumnDesc>,
    pub instance_filter: String,
    pub instance_filter_case_sensitive: bool,
    pub context_menu: TableContextMenu,
    pub column_pos: u32,
    pub column_resize: InstanceColumnResize,
    pub iri_width: f32,
    pub ref_count_width: f32,
    pub selected_idx: Option<(IriIndex, usize)>,
    pub ref_selection: RefSelection,
}

pub enum InstanceColumnResize {
    None,
    Predicate(Pos2, IriIndex),
    Iri(Pos2),
    Refs(Pos2),
    QueryPredicate(Pos2, IriIndex, usize), //  usize is query table row index
    QueryIri(Pos2, crate::domain::visual_query::TableQueryId),
    QueryAggregation(Pos2, usize), // usize is aggregation index global
}

pub enum TableContextMenu {
    None,
    ColumnMenu(Pos2, IriIndex),
    CellMenu(Pos2, IriIndex, IriIndex),
    RefMenu(Pos2, IriIndex),
    IriColumnMenu(Pos2),
    RefColumnMenu(Pos2),
    QueryColumnMenu(Pos2, IriIndex, usize),
    QueryIriColumnMenu(Pos2, usize),
    AggregationColumnMenu(Pos2, usize), // usize is aggregation index global
}

impl Default for InstanceView {
    fn default() -> Self {
        Self {
            pos: 0.0,
            drag_pos: None,
            column_pos: 0,
            display_properties: vec![],
            instance_filter: String::new(),
            instance_filter_case_sensitive: false,
            context_menu: TableContextMenu::None,
            column_resize: InstanceColumnResize::None,
            iri_width: IRI_WIDTH,
            ref_count_width: REF_COUNT_WIDTH,
            selected_idx: None,
            ref_selection: RefSelection::None,
            filtered_instances: Vec::new(),
        }
    }
}

impl InstanceView {
    pub fn get_column(&self, predicate_index: IriIndex) -> Option<&ColumnDesc> {
        self.display_properties
            .iter()
            .find(|column_desc| column_desc.predicate_index == predicate_index)
    }
    pub fn visible_columns(&self) -> u32 {
        let mut count = 0;
        for column_desc in &self.display_properties {
            if column_desc.visible {
                count += 1;
            }
        }
        count
    }
    pub fn sort_instances(
        &mut self,
        type_data: &TypeData,
        predicate_to_sort: IriIndex,
        is_asc: bool,
        node_data: &NodeData,
        language_index: LangIndex,
    ) {
        let mut instances = std::mem::take(&mut self.filtered_instances);
        self.sort_instance_list(type_data, &mut instances, predicate_to_sort, is_asc, node_data, language_index);
        self.filtered_instances = instances;
    }

    pub fn sort_instance_list(
        &self,
        type_data: &TypeData,
        instances: &mut Vec<IriIndex>,
        predicate_to_sort: IriIndex,
        is_asc: bool,
        node_data: &NodeData,
        language_index: LangIndex,
    ) {
        let prop_desc = type_data.properties.get(&predicate_to_sort);
        if let Some(prop_desc) = prop_desc {
            if prop_desc.value_types == ValueTypes::INTEGER {
                let row_pred: Vec<(usize, i64)> = instances
                    .iter()
                    .enumerate()
                    .map(|(row_id, instance_idx)| {
                        if let Some((_, nobject)) = node_data.get_node_by_index(*instance_idx) {
                            if let Some(literal) = nobject.get_property(predicate_to_sort, language_index) {
                                (
                                    row_id,
                                    literal.as_str_ref(&node_data.indexers).parse::<i64>().unwrap_or(0),
                                )
                            } else {
                                (row_id, 0)
                            }
                        } else {
                            (row_id, 0)
                        }
                    })
                    .collect();
                sort_from_pairs(instances, row_pred, is_asc);
                return;
            } else if prop_desc.value_types == ValueTypes::DOUBLE {
                let row_pred: Vec<(usize, OrderedFloat<f64>)> = instances
                    .iter()
                    .enumerate()
                    .map(|(row_id, instance_idx)| {
                        if let Some((_, nobject)) = node_data.get_node_by_index(*instance_idx) {
                            if let Some(literal) = nobject.get_property(predicate_to_sort, language_index) {
                                (
                                    row_id,
                                    OrderedFloat(literal.as_str_ref(&node_data.indexers).parse::<f64>().unwrap_or(0.0)),
                                )
                            } else {
                                (row_id, OrderedFloat(0.0))
                            }
                        } else {
                            (row_id, OrderedFloat(0.0))
                        }
                    })
                    .collect();
                sort_from_pairs(instances, row_pred, is_asc);
                return;
            }
        }
        let asc_greater = if is_asc {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Less
        };
        let asc_less = if is_asc {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        };
        instances.par_sort_by(|a, b| {
            let node_a = node_data.get_node_by_index(*a);
            let node_b = node_data.get_node_by_index(*b);
            if let Some((_, node_a)) = node_a {
                if let Some((_, node_b)) = node_b {
                    let a_value = &node_a.get_property(predicate_to_sort, language_index);
                    let b_value = &node_b.get_property(predicate_to_sort, language_index);
                    if let Some(a_value) = a_value {
                        if let Some(b_value) = b_value {
                            let a_value = a_value.as_str_ref(&node_data.indexers);
                            let b_value = b_value.as_str_ref(&node_data.indexers);
                            if is_asc {
                                a_value.cmp(b_value)
                            } else {
                                b_value.cmp(a_value)
                            }
                        } else {
                            std::cmp::Ordering::Less
                        }
                    } else if let Some(_b_value) = b_value {
                        std::cmp::Ordering::Greater
                    } else {
                        std::cmp::Ordering::Equal
                    }
                } else {
                    asc_less
                }
            } else {
                asc_greater
            }
        });
    
    }

    pub fn calculate_value_statistics(&self, type_data: &TypeData, predicate: IriIndex, node_data: &NodeData) -> ValueStatistics {
        let value_type = type_data
            .properties
            .get(&predicate)
            .map_or(ValueTypes::empty(), |d| d.value_types);
        ValueStatistics::calculate_value_statistics(predicate, value_type, node_data, &self.filtered_instances)
    }
}

fn sort_from_pairs<T: Ord + Send>(instances: &mut Vec<IriIndex>, mut pairs: Vec<(usize, T)>, is_asc: bool) {
    // we use stable version because use can apply several sorts on different columns
    pairs.par_sort_by(|a, b| if is_asc { a.1.cmp(&b.1) } else { b.1.cmp(&a.1) });
    let mut invert_perm = vec![0; pairs.len()];
    for (idx, row) in pairs.iter().enumerate() {
        invert_perm[row.0] = idx;
    }
    for i in 0..invert_perm.len() {
        let current = i;
        // While the element is not in the correct place
        while invert_perm[current] != current {
            let next = invert_perm[current];
            instances.swap(current, next);
            invert_perm.swap(current, next);
        }
    }
}


#[derive(Clone)]
pub struct ColumnDesc {
    pub predicate_index: IriIndex,
    pub width: f32,
    pub visible: bool,
}
