use rdf_analytics::domain::type_index::{ReferenceCharacteristics, TypeInstanceIndex};
use rdf_glance::domain::visual_query::{AggregationType, FilterType};
use rdf_glance::{
    IriIndex,
    domain::{RdfData, graph_model::short_iri, graph_styles::GVisualizationStyle},
};
use serde::{Deserialize, Serialize};

use rmcp::schemars::JsonSchema;

use crate::mcp::{DegreeFilter, InstanceSort};

pub const DATASET_PROFILE_RESOURCE_URI: &str = "dataset://current/profile";

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct DatasetSummary {
    pub nodes: usize,
    pub unique_predicates: usize,
    pub unique_types: usize,
    pub properties: usize,
    pub references: usize,
    pub suggestions: Vec<String>,
}

impl From<DatasetProfile> for DatasetSummary {
    fn from(profile: DatasetProfile) -> Self {
        Self {
            nodes: profile.nodes,
            unique_predicates: profile.unique_predicates,
            unique_types: profile.unique_types,
            properties: profile.properties,
            references: profile.references,
            suggestions: vec!["use tool get_dataset_profile to get dataset derived schema information".to_string()],
        }
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct DatasetProfile {
    pub nodes: usize,
    pub unique_predicates: usize,
    pub unique_types: usize,
    pub properties: usize,
    pub references: usize,
    pub blank_nodes: usize,
    pub unresolved_references: usize,
    pub min_instance_type_count: usize,
    pub max_instance_type_count: usize,
    pub predicates: Vec<PredicateProfile>,
    pub types: Vec<TypeProfile>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PredicateProfile {
    pub iri: String,
    pub label: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct TypeProfile {
    pub iri: String,
    pub label: String,
    pub label_property: Option<String>,
    pub instance_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub properties: Option<Vec<PropertyProfile>>,
    pub references: Vec<ReferenceProfile>,
    pub reverse_references: Vec<ReferenceProfile>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PropertyProfile {
    pub iri: String,
    pub label: String,
    pub count: u32,
    pub max_length: u32,
    pub min_cardinality: u32,
    pub max_cardinality: u32,
    pub value_types: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct ReferenceProfile {
    pub iri: String,
    pub label: String,
    pub count: u32,
    pub min_cardinality: u32,
    pub max_cardinality: u32,
    pub reference_types: Vec<String>,
}

pub fn dataset_profile_from_index(
    rdf_data: &RdfData,
    type_index: &TypeInstanceIndex,
    visualization_style: &GVisualizationStyle,
) -> DatasetProfile {
    let node_data = &rdf_data.node_data;
    let mut predicates: Vec<PredicateProfile> = type_index
        .predicates
        .iter()
        .filter_map(|predicate_index| {
            let iri = node_data.get_predicate(*predicate_index)?;
            Some(PredicateProfile {
                iri: iri.to_string(),
                label: short_iri(iri).to_string(),
            })
        })
        .collect();
    predicates.sort_by(|a, b| a.iri.cmp(&b.iri));

    let mut types: Vec<TypeProfile> = type_index
        .types
        .iter()
        .filter_map(|(type_index, type_data)| {
            let iri = node_data.get_type(*type_index)?;
            let mut properties: Vec<PropertyProfile> = type_data
                .properties
                .iter()
                .filter_map(|(predicate_index, characteristics)| {
                    let iri = node_data.get_predicate(*predicate_index)?;
                    Some(PropertyProfile {
                        iri: iri.to_string(),
                        label: short_iri(iri).to_string(),
                        count: characteristics.count,
                        max_length: characteristics.max_len,
                        min_cardinality: characteristics.min_cardinality,
                        max_cardinality: characteristics.max_cardinality,
                        value_types: value_type_names(characteristics.value_types),
                    })
                })
                .collect();
            properties.sort_by(|a, b| a.iri.cmp(&b.iri));

            Some(TypeProfile {
                iri: iri.to_string(),
                label: short_iri(iri).to_string(),
                label_property: visualization_style
                    .node_styles
                    .get(type_index)
                    .and_then(|style| node_data.get_predicate(style.label_index))
                    .map(str::to_string),
                instance_count: type_data.instances.len(),
                properties: Some(properties),
                references: reference_profiles(node_data, &type_data.references),
                reverse_references: reference_profiles(node_data, &type_data.rev_references),
            })
        })
        .collect();
    types.sort_by(|a, b| a.iri.cmp(&b.iri));

    DatasetProfile {
        nodes: type_index.nodes,
        unique_predicates: type_index.unique_predicates,
        unique_types: type_index.unique_types,
        properties: type_index.properties,
        references: type_index.references,
        blank_nodes: type_index.blank_nodes,
        unresolved_references: type_index.unresolved_references,
        min_instance_type_count: type_index.min_instance_type_count,
        max_instance_type_count: type_index.max_instance_type_count,
        predicates,
        types,
    }
}

fn reference_profiles(
    node_data: &rdf_glance::domain::NodeData,
    references: &std::collections::HashMap<IriIndex, ReferenceCharacteristics>,
) -> Vec<ReferenceProfile> {
    let mut profiles: Vec<ReferenceProfile> = references
        .iter()
        .filter_map(|(predicate_index, characteristics)| {
            let iri = node_data.get_predicate(*predicate_index)?;
            let reference_types = characteristics
                .types
                .iter()
                .filter_map(|type_index| node_data.get_type(*type_index).map(|iri| iri.to_string()))
                .collect();
            Some(ReferenceProfile {
                iri: iri.to_string(),
                label: short_iri(iri).to_string(),
                count: characteristics.count,
                min_cardinality: characteristics.min_cardinality,
                max_cardinality: characteristics.max_cardinality,
                reference_types,
            })
        })
        .collect();
    profiles.sort_by(|a, b| a.iri.cmp(&b.iri));
    profiles
}

pub(crate) fn value_type_names(value_types: rdf_glance::domain::ValueTypes) -> Vec<String> {
    let mut names = Vec::new();
    for (flag, name) in [
        (rdf_glance::domain::ValueTypes::STRING, "string"),
        (rdf_glance::domain::ValueTypes::SHORT_STRING, "short_string"),
        (rdf_glance::domain::ValueTypes::LANG_STRING, "lang_string"),
        (rdf_glance::domain::ValueTypes::INTEGER, "integer"),
        (rdf_glance::domain::ValueTypes::DOUBLE, "double"),
        (rdf_glance::domain::ValueTypes::XML, "xml"),
        (rdf_glance::domain::ValueTypes::JSON, "json"),
        (rdf_glance::domain::ValueTypes::DATE_TIME, "date_time"),
        (rdf_glance::domain::ValueTypes::DATE, "date"),
        (rdf_glance::domain::ValueTypes::TIME, "time"),
        (rdf_glance::domain::ValueTypes::DURATION, "duration"),
        (rdf_glance::domain::ValueTypes::BOOLEAN, "boolean"),
        (rdf_glance::domain::ValueTypes::UNKNOWN, "unknown"),
    ] {
        if value_types.contains(flag) {
            names.push(name.to_string());
        }
    }
    names
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct InstanceQueryResult {
    pub count: usize,
    pub columns: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct InstanceQueryRangeResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TypeInstanceInfo {
    #[schemars(description = "Stored IRI of the selected type.")]
    pub type_iri: String,
    #[schemars(description = "Number of rows after the current table filter.")]
    pub row_count: usize,
    #[schemars(description = "Number of instances of this type before table filtering.")]
    pub total_row_count: usize,
    #[schemars(description = "IRI of the selected row, or null if no row is selected in the filtered table.")]
    pub selected_node: Option<String>,
    #[schemars(
        description = "Enabled columns in table order, including fixed iri and out/in columns, even when horizontally scrolled out of view."
    )]
    pub columns: Vec<TypeInstanceColumn>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TypeInstanceColumn {
    #[schemars(
        description = "Fixed column name or short local name of the property IRI, not necessarily its displayed label."
    )]
    pub name: String,
    #[schemars(description = "Stored property IRI, or null for a fixed column.")]
    pub predicate: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct TypeInstancesValueStatistics {
    pub count: usize,
    pub missing: usize,
    pub most_frequent_values: Vec<ValueFrequency>,
    pub num_statistic: Option<NumericValueStatistics>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct ValueFrequency {
    pub value: String,
    pub count: u32,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct NumericValueStatistics {
    pub max: f64,
    pub count: f64,
    pub min: f64,
    pub avg: f64,
    pub sum: f64,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct NodeInfo {
    pub iri: String,
    pub types: Vec<String>,
    pub properties: Vec<NodePropertyInfo>,
    pub references: Vec<NodeReferenceInfo>,
    pub reverse_references: Vec<NodeReferenceInfo>,
    pub is_blank_node: bool,
    pub has_subject: bool,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct NodePropertyInfo {
    pub predicate: String,
    pub value: String,
    pub datatype: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct NodeReferenceInfo {
    pub predicate: String,
    pub node_iri: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchResultKind {
    Literal,
    TypeIri,
    PredicateIri,
    InstanceIri,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct SearchNodeResult {
    pub kind: SearchResultKind,
    pub iri: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub types: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub type_labels: Option<Vec<PredicateProfile>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub property: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub property_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct Filter {
    #[serde(alias = "atrribute")]
    pub attribute: String,
    #[schemars(
        description = "Filter value; ValueCountGraterThen matches strictly more property literal values than this nonnegative integer threshold encoded as a string. Invalid thresholds match nothing."
    )]
    pub value: String,
    pub operator: FilterType,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct VisualQuerySpec {
    pub type_iri: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(
        description = "Optional list of prefixed instance IRIs; matches any listed node. An empty list matches nothing."
    )]
    pub instance_iris: Option<Vec<String>>,
    #[serde(default)]
    pub visible_predicates: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Show the instance IRI column. Defaults to true for types without data properties.")]
    pub show_iri: Option<bool>,
    #[serde(default)]
    #[schemars(
        description = "Ordered sort keys: [property IRI or @id, is_ascending] pairs or kind-tagged property/degree objects; @id sorts by instance IRI. First key has highest priority."
    )]
    pub sorting: Vec<VisualQuerySort>,
    #[serde(default)]
    pub predicate_filters: Vec<VisualQueryFilter>,
    #[serde(default)]
    #[schemars(
        description = "AND-combined reference degree filters for this query node, counting references in the entire dataset."
    )]
    pub degree_filters: Vec<DegreeFilter>,
    #[serde(default)]
    pub references: Vec<VisualQueryReference>,
    #[serde(default)]
    pub aggregations: Vec<VisualQueryAggregation>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
pub enum VisualQuerySort {
    Column((String, bool)),
    Key(InstanceSort),
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, JsonSchema)]
pub struct VisualQueryFilter {
    pub predicate_iri: String,
    pub filter_type: FilterType,
    #[schemars(
        description = "Filter value; ValueCountGraterThen matches strictly more property literal values than this nonnegative integer threshold encoded as a string. Invalid thresholds match nothing."
    )]
    pub filter_value: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, JsonSchema)]
pub struct VisualQueryReference {
    pub predicate: String,
    pub table_query: Box<VisualQuerySpec>,
    #[serde(default = "default_outgoing")]
    pub is_outgoing: bool,
    #[serde(default)]
    #[schemars(description = "Keep the parent only when no related node matches the entire nested query.")]
    pub not_exists: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, JsonSchema)]
pub struct VisualQueryAggregation {
    pub predicate_iri: String,
    pub aggregation_type: AggregationType,
}

fn default_outgoing() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, JsonSchema)]
pub struct VisualQueryColumn {
    #[schemars(description = "Property IRI, or @id for the instance IRI column.")]
    pub predicate: String,
    #[serde(rename = "type")]
    pub type_iri: String,
    #[serde(default)]
    pub aggregation: Option<AggregationType>,
    pub table_idx: usize,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct VisualQueryRunParams {
    pub query: VisualQuerySpec,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct VisualQueryRangeParams {
    pub from: usize,
    pub to: usize,
    #[serde(default)]
    pub columns: Option<Vec<VisualQueryColumn>>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct VisualQueryInfo {
    pub row_count: usize,
    pub columns: Vec<VisualQueryColumn>,
    pub query: VisualQuerySpec,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct VisualQueryRunResult {
    pub row_count: usize,
    pub columns: Vec<VisualQueryColumn>,
}

#[derive(Debug, Serialize, Deserialize, JsonSchema)]
pub struct VisualQueryRangeResult {
    pub columns: Vec<VisualQueryColumn>,
    pub rows: Vec<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filter_operator_is_a_json_enum_string() {
        let filter = Filter {
            attribute: "name".to_string(),
            value: "Alice".to_string(),
            operator: FilterType::Equals,
        };

        let json = serde_json::to_value(&filter).expect("filter should serialize");
        assert_eq!(json["operator"], "Equals");

        let deserialized: Filter = serde_json::from_value(json).expect("filter should deserialize");
        assert_eq!(deserialized.operator, FilterType::Equals);
    }

    #[test]
    fn filter_operator_schema_lists_string_variants() {
        let schema =
            serde_json::to_value(schemars::schema_for!(FilterType)).expect("filter operator schema should serialize");

        assert_eq!(schema["type"], "string");
        assert_eq!(
            schema["enum"],
            serde_json::json!([
                "Contains",
                "Equals",
                "EqualsNoCase",
                "StartsWith",
                "EndsWith",
                "GraterThan",
                "LessThan",
                "Exists",
                "NotExists",
                "ValueCountGraterThen"
            ])
        );
    }

    #[test]
    fn value_count_filter_deserializes_for_instance_and_visual_query_filters() {
        let filter: Filter = serde_json::from_value(serde_json::json!({
            "attribute": "rdfs:label", "operator": "ValueCountGraterThen", "value": "1"
        }))
        .unwrap();
        let query_filter: VisualQueryFilter = serde_json::from_value(serde_json::json!({
            "predicate_iri": "rdfs:label", "filter_type": "ValueCountGraterThen", "filter_value": "1"
        }))
        .unwrap();
        assert_eq!(filter.operator, FilterType::ValueCountGraterThen);
        assert_eq!(query_filter.filter_type, FilterType::ValueCountGraterThen);
        assert_eq!(
            serde_json::to_value(query_filter).unwrap()["filter_type"],
            "ValueCountGraterThen"
        );
    }

    #[test]
    fn visual_query_parameters_deserialize_prefixed_table_query_shape() {
        let parameters: VisualQueryRunParams = serde_json::from_value(serde_json::json!({
            "query": {
                "type_iri": "dbo:ProgrammingLanguage",
                "visible_predicates": ["rdfs:label"],
                "sorting": [["rdfs:label", true]],
                "predicate_filters": [{
                    "predicate_iri": "rdfs:label",
                    "filter_type": "Equals",
                    "filter_value": "Rust"
                }],
                "references": [],
                "aggregations": [{
                    "predicate_iri": "rdfs:label",
                    "aggregation_type": "Count"
                }]
            }
        }))
        .expect("cleaned TableQuery should deserialize");

        assert_eq!(parameters.query.type_iri, "dbo:ProgrammingLanguage");
        assert_eq!(parameters.query.visible_predicates, vec!["rdfs:label"]);
        assert_eq!(
            parameters.query.sorting,
            vec![VisualQuerySort::Column(("rdfs:label".to_string(), true))]
        );
        assert_eq!(
            parameters.query.aggregations[0].aggregation_type,
            AggregationType::Count
        );
    }

    #[test]
    fn visual_query_instance_lists_and_not_exists_schema() {
        let query = serde_json::json!({
            "type_iri": "dbo:Person",
            "instance_iris": ["dbr:Niklaus_Wirth", "dbr:Dennis_Ritchie"],
            "references": [{"predicate": "dbo:designer", "table_query": {"type_iri": "dbo:ProgrammingLanguage"}}]
        });
        let parsed: VisualQuerySpec = serde_json::from_value(query).unwrap();
        assert_eq!(parsed.instance_iris.as_ref().unwrap().len(), 2);
        assert!(!parsed.references[0].not_exists);
        assert!(
            serde_json::from_value::<VisualQuerySpec>(serde_json::json!({
                "type_iri": "dbo:Person", "instance_iri": "dbr:Niklaus_Wirth"
            }))
            .is_err()
        );
        assert!(
            serde_json::from_value::<VisualQuerySpec>(serde_json::json!({
                "type_iri": "dbo:Person", "instance_iris": "dbr:Niklaus_Wirth"
            }))
            .is_err()
        );
    }

    #[test]
    fn visual_query_degree_filters_and_sorting_round_trip() {
        let query = serde_json::json!({
            "type_iri": "dbo:Person",
            "degree_filters": [{"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 2}],
            "sorting": [{"kind": "degree", "direction": "total", "order": "desc"}, ["rdfs:label", true], {"kind": "property", "predicate": "rdfs:label", "order": "asc"}],
            "references": [{"predicate": "dbo:designer", "is_outgoing": false, "table_query": {
                "type_iri": "dbo:ProgrammingLanguage",
                "degree_filters": [{"direction": "out", "operator": "eq", "value": 0}]
            }}]
        });
        let parsed: VisualQuerySpec = serde_json::from_value(query.clone()).unwrap();
        let serialized = serde_json::to_value(parsed).unwrap();
        assert_eq!(serialized["sorting"], query["sorting"]);
        assert_eq!(serialized["degree_filters"], query["degree_filters"]);
        assert_eq!(
            serialized["references"][0]["table_query"]["degree_filters"][0]["predicate"],
            serde_json::Value::Null
        );
    }

    #[test]
    fn visual_query_column_uses_the_export_metadata_shape() {
        let column = VisualQueryColumn {
            predicate: "rdfs:label".to_string(),
            type_iri: "dbo:Person".to_string(),
            aggregation: Some(AggregationType::Count),
            table_idx: 1,
        };

        let json = serde_json::to_value(&column).expect("column metadata should serialize");
        assert_eq!(
            json,
            serde_json::json!({
                "predicate": "rdfs:label",
                "type": "dbo:Person",
                "aggregation": "Count",
                "table_idx": 1
            })
        );
        let deserialized: VisualQueryColumn = serde_json::from_value(json).expect("column metadata should deserialize");
        assert_eq!(deserialized, column);
    }
}
