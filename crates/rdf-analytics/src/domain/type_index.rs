use core::f64;
use std::{collections::HashMap, time::Instant};
use string_interner::Symbol;

use rdf_core::{IriIndex, LabelContext, Literal, NObject, NodeData};

use rayon::prelude::*;

pub const CHAR_WIDTH: f32 = 8.0;
pub const IRI_WIDTH: f32 = 300.0;
pub const REF_COUNT_WIDTH: f32 = 80.0;
const UNTYPED_TYPE_INDEX: IriIndex = 0;

pub(super) fn indexed_node_types(node: &NObject) -> &[IriIndex] {
    if node.types.is_empty() && node.has_subject {
        &[UNTYPED_TYPE_INDEX]
    } else {
        &node.types
    }
}

pub struct TypeInstanceIndex {
    pub nodes: usize,
    pub unique_predicates: usize,
    pub unique_types: usize,
    pub properties: usize,
    pub references: usize,
    pub blank_nodes: usize,
    pub max_instance_type_count: usize,
    pub min_instance_type_count: usize,
    pub unresolved_references: usize,
    pub types: HashMap<IriIndex, TypeData>,
    pub types_order: Vec<IriIndex>,
    pub predicates: Vec<IriIndex>,
    pub types_filtered: Vec<IriIndex>,
    pub types_filter: String,
    pub value_statistics: Option<ValueStatistics>,
}

pub struct ValueStatistics {
    pub count: usize,
    pub missing: usize,
    pub most_frequent_values: Vec<(u32, u32)>,
    pub num_statistic: Option<NumStatistics>,
}

pub struct NumStatistics {
    pub max: f64,
    pub count: f64,
    pub min: f64,
    pub avg: f64,
    pub sum: f64,
}

pub struct DataPropCharacteristics {
    pub count: u32,
    pub max_len: u32,
    pub max_cardinality: u32,
    pub min_cardinality: u32,
    pub value_types: ValueTypes,
}

pub use rdf_core::ValueTypes;

pub struct ReferenceCharacteristics {
    pub count: u32,
    pub max_cardinality: u32,
    pub min_cardinality: u32,
    pub types: Vec<IriIndex>,
}

impl ReferenceCharacteristics {
    fn merge(&mut self, other: ReferenceCharacteristics) {
        self.count += other.count;
        self.max_cardinality = self.max_cardinality.max(other.max_cardinality);
        self.min_cardinality = self.min_cardinality.min(other.min_cardinality);
        for type_index in other.types {
            if !self.types.contains(&type_index) {
                self.types.push(type_index)
            }
        }
    }
}

impl Default for ReferenceCharacteristics {
    fn default() -> Self {
        Self {
            count: 0,
            min_cardinality: u32::MAX,
            max_cardinality: 0,
            types: Vec::new(),
        }
    }
}

pub struct TypeData {
    pub instances: Vec<IriIndex>,
    pub properties: HashMap<IriIndex, DataPropCharacteristics>,
    pub references: HashMap<IriIndex, ReferenceCharacteristics>,
    pub rev_references: HashMap<IriIndex, ReferenceCharacteristics>,
}

impl Default for TypeInstanceIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl Default for DataPropCharacteristics {
    fn default() -> Self {
        Self {
            count: 0,
            max_len: 0,
            min_cardinality: u32::MAX,
            max_cardinality: 0,
            value_types: ValueTypes::empty(),
        }
    }
}

impl DataPropCharacteristics {
    pub fn merge(&mut self, other: Self) {
        self.count += other.count;

        self.max_len = self.max_len.max(other.max_len);

        self.max_cardinality = self.max_cardinality.max(other.max_cardinality);

        self.min_cardinality = self.min_cardinality.min(other.min_cardinality);

        self.value_types |= other.value_types;
    }
}

impl Default for NumStatistics {
    fn default() -> Self {
        Self {
            min: f64::NAN,
            max: f64::NAN,
            count: 0.0,
            avg: 0.0,
            sum: 0.0,
        }
    }
}

fn merge_reference_counts(
    references: &mut HashMap<IriIndex, ReferenceCharacteristics>,
    other: HashMap<IriIndex, ReferenceCharacteristics>,
) {
    for (prop, stat) in other {
        references.entry(prop).or_default().merge(stat);
    }
}

impl TypeData {
    pub fn new(_type_index: IriIndex) -> Self {
        Self {
            instances: Vec::new(),
            properties: HashMap::new(),
            references: HashMap::new(),
            rev_references: HashMap::new(),
        }
    }

    pub fn merge(&mut self, other: TypeData) {
        let self_instance_count = self.instances.len();
        let other_instance_count = other.instances.len();
        for (prop, stat) in &mut self.properties {
            if other_instance_count > 0 && !other.properties.contains_key(prop) {
                stat.min_cardinality = 0;
            }
        }
        for (prop, mut stat) in other.properties {
            if self_instance_count > 0 && !self.properties.contains_key(&prop) {
                stat.min_cardinality = 0;
            }
            self.properties.entry(prop).or_default().merge(stat);
        }
        self.instances.extend(other.instances);

        merge_reference_counts(&mut self.references, other.references);

        merge_reference_counts(&mut self.rev_references, other.rev_references);
    }
}


impl ValueStatistics {
    pub fn calculate_value_statistics<'a, I>(
        predicate: u32,
        value_type: ValueTypes,
        node_data: &NodeData,
        iter: I,
    ) -> ValueStatistics
    where
        I: IntoIterator<Item = &'a IriIndex>,
    {
        let mut count = 0;
        let mut missing = 0;
        let mut freq: HashMap<u32, u32> = HashMap::new();
        let mut num_statistics: Option<NumStatistics> =
            if value_type.intersects(ValueTypes::DOUBLE | ValueTypes::INTEGER) {
                Some(NumStatistics::default())
            } else {
                None
            };
        // TODO can be optimized by rayon
        for instance_index in iter {
            if let Some((_iri, nobject)) = node_data.get_node_by_index(*instance_index) {
                let mut found = false;
                for (property_index, value) in &nobject.properties {
                    if *property_index == predicate {
                        count += 1;
                        found = true;
                        match value {
                            Literal::StringShort(s) => {
                                *freq.entry(*s).or_insert(0) += 1;
                            }
                            Literal::LangShortString(_lang_index, s) => {
                                *freq.entry(*s).or_insert(0) += 1;
                            }
                            _ => {}
                        }
                        if let Some(num_statistics) = num_statistics.as_mut() {
                            let literal_value_type = value.value_type(&node_data.indexers);
                            if literal_value_type.intersects(ValueTypes::DOUBLE | ValueTypes::INTEGER) {
                                let double_value = value.as_str_ref(&node_data.indexers).parse::<f64>().unwrap_or(0.0);
                                if num_statistics.min.is_nan() || double_value < num_statistics.min {
                                    num_statistics.min = double_value;
                                }
                                if num_statistics.max.is_nan() || double_value > num_statistics.max {
                                    num_statistics.max = double_value;
                                }
                                num_statistics.count += 1.0;
                                num_statistics.avg += (double_value - num_statistics.avg) / num_statistics.count;
                                num_statistics.sum += double_value;
                            }
                        }
                    }
                }
                if !found {
                    missing += 1;
                }
            }
        }
        let mut freq_vec: Vec<(u32, u32)> = freq.into_iter().collect();
        freq_vec.par_sort_unstable_by(|a, b| b.1.cmp(&a.1));
        let most_frequent_values = freq_vec.into_iter().take(10).collect();
        ValueStatistics {
            count,
            missing,
            most_frequent_values,
            num_statistic: num_statistics,
        }
    }
}

fn count_type_references(
    type_references: &mut HashMap<IriIndex, ReferenceCharacteristics>,
    references: &Vec<(IriIndex, IriIndex)>,
    node_data: &NodeData,
) {
    let mut ref_counts: Vec<(IriIndex, u32, Vec<IriIndex>)> = Vec::new();
    for (predicate_index, ref_index) in references {
        let ref_node = node_data.get_node_by_index(*ref_index);
        if let Some((_str, ref_node)) = ref_node {
            let ref_types = indexed_node_types(ref_node);
            let mut found = false;
            for (predicate_count_index, predicate_count, types) in ref_counts.iter_mut() {
                if *predicate_count_index == *predicate_index {
                    *predicate_count += 1;
                    found = true;
                    for type_index in ref_types {
                        if !types.contains(type_index) {
                            types.push(*type_index);
                        }
                    }
                    break;
                }
            }
            if !found {
                ref_counts.push((*predicate_index, 1, ref_types.to_vec()));
            }
        }
    }
    // Search unknown references (set count to 0)
    for predicate_index in type_references.keys() {
        if !ref_counts.iter().any(|(index, _, _)| *index == *predicate_index) {
            ref_counts.push((*predicate_index, 0, vec![]));
        }
    }
    for (predicate_index, count, types) in ref_counts {
        let reference_characteristics = type_references.get_mut(&predicate_index);
        if let Some(reference_characteristics) = reference_characteristics {
            reference_characteristics.count += count;
            reference_characteristics.max_cardinality = reference_characteristics.max_cardinality.max(count);
            reference_characteristics.min_cardinality = reference_characteristics.min_cardinality.min(count);
            for type_index in types.iter() {
                if !reference_characteristics.types.contains(type_index) {
                    reference_characteristics.types.push(*type_index)
                }
            }
        } else {
            type_references.insert(
                predicate_index,
                ReferenceCharacteristics {
                    count,
                    min_cardinality: count,
                    max_cardinality: count,
                    types,
                },
            );
        }
    }
}

#[derive(Clone)]
pub struct ColumnDesc {
    pub predicate_index: IriIndex,
    pub width: f32,
    pub visible: bool,
}

struct TypesWorkload {
    pub nodes: usize,
    pub properties: usize,
    pub references: usize,
    pub blank_nodes: usize,
    pub unresolved_references: usize,
    pub types: HashMap<IriIndex, TypeData>,
}

impl TypesWorkload {
    fn new() -> Self {
        Self {
            nodes: 0,
            properties: 0,
            references: 0,
            blank_nodes: 0,
            unresolved_references: 0,
            types: HashMap::new(),
        }
    }
    fn process_node(&mut self, node_index: usize, node: &NObject, node_data: &NodeData) {
        if node.has_subject {
            self.nodes += 1;
        } else {
            self.unresolved_references += 1;
        }
        if node.is_blank_node {
            self.blank_nodes += 1;
        }
        for type_index in indexed_node_types(node) {
            let type_data = self
                .types
                .entry(*type_index)
                .or_insert_with(|| TypeData::new(*type_index));
            let previous_instance_count = type_data.instances.len();
            type_data.instances.push(node_index as IriIndex);
            for (property_index, property_stat) in type_data.properties.iter_mut() {
                let mut property_card = 0;
                for (predicate_index, value) in &node.properties {
                    if *property_index == *predicate_index {
                        property_stat.count += 1;
                        property_stat.value_types |= value.value_type(&node_data.indexers);
                        property_card += 1;
                        property_stat.max_len = property_stat
                            .max_len
                            .max(value.as_str_ref(&node_data.indexers).len() as u32);
                    }
                }
                property_stat.max_cardinality = property_stat.max_cardinality.max(property_card);
                property_stat.min_cardinality = property_stat.min_cardinality.min(property_card);
            }
            let mut unknown_properties = vec![];
            for (predicate_index, _value) in &node.properties {
                if !type_data.properties.contains_key(predicate_index) {
                    unknown_properties.push(*predicate_index);
                }
            }
            for predicate_index in unknown_properties {
                let mut property_card = 0;
                let mut property_stat = DataPropCharacteristics::default();
                for (property_index, value) in &node.properties {
                    if *property_index == predicate_index {
                        property_stat.count += 1;
                        property_card += 1;
                        property_stat.max_len = property_stat
                            .max_len
                            .max(value.as_str_ref(&node_data.indexers).len() as u32);
                    }
                }
                property_stat.max_cardinality = property_card;
                property_stat.min_cardinality = if previous_instance_count > 0 { 0 } else { property_card };
                type_data.properties.insert(predicate_index, property_stat);
            }
            count_type_references(&mut type_data.references, &node.references, node_data);
            count_type_references(&mut type_data.rev_references, &node.reverse_references, node_data);
        }
        self.references += node.references.len();
        self.properties += node.properties.len();
    }

    fn merge(&mut self, other: TypesWorkload) {
        self.nodes += other.nodes;
        self.properties += other.properties;
        self.blank_nodes += other.blank_nodes;
        self.references += other.references;
        self.unresolved_references += other.unresolved_references;
        for (type_index, other_type) in other.types {
            self.types
                .entry(type_index)
                .or_insert_with(|| TypeData::new(type_index))
                .merge(other_type);
        }
    }
}

impl TypeInstanceIndex {
    pub fn new() -> Self {
        Self {
            nodes: 0,
            unique_predicates: 0,
            unique_types: 0,
            properties: 0,
            references: 0,
            blank_nodes: 0,
            unresolved_references: 0,
            max_instance_type_count: 0,
            min_instance_type_count: 0,
            types: HashMap::new(),
            types_order: Vec::new(),
            types_filtered: Vec::new(),
            types_filter: String::new(),
            value_statistics: None,
            predicates: Vec::new(),
        }
    }

    pub fn clean(&mut self) {
        self.nodes = 0;
        self.unique_predicates = 0;
        self.unique_types = 0;
        self.properties = 0;
        self.references = 0;
        self.blank_nodes = 0;
        self.unresolved_references = 0;
        self.max_instance_type_count = 0;
        self.min_instance_type_count = 0;
        self.types.clear();
        self.types_order.clear();
        self.predicates.clear();
    }

    pub fn update(&mut self, node_data: &NodeData) {
        self.clean();
        #[cfg(not(target_arch = "wasm32"))]
        let start = Instant::now();
        let node_len = node_data.len();

        let types_work_load = node_data
            .node_cache
            .cache
            .par_iter()
            .enumerate()
            .fold(
                TypesWorkload::new,
                |mut stats, (node_index, (_str, node))| {
                    stats.process_node(node_index, node, node_data);
                    stats
                },
            )
            .reduce(
                TypesWorkload::new,
                |mut left, right| {
                    left.merge(right);
                    left
                },
            );

        self.nodes = types_work_load.nodes;
        self.properties = types_work_load.properties;
        self.references = types_work_load.references;
        self.unresolved_references = types_work_load.unresolved_references;
        self.blank_nodes = types_work_load.blank_nodes;
        self.types = types_work_load.types;

        self.unique_predicates = node_data.unique_predicates();
        self.unique_types = node_data.unique_types();
        for (pred_index, _iri) in node_data.indexers.predicate_indexer.map.iter() {
            let pred_index = pred_index.to_usize() as IriIndex;
            self.predicates.push(pred_index);
        }
        for (type_index, type_data) in self.types.iter_mut() {
            self.types_order.push(*type_index);
            if self.min_instance_type_count == 0 && self.max_instance_type_count == 0 {
                self.min_instance_type_count = type_data.instances.len();
                self.max_instance_type_count = type_data.instances.len();
            } else {
                self.min_instance_type_count = self.min_instance_type_count.min(type_data.instances.len());
                self.max_instance_type_count = self.max_instance_type_count.max(type_data.instances.len());
            }
        }
        self.types_order.sort_by(|a, b| {
            let a_data = self.types.get(a).unwrap();
            let b_data = self.types.get(b).unwrap();
            b_data.instances.len().cmp(&a_data.instances.len())
        });
        self.types_filter.clear();
        self.types_filtered = self.types_order.clone();
        #[cfg(not(target_arch = "wasm32"))]
        {
            let duration = start.elapsed();
            tracing::info!("Time taken to index {} nodes: {:?}", node_len, duration);
            tracing::info!("Nodes per second: {}", node_len as f64 / duration.as_secs_f64());
        }
    }

    pub fn apply_filter(&mut self, node_data: &NodeData, label_context: &LabelContext) {
        if self.types_filter.is_empty() {
            self.types_filtered = self.types_order.clone();
        } else {
            let filter = self.types_filter.to_lowercase();
            self.types_filtered = self
                .types_order
                .par_iter()
                .filter(|type_index| {
                    let label = node_data.type_display(**type_index, label_context, &node_data.indexers);
                    label.as_str().to_lowercase().contains(&filter)
                })
                .cloned()
                .collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_node(has_property: bool) -> NObject {
        NObject {
            types: vec![1],
            properties: if has_property {
                vec![(2, Literal::NoValue())]
            } else {
                Vec::new()
            },
            references: Vec::new(),
            reverse_references: Vec::new(),
            has_subject: true,
            is_blank_node: false,
        }
    }

    #[test]
    fn property_min_cardinality_includes_instances_without_property() {
        let node_data = NodeData::new();
        let mut workload = TypesWorkload::new();
        workload.process_node(0, &test_node(false), &node_data);
        workload.process_node(1, &test_node(true), &node_data);
        assert_eq!(workload.types[&1].properties[&2].min_cardinality, 0);

        let mut with_property = TypesWorkload::new();
        with_property.process_node(0, &test_node(true), &node_data);
        let mut without_property = TypesWorkload::new();
        without_property.process_node(1, &test_node(false), &node_data);
        with_property.merge(without_property);
        assert_eq!(with_property.types[&1].properties[&2].min_cardinality, 0);
    }
}
