use std::collections::{BTreeMap, BTreeSet, VecDeque};

use rdf_analytics::graph_algorithms::StatisticValue;
use rdf_glance::{
    IriIndex, RdfGlanceApp,
    domain::{LabelContext, RdfData, statistics::StatisticsData},
    graph_algorithms::GraphAlgorithm,
    graph_algorithms::find_connections::{
        ConnectionDirection, DEFAULT_MAX_DEPTH, DEFAULT_MAX_PATHS, add_paths_to_working_graph, find_shortest_paths,
    },
    layoutalg::{LayoutAlgorithm, run_layout_algorithm},
    ui::graph_view::{NeighborPos, update_layout_edges},
    uistate::{DisplayType, StyleEdit},
};
use rmcp::schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::mcpapp::resolve_node_index;
use crate::tool_api::Filter;

#[derive(Debug, Deserialize, JsonSchema)]
pub struct NodeListParams {
    pub nodes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveUnconnectedParams {
    #[schemars(description = "Keep components containing one or more of these working graph node IRIs.")]
    pub nodes: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RemoveNodesParams {
    #[serde(default)]
    #[schemars(description = "Remove nodes with these IRIs; only one filter list may be non-empty.")]
    pub nodes_to_remove: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Keep only nodes with these IRIs; only one filter list may be non-empty.")]
    pub nodes_to_keep: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Remove nodes matching any of these type IRIs; only one filter list may be non-empty.")]
    pub types_to_remove: Vec<String>,
    #[serde(default)]
    #[schemars(
        description = "Keep only nodes matching any of these type IRIs; only one filter list may be non-empty."
    )]
    pub types_to_keep: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Remove nodes in any of these cluster IDs; only one filter list may be non-empty.")]
    pub clusters_to_remove: Vec<u32>,
    #[serde(default)]
    #[schemars(description = "Keep only nodes in any of these cluster IDs; only one filter list may be non-empty.")]
    pub clusters_to_keep: Vec<u32>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetNodesParams {
    #[serde(default)]
    #[schemars(description = "Filter by stored RDF type IRI; omit to include all types.")]
    pub type_iri: Option<String>,
    #[serde(default)]
    pub selected_only: bool,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_statistics_limit")]
    #[schemars(description = "Maximum rows to return, capped at 1000; default 100.")]
    pub limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindNodesParams {
    #[schemars(description = "Node IRIs to check for membership in the working graph.")]
    pub nodes_list: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetEdgesParams {
    #[serde(default)]
    #[schemars(description = "Keep edges with at least one endpoint in this IRI list; empty means all.")]
    pub nodes: Vec<String>,
    #[serde(default)]
    #[schemars(description = "Keep edges with these predicate IRIs; empty means all.")]
    pub predicates: Vec<String>,
    #[serde(default)]
    pub include_hidden: bool,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_statistics_limit")]
    #[schemars(description = "Maximum rows to return, capped at 1000; default 100.")]
    pub limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindShortestTypePathsParams {
    #[schemars(description = "Source type IRI, preferably prefixed.")]
    pub source_type: String,
    #[schemars(description = "Target type IRI, preferably prefixed.")]
    pub target_type: String,
    #[serde(default = "default_max_paths")]
    #[schemars(
        range(min = 1, max = 1000),
        description = "Maximum number of shortest paths to return; defaults to 100."
    )]
    pub max_paths: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindShortestConnectionParams {
    #[schemars(description = "Exactly two node IRIs: start and target.")]
    pub nodes: Vec<String>,
    #[serde(default = "default_connection_max_path")]
    #[schemars(
        range(min = 1, max = 1000),
        description = "Maximum number of equally short paths to return; defaults to 50."
    )]
    pub max_path: usize,
    #[serde(default = "default_connection_max_depth")]
    #[schemars(description = "Maximum number of reference edges to traverse; defaults to 10.")]
    pub max_depth: usize,
    #[serde(default)]
    pub direction: ConnectionDirectionParam,
    #[serde(default)]
    pub add_to_wg: bool,
}

fn default_connection_max_path() -> usize {
    DEFAULT_MAX_PATHS
}

fn default_connection_max_depth() -> usize {
    DEFAULT_MAX_DEPTH
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionDirectionParam {
    #[default]
    Both,
    Reference,
    Reverse,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ShortestConnectionResult {
    pub reachable: bool,
    pub shortest_path_length: Option<usize>,
    pub paths: Vec<Vec<String>>,
    pub paths_truncated: bool,
    pub added_to_working_graph: bool,
}

fn default_max_paths() -> usize {
    100
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AddTypeInstancesParams {
    pub type_name: String,
    #[serde(default)]
    pub filters: Vec<Filter>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetHiddenPredicatesParams {
    pub hidden_predicates: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SetViewParams {
    #[serde(default)]
    #[schemars(
        description = "Replace the selection with these stored node IRIs; null or omission keeps it, and an empty list clears it."
    )]
    pub selected_nodes: Option<Vec<String>>,
    #[serde(default, alias = "highligh_selected")]
    pub highlight_selected: bool,
    #[serde(default)]
    #[schemars(
        range(min = 1, max = 10),
        description = "Semantic zoom level from 1 to 10; requires semantic zoom to be available."
    )]
    pub semantic_zoom: Option<u8>,
    #[serde(default)]
    pub viewport: Viewport,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Viewport {
    #[default]
    Keep,
    FitAll,
    FitSelection,
    Reset,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ExpandParams {
    #[serde(default)]
    pub recursive: bool,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub types: Vec<String>,
    #[serde(default)]
    pub predicates: Vec<DirectedPredicate>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DirectedPredicate {
    pub predicate: String,
    pub direction: Direction,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    Standard,
    Reverse,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct AlgorithmParams {
    pub algorithm: StatisticKind,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LayoutParams {
    pub algorithm: GraphLayout,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GraphExportParams {
    #[schemars(description = "Output file path; an existing file is overwritten.")]
    pub file_name: String,
}

#[derive(Clone, Copy)]
pub enum GraphExport {
    Svg,
    Nodes,
    Edges,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GraphLayout {
    Force,
    Circular,
    HierarchicalHorizontal,
    HierarchicalVertical,
    LinearHorizontal,
    LinearVertical,
    Multipartite,
    Spectral,
    NodeOverlapRemoval,
    Orthogonal,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ClusteringAlgorithm {
    ClusteringLouvain,
    ClusteringSpectral,
}

impl ClusteringAlgorithm {
    fn statistic(self) -> StatisticKind {
        match self {
            Self::ClusteringLouvain => StatisticKind::ClusteringLouvain,
            Self::ClusteringSpectral => StatisticKind::ClusteringSpectral,
        }
    }
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetClusteringInfoParams {
    pub clustering_algorithm: ClusteringAlgorithm,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_statistics_limit")]
    pub limit: usize,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetClusterMembersParams {
    pub clustering_algorithm: ClusteringAlgorithm,
    #[serde(default)]
    pub cluster_ids: Vec<f32>,
    #[serde(default)]
    pub nodes: Vec<String>,
    #[serde(default)]
    pub offset: usize,
    #[serde(default = "default_statistics_limit")]
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatisticKind {
    DegreeCentrality,
    BetweennessCentrality,
    ClosenessCentrality,
    KCoreCentrality,
    EigenvectorCentrality,
    PageRank,
    ReversePageRank,
    ClusteringLouvain,
    ClusteringSpectral,
    FiedlerVector,
}

impl StatisticKind {
    fn graph_algorithm(self) -> GraphAlgorithm {
        match self {
            Self::DegreeCentrality => GraphAlgorithm::DegreeCentrality,
            Self::BetweennessCentrality => GraphAlgorithm::BetweennessCentrality,
            Self::ClosenessCentrality => GraphAlgorithm::ClosenessCentrality,
            Self::KCoreCentrality => GraphAlgorithm::KCoreCentrality,
            Self::EigenvectorCentrality => GraphAlgorithm::EigenvectorCentrality,
            Self::PageRank => GraphAlgorithm::PageRank,
            Self::ReversePageRank => GraphAlgorithm::ReversePageRank,
            Self::ClusteringLouvain => GraphAlgorithm::ClusteringLouvain,
            Self::ClusteringSpectral | Self::FiedlerVector => GraphAlgorithm::ClusteringSpectral,
        }
    }

    fn from_statistic_value(value: StatisticValue) -> Self {
        match value {
            StatisticValue::DegreeCentrality => Self::DegreeCentrality,
            StatisticValue::BetweennessCentrality => Self::BetweennessCentrality,
            StatisticValue::ClosenessCentrality => Self::ClosenessCentrality,
            StatisticValue::KCoreCentrality => Self::KCoreCentrality,
            StatisticValue::EigenvectorCentrality => Self::EigenvectorCentrality,
            StatisticValue::PageRank => Self::PageRank,
            StatisticValue::ReversePageRank => Self::ReversePageRank,
            StatisticValue::ClusteringLouvain => Self::ClusteringLouvain,
            StatisticValue::ClusteringSpectral => Self::ClusteringSpectral,
            StatisticValue::FiedlerVector => Self::FiedlerVector,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatisticsOrder {
    #[default]
    Highest,
    Lowest,
}

#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StatisticsGroupBy {
    Cluster,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetStatisticsDataParams {
    pub statistic: StatisticKind,
    #[serde(default)]
    pub order: StatisticsOrder,
    #[serde(default = "default_statistics_limit")]
    pub limit: usize,
    #[serde(default)]
    pub clustering_algorithm: Option<ClusteringAlgorithm>,
    #[serde(default)]
    pub cluster_ids: Vec<f32>,
    #[serde(default)]
    pub group_by: Option<StatisticsGroupBy>,
    #[serde(default = "default_statistics_limit")]
    pub limit_per_cluster: usize,
}

fn default_statistics_limit() -> usize {
    100
}

const MAX_TYPE_PATHS: usize = 1000;

#[derive(Debug, Serialize, JsonSchema)]
pub struct TypePathStep {
    pub from_type: String,
    pub predicate: String,
    pub to_type: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TypePath {
    pub types: Vec<String>,
    pub steps: Vec<TypePathStep>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FindShortestTypePathsResult {
    pub source_type: String,
    pub target_type: String,
    pub reachable: bool,
    #[schemars(description = "Shortest path length in type-reference edges; null when no path exists.")]
    pub shortest_path_length: Option<usize>,
    pub paths: Vec<TypePath>,
    pub paths_truncated: bool,
}

#[derive(Clone, Copy)]
struct TypePathEdge {
    target_type: IriIndex,
    predicate: IriIndex,
}

struct TypePathIndices {
    types: Vec<IriIndex>,
    predicates: Vec<IriIndex>,
}

pub fn find_shortest_type_paths(
    app: &RdfGlanceApp,
    parameters: FindShortestTypePathsParams,
) -> Result<FindShortestTypePathsResult, String> {
    if parameters.max_paths == 0 || parameters.max_paths > MAX_TYPE_PATHS {
        return Err(format!("max_paths must be between 1 and {MAX_TYPE_PATHS}"));
    }

    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let type_index = &app.type_index.type_instance_index;
    let source_index = resolve_type_index(&data, &parameters.source_type)?;
    let target_index = resolve_type_index(&data, &parameters.target_type)?;
    if !type_index.types.contains_key(&source_index) {
        return Err(format!(
            "no analyzed instances found for type {}",
            parameters.source_type
        ));
    }
    if !type_index.types.contains_key(&target_index) {
        return Err(format!(
            "no analyzed instances found for type {}",
            parameters.target_type
        ));
    }

    let mut adjacency = BTreeMap::<IriIndex, Vec<TypePathEdge>>::new();
    for (&from_type, type_data) in &type_index.types {
        for (&predicate, characteristics) in &type_data.references {
            for &to_type in &characteristics.types {
                if type_index.types.contains_key(&to_type) {
                    adjacency.entry(from_type).or_default().push(TypePathEdge {
                        target_type: to_type,
                        predicate,
                    });
                }
            }
        }
    }
    for edges in adjacency.values_mut() {
        edges.sort_unstable_by_key(|edge| (edge.target_type, edge.predicate));
    }

    let (shortest_path_length, path_indices, paths_truncated) =
        enumerate_shortest_type_paths(&adjacency, source_index, target_index, parameters.max_paths);
    let paths = path_indices
        .into_iter()
        .map(|path| {
            let types = path
                .types
                .iter()
                .map(|index| {
                    data.node_data
                        .get_type(*index)
                        .map(str::to_string)
                        .ok_or_else(|| format!("unknown type index {index}"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let steps = path
                .predicates
                .iter()
                .enumerate()
                .map(|(index, predicate)| {
                    let from_type = types[index].clone();
                    let to_type = types[index + 1].clone();
                    let predicate = data
                        .node_data
                        .get_predicate(*predicate)
                        .ok_or_else(|| format!("unknown predicate index {predicate}"))?
                        .to_string();
                    Ok(TypePathStep {
                        from_type,
                        predicate,
                        to_type,
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(TypePath { types, steps })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let source_type = data
        .node_data
        .get_type(source_index)
        .ok_or_else(|| format!("unknown type index {source_index}"))?
        .to_string();
    let target_type = data
        .node_data
        .get_type(target_index)
        .ok_or_else(|| format!("unknown type index {target_index}"))?
        .to_string();

    Ok(FindShortestTypePathsResult {
        source_type,
        target_type,
        reachable: shortest_path_length.is_some(),
        shortest_path_length,
        paths,
        paths_truncated,
    })
}

pub fn find_shortest_connection(
    app: &mut RdfGlanceApp,
    parameters: FindShortestConnectionParams,
) -> Result<ShortestConnectionResult, String> {
    if parameters.nodes.len() != 2 {
        return Err("nodes must contain exactly a start and target IRI".to_string());
    }
    if parameters.max_path == 0 || parameters.max_path > 1000 {
        return Err("max_path must be between 1 and 1000".to_string());
    }

    let (paths, shortest_path_length, paths_truncated) = {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        let start = resolve_node_index(&data, &parameters.nodes[0])
            .ok_or_else(|| format!("start node not found: {}", parameters.nodes[0]))?;
        let target = resolve_node_index(&data, &parameters.nodes[1])
            .ok_or_else(|| format!("target node not found: {}", parameters.nodes[1]))?;
        let direction = match parameters.direction {
            ConnectionDirectionParam::Both => ConnectionDirection::Both,
            ConnectionDirectionParam::Reference => ConnectionDirection::Reference,
            ConnectionDirectionParam::Reverse => ConnectionDirection::Reverse,
        };
        let found = find_shortest_paths(
            &data,
            start,
            target,
            &app.ui_state.hidden_predicates,
            direction,
            parameters.max_depth,
            parameters.max_path,
        );
        let paths = found
            .paths
            .iter()
            .map(|path| {
                path.iter()
                    .map(|node_index| {
                        data.node_data
                            .get_node_by_index(*node_index)
                            .map(|(iri, _)| iri.to_string())
                            .ok_or_else(|| format!("path node index {node_index} is unavailable"))
                    })
                    .collect::<Result<Vec<_>, _>>()
            })
            .collect::<Result<Vec<_>, _>>()?;
        (paths, found.shortest_depth, found.paths_truncated)
    };

    let added_to_working_graph = if parameters.add_to_wg && !paths.is_empty() {
        let node_indices = {
            let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
            paths
                .iter()
                .map(|path| {
                    path.iter()
                        .map(|iri| resolve_node_index(&data, iri).ok_or_else(|| format!("path node not found: {iri}")))
                        .collect::<Result<Vec<_>, _>>()
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        add_paths_to_working_graph(app, &node_indices)?
    } else {
        false
    };

    Ok(ShortestConnectionResult {
        reachable: shortest_path_length.is_some(),
        shortest_path_length,
        paths,
        paths_truncated,
        added_to_working_graph,
    })
}

fn resolve_type_index(data: &RdfData, type_iri: &str) -> Result<IriIndex, String> {
    data.node_data
        .indexers
        .type_indexer
        .get_index_opt(type_iri)
        .or_else(|| {
            let full_iri = data.prefix_manager.get_prefixed(type_iri);
            data.node_data.indexers.type_indexer.get_index_opt(&full_iri)
        })
        .ok_or_else(|| format!("type not found: {type_iri}"))
}

fn enumerate_shortest_type_paths(
    adjacency: &BTreeMap<IriIndex, Vec<TypePathEdge>>,
    source: IriIndex,
    target: IriIndex,
    max_paths: usize,
) -> (Option<usize>, Vec<TypePathIndices>, bool) {
    let mut forward_neighbors = BTreeMap::<IriIndex, Vec<IriIndex>>::new();
    let mut reverse_neighbors = BTreeMap::<IriIndex, Vec<IriIndex>>::new();
    for (&from_type, edges) in adjacency {
        for edge in edges {
            forward_neighbors.entry(from_type).or_default().push(edge.target_type);
            reverse_neighbors.entry(edge.target_type).or_default().push(from_type);
        }
    }
    let distances_from_source = type_distances(source, &forward_neighbors);
    let Some(&shortest_length) = distances_from_source.get(&target) else {
        return (None, Vec::new(), false);
    };
    let distances_to_target = type_distances(target, &reverse_neighbors);
    let mut paths = Vec::new();
    let mut current_types = vec![source];
    let mut current_predicates = Vec::new();
    let paths_truncated = collect_shortest_type_paths(
        source,
        target,
        shortest_length,
        adjacency,
        &distances_from_source,
        &distances_to_target,
        max_paths,
        &mut current_types,
        &mut current_predicates,
        &mut paths,
    );
    (Some(shortest_length), paths, paths_truncated)
}

fn type_distances(start: IriIndex, neighbors: &BTreeMap<IriIndex, Vec<IriIndex>>) -> BTreeMap<IriIndex, usize> {
    let mut distances = BTreeMap::from([(start, 0)]);
    let mut queue = VecDeque::from([start]);
    while let Some(current) = queue.pop_front() {
        let next_distance = distances[&current] + 1;
        for &next in neighbors.get(&current).into_iter().flatten() {
            if let std::collections::btree_map::Entry::Vacant(entry) = distances.entry(next) {
                entry.insert(next_distance);
                queue.push_back(next);
            }
        }
    }
    distances
}

#[allow(clippy::too_many_arguments)]
fn collect_shortest_type_paths(
    current: IriIndex,
    target: IriIndex,
    shortest_length: usize,
    adjacency: &BTreeMap<IriIndex, Vec<TypePathEdge>>,
    distances_from_source: &BTreeMap<IriIndex, usize>,
    distances_to_target: &BTreeMap<IriIndex, usize>,
    max_paths: usize,
    current_types: &mut Vec<IriIndex>,
    current_predicates: &mut Vec<IriIndex>,
    paths: &mut Vec<TypePathIndices>,
) -> bool {
    if current == target {
        if paths.len() == max_paths {
            return true;
        }
        paths.push(TypePathIndices {
            types: current_types.clone(),
            predicates: current_predicates.clone(),
        });
        return false;
    }
    let current_distance = distances_from_source[&current];
    for edge in adjacency.get(&current).into_iter().flatten() {
        let next_distance = current_distance + 1;
        if distances_from_source.get(&edge.target_type) != Some(&next_distance)
            || distances_to_target
                .get(&edge.target_type)
                .is_none_or(|remaining| next_distance + remaining != shortest_length)
        {
            continue;
        }
        current_types.push(edge.target_type);
        current_predicates.push(edge.predicate);
        let truncated = collect_shortest_type_paths(
            edge.target_type,
            target,
            shortest_length,
            adjacency,
            distances_from_source,
            distances_to_target,
            max_paths,
            current_types,
            current_predicates,
            paths,
        );
        current_types.pop();
        current_predicates.pop();
        if truncated {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod shortest_type_paths_tests {
    use super::*;

    #[test]
    fn truncates_after_maximum_number_of_tied_shortest_paths() {
        let adjacency = BTreeMap::from([
            (
                0,
                vec![
                    TypePathEdge {
                        target_type: 1,
                        predicate: 10,
                    },
                    TypePathEdge {
                        target_type: 1,
                        predicate: 11,
                    },
                    TypePathEdge {
                        target_type: 2,
                        predicate: 12,
                    },
                ],
            ),
            (
                1,
                vec![TypePathEdge {
                    target_type: 3,
                    predicate: 13,
                }],
            ),
            (
                2,
                vec![TypePathEdge {
                    target_type: 3,
                    predicate: 14,
                }],
            ),
        ]);

        let (length, paths, truncated) = enumerate_shortest_type_paths(&adjacency, 0, 3, 1);

        assert_eq!(length, Some(2));
        assert_eq!(paths.len(), 1);
        assert_eq!(paths[0].types, [0, 1, 3]);
        assert_eq!(paths[0].predicates, [10, 13]);
        assert!(truncated);
    }
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct IriCount {
    pub iri: String,
    pub count: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PredicateCount {
    pub iri: String,
    pub count: usize,
    pub visible_count: usize,
    pub hidden_count: usize,
    pub hidden: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphInfo {
    pub node_count: usize,
    pub edge_count: usize,
    pub visible_edge_count: usize,
    pub hidden_edge_count: usize,
    #[schemars(description = "IRIs of selected nodes present in the working graph, including the focused node.")]
    pub selected_nodes: Vec<String>,
    #[schemars(description = "Whether the graph currently offers semantic zoom.")]
    pub semantic_zoom_available: bool,
    #[schemars(description = "Stored semantic zoom level (1 to 10); only applied when semantic zoom is available.")]
    pub semantic_zoom_level: u8,
    #[schemars(description = "Whether the graph highlights selected nodes and their neighbors.")]
    pub highlight_selected: bool,
    pub types: Vec<IriCount>,
    pub predicates: Vec<PredicateCount>,
    pub hidden_predicates: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphNode {
    pub iri: String,
    pub label: String,
    pub types: Vec<String>,
    pub selected: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphEdge {
    pub source: String,
    pub predicate: String,
    pub target: String,
    pub hidden: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphNodesResult {
    pub total_rows: usize,
    pub returned_rows: usize,
    pub offset: usize,
    pub nodes: Vec<GraphNode>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct FindNodesResult {
    pub all_found: bool,
    pub found_list: Vec<String>,
    pub no_found_list: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphEdgesResult {
    pub total_rows: usize,
    pub returned_rows: usize,
    pub offset: usize,
    pub edges: Vec<GraphEdge>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct GraphHistoryResult {
    #[serde(flatten)]
    pub graph: GraphInfo,
    pub applied: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StatisticsInfo {
    pub row_count: usize,
    pub statistics: Vec<StatisticKind>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct RunAlgorithmResult {
    pub row_count: usize,
    pub statistics: Vec<StatisticKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clustering: Option<ClusteringInfo>,
    pub suggestions: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ClusterInfo {
    pub cluster_id: f32,
    pub node_count: usize,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ClusteringInfo {
    pub clustering_algorithm: ClusteringAlgorithm,
    pub node_count: usize,
    pub cluster_count: usize,
    pub offset: usize,
    pub returned_clusters: usize,
    pub clusters: Vec<ClusterInfo>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ClusterMember {
    pub iri: String,
    pub cluster_id: f32,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ClusterMembersResult {
    pub clustering_algorithm: ClusteringAlgorithm,
    pub total_rows: usize,
    pub returned_rows: usize,
    pub offset: usize,
    pub members: Vec<ClusterMember>,
    pub missing_nodes: Vec<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ClusterStatisticsData {
    pub cluster_id: f32,
    pub node_count: usize,
    pub returned_rows: usize,
    pub values: Vec<NodeValue>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct StatisticsDataResult {
    pub statistic: StatisticKind,
    pub order: StatisticsOrder,
    pub total_rows: usize,
    pub returned_rows: usize,
    pub values: Vec<NodeValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clustering_algorithm: Option<ClusteringAlgorithm>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_by: Option<StatisticsGroupBy>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<ClusterStatisticsData>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct NodeValue {
    pub iri: String,
    pub value: f32,
}

pub fn get_nodes(app: &RdfGlanceApp, parameters: &GetNodesParams) -> Result<GraphNodesResult, String> {
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let nodes = app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?;
    let mut result = Vec::new();
    for node in nodes.iter() {
        let (iri, object) = data
            .node_data
            .get_node_by_index(node.node_index)
            .ok_or("graph node is unavailable")?;
        let selected = app.ui_state.selected_node == Some(node.node_index)
            || app.ui_state.selected_nodes.contains(&node.node_index);
        if parameters.selected_only && !selected {
            continue;
        }
        let types: Vec<String> = object
            .types
            .iter()
            .map(|index| {
                data.node_data
                    .get_type(*index)
                    .map(str::to_string)
                    .ok_or("graph node has an invalid type")
            })
            .collect::<Result<_, _>>()?;
        if parameters
            .type_iri
            .as_ref()
            .is_some_and(|type_iri| !types.contains(type_iri))
        {
            continue;
        }
        result.push(GraphNode {
            iri: iri.to_string(),
            label: object
                .node_label(
                    iri,
                    &app.visualization_style,
                    true,
                    app.ui_state.display_language,
                    &data.node_data.indexers,
                )
                .to_string(),
            types,
            selected,
        });
    }
    result.sort_by(|left, right| left.iri.cmp(&right.iri));
    let total_rows = result.len();
    let nodes: Vec<_> = result
        .into_iter()
        .skip(parameters.offset)
        .take(parameters.limit.min(1000))
        .collect();
    Ok(GraphNodesResult {
        total_rows,
        returned_rows: nodes.len(),
        offset: parameters.offset,
        nodes,
    })
}

pub fn find_nodes(app: &RdfGlanceApp, parameters: &FindNodesParams) -> Result<FindNodesResult, String> {
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let nodes = app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?;
    let working_node_indices: BTreeSet<_> = nodes.iter().map(|node| node.node_index).collect();
    let mut found_list = Vec::new();
    let mut no_found_list = Vec::new();

    for iri in &parameters.nodes_list {
        let is_in_working_graph = crate::mcpapp::resolve_node_index(&data, iri)
            .is_some_and(|node_index| working_node_indices.contains(&node_index));
        if is_in_working_graph {
            found_list.push(iri.clone());
        } else {
            no_found_list.push(iri.clone());
        }
    }

    Ok(FindNodesResult {
        all_found: no_found_list.is_empty(),
        found_list,
        no_found_list,
    })
}

pub fn get_edges(app: &RdfGlanceApp, parameters: &GetEdgesParams) -> Result<GraphEdgesResult, String> {
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let nodes = app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?;
    let edges = app
        .visible_nodes
        .edges
        .read()
        .map_err(|_| "graph edges lock is poisoned")?;
    let mut result = Vec::new();
    for edge in edges.iter() {
        let hidden = app.ui_state.hidden_predicates.contains(edge.predicate);
        if hidden && !parameters.include_hidden {
            continue;
        }
        let source = nodes
            .get(edge.from)
            .and_then(|node| data.node_data.get_node_by_index(node.node_index))
            .ok_or("edge source is unavailable")?
            .0;
        let target = nodes
            .get(edge.to)
            .and_then(|node| data.node_data.get_node_by_index(node.node_index))
            .ok_or("edge target is unavailable")?
            .0;
        let predicate = data
            .node_data
            .get_predicate(edge.predicate)
            .ok_or("edge predicate is unavailable")?;
        if !parameters.nodes.is_empty()
            && !parameters
                .nodes
                .iter()
                .any(|iri| iri.as_str() == source.as_ref() || iri.as_str() == target.as_ref())
        {
            continue;
        }
        if !parameters.predicates.is_empty() && !parameters.predicates.iter().any(|iri| iri == predicate) {
            continue;
        }
        result.push(GraphEdge {
            source: source.to_string(),
            predicate: predicate.to_string(),
            target: target.to_string(),
            hidden,
        });
    }
    result.sort_by(|left, right| {
        (&left.source, &left.predicate, &left.target).cmp(&(&right.source, &right.predicate, &right.target))
    });
    let total_rows = result.len();
    let edges: Vec<_> = result
        .into_iter()
        .skip(parameters.offset)
        .take(parameters.limit.min(1000))
        .collect();
    Ok(GraphEdgesResult {
        total_rows,
        returned_rows: edges.len(),
        offset: parameters.offset,
        edges,
    })
}

pub fn info(app: &RdfGlanceApp) -> Result<GraphInfo, String> {
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let nodes = app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?;
    let edges = app
        .visible_nodes
        .edges
        .read()
        .map_err(|_| "graph edges lock is poisoned")?;
    let mut types = BTreeMap::<String, usize>::new();
    let mut predicates = BTreeMap::<String, (usize, usize, usize)>::new();
    let mut selected_nodes = Vec::new();
    for node in nodes.iter() {
        let (iri, object) = data
            .node_data
            .get_node_by_index(node.node_index)
            .ok_or("graph node is unavailable")?;
        if app.ui_state.selected_node == Some(node.node_index) || app.ui_state.selected_nodes.contains(&node.node_index)
        {
            selected_nodes.push(iri.to_string());
        }
        for type_index in &object.types {
            let iri = data
                .node_data
                .get_type(*type_index)
                .ok_or("graph node has an invalid type")?;
            *types.entry(iri.to_string()).or_default() += 1;
        }
    }
    for edge in edges.iter() {
        let iri = data
            .node_data
            .get_predicate(edge.predicate)
            .ok_or("graph edge has an invalid predicate")?;
        let counts = predicates.entry(iri.to_string()).or_default();
        counts.0 += 1;
        if app.ui_state.hidden_predicates.contains(edge.predicate) {
            counts.2 += 1;
        } else {
            counts.1 += 1;
        }
    }
    let visible_edge_count = predicates.values().map(|counts| counts.1).sum();
    let hidden_edge_count = predicates.values().map(|counts| counts.2).sum();
    selected_nodes.sort();
    Ok(GraphInfo {
        node_count: nodes.len(),
        edge_count: edges.len(),
        visible_edge_count,
        hidden_edge_count,
        selected_nodes,
        semantic_zoom_available: app.visible_nodes.has_semantic_zoom,
        semantic_zoom_level: app.ui_state.semantic_zoom_magnitude,
        highlight_selected: app.ui_state.fade_unselected,
        types: types.into_iter().map(|(iri, count)| IriCount { iri, count }).collect(),
        predicates: predicates
            .into_iter()
            .map(|(iri, (count, visible_count, hidden_count))| PredicateCount {
                hidden: hidden_count > 0 && visible_count == 0,
                iri,
                count,
                visible_count,
                hidden_count,
            })
            .collect(),
        hidden_predicates: app
            .ui_state
            .hidden_predicates
            .data
            .iter()
            .filter_map(|index| data.node_data.get_predicate(*index).map(str::to_string))
            .collect(),
    })
}

fn add_targets(app: &mut RdfGlanceApp, targets: &[(IriIndex, IriIndex)]) -> Result<(), String> {
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let mut neighbors = NeighborPos::new();
    if neighbors.add_many(&mut app.visible_nodes, targets, &app.persistent_data.config_data) {
        update_layout_edges(
            &neighbors,
            &mut app.visible_nodes,
            &data.node_data,
            &app.ui_state.hidden_predicates,
        );
        neighbors.position(&mut app.visible_nodes);
        app.visible_nodes
            .start_layout(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
    }
    Ok(())
}

pub fn add_nodes(app: &mut RdfGlanceApp, parameters: NodeListParams) -> Result<GraphInfo, String> {
    let targets = {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        parameters
            .nodes
            .iter()
            .map(|iri| {
                resolve_node_index(&data, iri)
                    .map(|index| (index, index))
                    .ok_or_else(|| format!("node not found: {iri}"))
            })
            .collect::<Result<Vec<_>, _>>()?
    };
    add_targets(app, &targets)?;
    info(app)
}

pub fn remove_nodes(app: &mut RdfGlanceApp, parameters: RemoveNodesParams) -> Result<usize, String> {
    let active_filters = [
        !parameters.nodes_to_remove.is_empty(),
        !parameters.nodes_to_keep.is_empty(),
        !parameters.types_to_remove.is_empty(),
        !parameters.types_to_keep.is_empty(),
        !parameters.clusters_to_remove.is_empty(),
        !parameters.clusters_to_keep.is_empty(),
    ]
    .into_iter()
    .filter(|active| *active)
    .count();
    if active_filters > 1 {
        return Err("only one remove/keep filter list may be non-empty".to_string());
    }
    if active_filters == 0 {
        return Ok(0);
    }

    enum Filter {
        RemoveNodes(BTreeSet<IriIndex>),
        KeepNodes(BTreeSet<IriIndex>),
        RemoveTypes(BTreeSet<IriIndex>),
        KeepTypes(BTreeSet<IriIndex>),
        RemoveClusters(BTreeSet<u32>),
        KeepClusters(BTreeSet<u32>),
    }

    let (filter, keep_only) = {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        let filter = if !parameters.nodes_to_remove.is_empty() {
            Filter::RemoveNodes(
                parameters
                    .nodes_to_remove
                    .iter()
                    .map(|iri| resolve_node_index(&data, iri).ok_or_else(|| format!("node not found: {iri}")))
                    .collect::<Result<_, _>>()?,
            )
        } else if !parameters.nodes_to_keep.is_empty() {
            Filter::KeepNodes(
                parameters
                    .nodes_to_keep
                    .iter()
                    .map(|iri| resolve_node_index(&data, iri).ok_or_else(|| format!("node not found: {iri}")))
                    .collect::<Result<_, _>>()?,
            )
        } else if !parameters.types_to_remove.is_empty() {
            Filter::RemoveTypes(resolve_type_indices(&data, &parameters.types_to_remove)?)
        } else if !parameters.types_to_keep.is_empty() {
            Filter::KeepTypes(resolve_type_indices(&data, &parameters.types_to_keep)?)
        } else if !parameters.clusters_to_remove.is_empty() {
            Filter::RemoveClusters(parameters.clusters_to_remove.into_iter().collect())
        } else {
            Filter::KeepClusters(parameters.clusters_to_keep.into_iter().collect())
        };
        let keep_only = matches!(
            filter,
            Filter::KeepNodes(_) | Filter::KeepTypes(_) | Filter::KeepClusters(_)
        );
        (filter, keep_only)
    };

    let nodes_to_remove = {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        let nodes = app
            .visible_nodes
            .nodes
            .read()
            .map_err(|_| "graph nodes lock is poisoned")?;
        let styles = if matches!(filter, Filter::RemoveClusters(_) | Filter::KeepClusters(_)) {
            Some(
                app.visible_nodes
                    .individual_node_styles
                    .read()
                    .map_err(|_| "graph node styles lock is poisoned")?,
            )
        } else {
            None
        };

        nodes
            .iter()
            .enumerate()
            .map(|(position, graph_node)| {
                let matches_filter = match &filter {
                    Filter::RemoveNodes(indices) | Filter::KeepNodes(indices) => {
                        indices.contains(&graph_node.node_index)
                    }
                    Filter::RemoveTypes(indices) | Filter::KeepTypes(indices) => {
                        let (_, node) = data
                            .node_data
                            .get_node_by_index(graph_node.node_index)
                            .ok_or("graph node is unavailable")?;
                        node.types.iter().any(|type_index| indices.contains(type_index))
                    }
                    Filter::RemoveClusters(ids) | Filter::KeepClusters(ids) => {
                        let cluster = styles
                            .as_ref()
                            .and_then(|styles| styles.get(position))
                            .map(|style| style.color_overwrite);
                        cluster.is_some_and(|cluster| cluster > 0 && ids.contains(&(u32::from(cluster) - 1)))
                    }
                };
                let remove = if keep_only { !matches_filter } else { matches_filter };
                Ok(remove.then_some(graph_node.node_index))
            })
            .collect::<Result<Vec<_>, String>>()?
            .into_iter()
            .flatten()
            .collect::<BTreeSet<_>>()
    };

    let removed_count = nodes_to_remove.len();
    if removed_count > 0 {
        app.visible_nodes
            .retain(&app.ui_state.hidden_predicates, false, |node| {
                !nodes_to_remove.contains(&node.node_index)
            });
        app.visible_nodes
            .start_layout(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
        app.ui_state
            .selected_nodes
            .retain(|index| !nodes_to_remove.contains(index));
        if app
            .ui_state
            .selected_node
            .is_some_and(|index| nodes_to_remove.contains(&index))
        {
            app.ui_state.selected_node = None;
            app.ui_state.selected_nodes.clear();
        }
    }
    Ok(removed_count)
}

fn resolve_type_indices(data: &RdfData, type_iris: &[String]) -> Result<BTreeSet<IriIndex>, String> {
    type_iris
        .iter()
        .map(|iri| {
            data.node_data
                .indexers
                .type_indexer
                .get_index_opt(iri)
                .or_else(|| {
                    let full_iri = data.prefix_manager.get_prefixed(iri);
                    data.node_data.indexers.type_indexer.get_index_opt(&full_iri)
                })
                .ok_or_else(|| format!("type not found: {iri}"))
        })
        .collect()
}

pub fn add_type_instances(app: &mut RdfGlanceApp, parameters: AddTypeInstancesParams) -> Result<GraphInfo, String> {
    let targets = {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        let type_index = data
            .node_data
            .indexers
            .type_indexer
            .get_index_opt(&parameters.type_name)
            .or_else(|| {
                let full_iri = data.prefix_manager.get_prefixed(&parameters.type_name);
                data.node_data.indexers.type_indexer.get_index_opt(&full_iri)
            })
            .ok_or_else(|| format!("no type with IRI {} found", parameters.type_name))?;
        let type_data = app
            .type_index
            .type_instance_index
            .types
            .get(&type_index)
            .ok_or_else(|| format!("no instances found for type {}", parameters.type_name))?;
        crate::mcpapp::filter_type_instances(type_data, &data, &parameters.filters)?
            .into_iter()
            .map(|index| (index, index))
            .collect::<Vec<_>>()
    };
    add_targets(app, &targets)?;
    info(app)
}

pub fn set_hidden_predicates(
    app: &mut RdfGlanceApp,
    parameters: SetHiddenPredicatesParams,
) -> Result<GraphInfo, String> {
    let hidden_indices = {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        parameters
            .hidden_predicates
            .iter()
            .map(|predicate| {
                data.node_data
                    .indexers
                    .predicate_indexer
                    .get_index_opt(predicate)
                    .or_else(|| {
                        let full_iri = data.prefix_manager.get_prefixed(predicate);
                        data.node_data.indexers.predicate_indexer.get_index_opt(&full_iri)
                    })
                    .ok_or_else(|| format!("predicate with IRI {predicate} not found"))
            })
            .collect::<Result<Vec<_>, _>>()?
    };

    app.set_hidden_predicates(&hidden_indices).map_err(str::to_string)?;
    info(app)
}

pub fn expand(app: &mut RdfGlanceApp, parameters: ExpandParams) -> Result<GraphInfo, String> {
    let targets = {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        let nodes = app
            .visible_nodes
            .nodes
            .read()
            .map_err(|_| "graph nodes lock is poisoned")?;
        let visible: BTreeSet<_> = nodes.iter().map(|node| node.node_index).collect();
        let selected = if parameters.nodes.is_empty() {
            visible.clone()
        } else {
            parameters
                .nodes
                .iter()
                .map(|iri| {
                    let index = resolve_node_index(&data, iri).ok_or_else(|| format!("node not found: {iri}"))?;
                    if !visible.contains(&index) {
                        return Err(format!("node is not in the working graph: {iri}"));
                    }
                    Ok(index)
                })
                .collect::<Result<BTreeSet<_>, String>>()?
        };
        let types = parameters
            .types
            .iter()
            .map(|iri| {
                data.node_data
                    .indexers
                    .type_indexer
                    .get_index_opt(iri)
                    .or_else(|| {
                        data.node_data
                            .indexers
                            .type_indexer
                            .get_index_opt(&data.prefix_manager.get_prefixed(iri))
                    })
                    .ok_or_else(|| format!("type not found: {iri}"))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let predicates = parameters
            .predicates
            .iter()
            .map(|filter| {
                let index = data
                    .node_data
                    .indexers
                    .predicate_indexer
                    .get_index_opt(&filter.predicate)
                    .or_else(|| {
                        data.node_data
                            .indexers
                            .predicate_indexer
                            .get_index_opt(&data.prefix_manager.get_prefixed(&filter.predicate))
                    })
                    .ok_or_else(|| format!("predicate not found: {}", filter.predicate))?;
                Ok((index, &filter.direction))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut targets = Vec::new();
        let mut visited = selected.clone();
        let mut pending: Vec<_> = selected.into_iter().collect();
        let mut next = 0;
        while next < pending.len() {
            let source = pending[next];
            next += 1;
            let (_, node) = data
                .node_data
                .get_node_by_index(source)
                .ok_or("graph node is unavailable")?;
            for (references, reverse) in [(&node.references, false), (&node.reverse_references, true)] {
                for (predicate, target) in references {
                    if app.ui_state.hidden_predicates.contains(*predicate) {
                        continue;
                    }
                    if !predicates.is_empty()
                        && !predicates.iter().any(|(index, direction)| {
                            index == predicate
                                && matches!(
                                    (direction, reverse),
                                    (Direction::Standard, false) | (Direction::Reverse, true)
                                )
                        })
                    {
                        continue;
                    }
                    let (_, target_node) = data
                        .node_data
                        .get_node_by_index(*target)
                        .ok_or("referenced node is unavailable")?;
                    if (types.is_empty() || target_node.match_types(&types))
                        && (!parameters.recursive || visited.insert(*target))
                    {
                        targets.push((source, *target));
                        if parameters.recursive {
                            pending.push(*target);
                        }
                    }
                }
            }
        }
        targets
    };
    add_targets(app, &targets)?;
    info(app)
}

pub fn set_view(app: &mut RdfGlanceApp, parameters: SetViewParams) -> Result<GraphInfo, String> {
    if let Some(level) = parameters.semantic_zoom {
        if !(1..=10).contains(&level) {
            return Err("semantic zoom level must be between 1 and 10".to_string());
        }
        if !app.visible_nodes.has_semantic_zoom {
            return Err("semantic zoom is not available; run a graph algorithm first".to_string());
        }
    }
    let selected_nodes = if let Some(iris) = &parameters.selected_nodes {
        let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        let nodes = app
            .visible_nodes
            .nodes
            .read()
            .map_err(|_| "graph nodes lock is poisoned")?;
        Some(
            iris.iter()
                .map(|iri| {
                    let index = data
                        .node_data
                        .get_node_index(iri)
                        .ok_or_else(|| format!("node not found: {iri}"))?;
                    if nodes.binary_search_by_key(&index, |node| node.node_index).is_err() {
                        return Err(format!("node is not in the working graph: {iri}"));
                    }
                    Ok(index)
                })
                .collect::<Result<BTreeSet<_>, String>>()?,
        )
    } else {
        None
    };
    if let Some(selected_nodes) = selected_nodes {
        app.ui_state.selected_node = selected_nodes.iter().next().copied();
        app.ui_state.selected_nodes = selected_nodes;
    }
    app.ui_state.fade_unselected = parameters.highlight_selected;
    if let Some(level) = parameters.semantic_zoom {
        app.ui_state.semantic_zoom_magnitude = level;
    }
    match parameters.viewport {
        Viewport::Keep => {}
        Viewport::FitAll | Viewport::FitSelection => {
            let nodes = app
                .visible_nodes
                .nodes
                .read()
                .map_err(|_| "graph nodes lock is poisoned")?;
            app.graph_state.pending_fit_selection =
                (!nodes.is_empty()).then_some(parameters.viewport == Viewport::FitSelection);
        }
        Viewport::Reset => {
            app.graph_state.pending_fit_selection = None;
            app.graph_state.scene_rect = egui::Rect::ZERO;
            app.visible_nodes.to_center();
        }
    }
    app.display_type = DisplayType::Graph;
    app.ui_state.style_edit = StyleEdit::None;
    info(app)
}

pub fn layout(app: &mut RdfGlanceApp, parameters: LayoutParams) -> Result<GraphInfo, String> {
    if app.background_algorithm_running() {
        return Err("A layout or statistics algorithm is already running".into());
    }
    if app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?
        .is_empty()
    {
        return Err("working graph is empty".to_string());
    }
    app.visible_nodes.stop_layout();
    if let Some(handle) = app.visible_nodes.layout_handle.take() {
        handle.join_handle.join().map_err(|_| "background layout failed")?;
    }
    let algorithm = match parameters.algorithm {
        GraphLayout::Force => None,
        GraphLayout::Circular => Some(LayoutAlgorithm::Circular),
        GraphLayout::HierarchicalHorizontal => Some(LayoutAlgorithm::HierarchicalHorizontal),
        GraphLayout::HierarchicalVertical => Some(LayoutAlgorithm::HierarchicalVertical),
        GraphLayout::LinearHorizontal => Some(LayoutAlgorithm::LinearHorizontal),
        GraphLayout::LinearVertical => Some(LayoutAlgorithm::LinearVertical),
        GraphLayout::Multipartite => Some(LayoutAlgorithm::Multipartite),
        GraphLayout::Spectral => Some(LayoutAlgorithm::Spectral),
        GraphLayout::NodeOverlapRemoval => Some(LayoutAlgorithm::NodeOverlapRemoval),
        GraphLayout::Orthogonal => Some(LayoutAlgorithm::Orthogonal),
    };
    if let Some(algorithm) = algorithm {
        run_layout_algorithm(
            algorithm,
            &mut app.visible_nodes,
            &app.ui_state.selected_nodes,
            &app.ui_state.hidden_predicates,
            &app.visualization_style,
            app.rdf_data.clone(),
        );
        app.graph_state.pending_fit_selection = Some(false);
    } else {
        app.visible_nodes
            .start_layout_force(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
    }
    info(app)
}

pub fn history(app: &mut RdfGlanceApp, undo: bool) -> Result<GraphHistoryResult, String> {
    let applied = if undo {
        !app.visible_nodes.undo_stack.is_empty()
    } else {
        !app.visible_nodes.redo_stack.is_empty()
    };
    if applied {
        app.visible_nodes.stop_layout();
        if let Some(handle) = app.visible_nodes.layout_handle.take() {
            handle.join_handle.join().map_err(|_| "background layout failed")?;
        }
        if undo {
            app.visible_nodes
                .undo(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
        } else {
            app.visible_nodes
                .redo(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
        }
        let nodes = app
            .visible_nodes
            .nodes
            .read()
            .map_err(|_| "graph nodes lock is poisoned")?;
        app.ui_state
            .selected_nodes
            .retain(|index| nodes.binary_search_by_key(index, |node| node.node_index).is_ok());
        if app
            .ui_state
            .selected_node
            .is_some_and(|index| nodes.binary_search_by_key(&index, |node| node.node_index).is_err())
        {
            app.ui_state.selected_node = app.ui_state.selected_nodes.iter().next().copied();
        }
    }
    Ok(GraphHistoryResult {
        graph: info(app)?,
        applied,
        can_undo: !app.visible_nodes.undo_stack.is_empty(),
        can_redo: !app.visible_nodes.redo_stack.is_empty(),
    })
}

pub fn export(app: &RdfGlanceApp, parameters: GraphExportParams, format: GraphExport) -> Result<String, String> {
    if app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?
        .is_empty()
    {
        return Err("working graph is empty".to_string());
    }
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let path = &parameters.file_name;
    let label_context = LabelContext::new(
        app.ui_state.display_language,
        app.persistent_data.config_data.iri_display,
        &data.prefix_manager,
    );
    match format {
        GraphExport::Svg => {
            let mut file =
                std::fs::File::create(path).map_err(|error| format!("could not create SVG file '{path}': {error}"))?;
            app.export_svg(&mut file, &data.node_data)
                .map_err(|error| format!("could not export SVG to '{path}': {error}"))?;
        }
        GraphExport::Nodes | GraphExport::Edges => {
            let mut writer =
                csv::Writer::from_path(path).map_err(|error| format!("could not create CSV file '{path}': {error}"))?;
            match format {
                GraphExport::Nodes => {
                    app.export_nodes(&mut writer, &data.node_data, &label_context, &app.visualization_style)
                }
                GraphExport::Edges => app.export_edges(&mut writer, &data.node_data, &label_context),
                GraphExport::Svg => unreachable!(),
            }
            .map_err(|error| format!("could not export CSV to '{path}': {error}"))?;
        }
    }
    Ok(parameters.file_name)
}

pub fn clean(app: &mut RdfGlanceApp) -> Result<GraphInfo, String> {
    app.visible_nodes.clean_all();
    app.ui_state.selected_nodes.clear();
    app.ui_state.selected_node = None;
    info(app)
}

pub fn remove_unconnected(app: &mut RdfGlanceApp, parameters: RemoveUnconnectedParams) -> Result<usize, String> {
    if parameters.nodes.is_empty() {
        return Err("nodes must contain at least one working graph node IRI".to_string());
    }
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let graph_node_indices = app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?
        .iter()
        .map(|node| node.node_index)
        .collect::<BTreeSet<_>>();
    let root_indices = parameters
        .nodes
        .iter()
        .map(|iri| {
            let index = resolve_node_index(&data, iri).ok_or_else(|| format!("node not found: {iri}"))?;
            if !graph_node_indices.contains(&index) {
                return Err(format!("node is not in the working graph: {iri}"));
            }
            Ok(index)
        })
        .collect::<Result<BTreeSet<_>, String>>()?
        .into_iter()
        .collect::<Vec<_>>();
    drop(data);

    let before = app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?
        .len();
    app.visible_nodes
        .hide_unconnected_from_nodes(&root_indices, &app.ui_state.hidden_predicates);
    let after = app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?
        .len();
    Ok(before - after)
}

pub fn reset_statistics(app: &mut RdfGlanceApp) -> Result<GraphInfo, String> {
    if app.background_algorithm_running() {
        return Err("A layout or statistics algorithm is already running".into());
    }
    if let Some(statistics) = &mut app.statistics_data {
        statistics.results.clear();
    }
    app.visualization_style.use_size_overwrite = false;
    app.visualization_style.use_color_overwrite = false;
    app.visible_nodes.update_node_shapes = true;
    info(app)
}

pub fn statistics_info(app: &RdfGlanceApp) -> Result<StatisticsInfo, String> {
    let Some(statistics) = &app.statistics_data else {
        return Ok(StatisticsInfo {
            row_count: 0,
            statistics: Vec::new(),
        });
    };
    if statistics.data_epoch != app.visible_nodes.data_epoch || statistics.results.is_empty() {
        return Ok(StatisticsInfo {
            row_count: 0,
            statistics: Vec::new(),
        });
    }

    let mut available = Vec::new();
    for result in &statistics.results {
        let statistic = StatisticKind::from_statistic_value(result.statistics_value());
        if !available.contains(&statistic) {
            available.push(statistic);
        }
    }
    Ok(StatisticsInfo {
        row_count: statistics.nodes.len(),
        statistics: available,
    })
}

pub fn export_statistics_data(app: &RdfGlanceApp, parameters: GraphExportParams) -> Result<String, String> {
    let statistics = current_statistics(app)?;
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let mut writer = csv::Writer::from_path(&parameters.file_name)
        .map_err(|error| format!("could not create CSV file '{}': {error}", parameters.file_name))?;
    statistics
        .export_csv_writer(
            &data,
            &mut writer,
            app.persistent_data.config_data.iri_display,
            &app.visualization_style,
            app.ui_state.display_language,
        )
        .map_err(|error| format!("could not export statistics to '{}': {error}", parameters.file_name))?;
    Ok(parameters.file_name)
}

fn current_statistics(app: &RdfGlanceApp) -> Result<&StatisticsData, String> {
    let statistics = app
        .statistics_data
        .as_ref()
        .ok_or_else(|| "no statistics are available; run wg_run_algorithm first".to_string())?;
    if statistics.data_epoch != app.visible_nodes.data_epoch {
        return Err("statistics are outdated; run wg_run_algorithm again".to_string());
    }
    Ok(statistics)
}

fn statistic_values(statistics: &StatisticsData, statistic: StatisticKind) -> Result<&[f32], String> {
    let result = statistics
        .results
        .iter()
        .find(|result| StatisticKind::from_statistic_value(result.statistics_value()) == statistic)
        .ok_or_else(|| {
            format!(
                "statistic {:?} is not available; run wg_run_algorithm for this statistic first",
                statistic
            )
        })?;
    if statistics.nodes.len() != result.get_data_vec().len() {
        return Err("statistics data does not match the current working graph".to_string());
    }
    Ok(result.get_data_vec())
}

fn cluster_counts(values: &[f32]) -> Result<BTreeMap<u32, usize>, String> {
    let mut counts = BTreeMap::new();
    for &value in values {
        if !value.is_finite() || value < 0.0 || value.fract() != 0.0 || value as f64 > u32::MAX as f64 {
            return Err("clustering contains an invalid cluster ID; run wg_run_algorithm again".to_string());
        }
        *counts.entry(value as u32).or_default() += 1;
    }
    Ok(counts)
}

fn validate_cluster_filter(ids: &[f32], counts: &BTreeMap<u32, usize>) -> Result<(), String> {
    for &id in ids {
        if !id.is_finite() || !counts.keys().any(|&existing| existing as f32 == id) {
            return Err(format!(
                "cluster ID {id} is not available for the selected clustering algorithm"
            ));
        }
    }
    Ok(())
}

pub fn get_clustering_info(app: &RdfGlanceApp, parameters: GetClusteringInfoParams) -> Result<ClusteringInfo, String> {
    let statistics = current_statistics(app)?;
    let values = statistic_values(statistics, parameters.clustering_algorithm.statistic())?;
    let counts = cluster_counts(values)?;
    let cluster_count = counts.len();
    let mut clusters = counts
        .into_iter()
        .map(|(cluster_id, node_count)| ClusterInfo {
            cluster_id: cluster_id as f32,
            node_count,
        })
        .collect::<Vec<_>>();
    clusters.sort_by(|left, right| {
        right
            .node_count
            .cmp(&left.node_count)
            .then_with(|| left.cluster_id.total_cmp(&right.cluster_id))
    });
    let clusters = clusters
        .into_iter()
        .skip(parameters.offset)
        .take(parameters.limit)
        .collect::<Vec<_>>();
    Ok(ClusteringInfo {
        clustering_algorithm: parameters.clustering_algorithm,
        node_count: values.len(),
        cluster_count,
        offset: parameters.offset,
        returned_clusters: clusters.len(),
        clusters,
    })
}

pub fn get_cluster_members(
    app: &RdfGlanceApp,
    parameters: GetClusterMembersParams,
) -> Result<ClusterMembersResult, String> {
    let statistics = current_statistics(app)?;
    let values = statistic_values(statistics, parameters.clustering_algorithm.statistic())?;
    validate_cluster_filter(&parameters.cluster_ids, &cluster_counts(values)?)?;
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let graph_nodes = statistics
        .nodes
        .iter()
        .map(|(index, _)| *index)
        .collect::<BTreeSet<_>>();
    let mut selected_nodes = BTreeSet::new();
    let mut missing_nodes = Vec::new();
    for iri in &parameters.nodes {
        match resolve_node_index(&data, iri) {
            Some(index) if graph_nodes.contains(&index) => {
                selected_nodes.insert(index);
            }
            _ => missing_nodes.push(iri.clone()),
        }
    }
    let mut members = Vec::new();
    for ((node_index, _), &cluster_id) in statistics.nodes.iter().zip(values) {
        if (!parameters.nodes.is_empty() && !selected_nodes.contains(node_index))
            || (!parameters.cluster_ids.is_empty() && !parameters.cluster_ids.contains(&cluster_id))
        {
            continue;
        }
        let (iri, _) = data
            .node_data
            .get_node_by_index(*node_index)
            .ok_or("statistics node is unavailable")?;
        members.push(ClusterMember {
            iri: iri.to_string(),
            cluster_id,
        });
    }
    members.sort_by(|left, right| left.iri.cmp(&right.iri));
    let total_rows = members.len();
    let members = members
        .into_iter()
        .skip(parameters.offset)
        .take(parameters.limit)
        .collect::<Vec<_>>();
    Ok(ClusterMembersResult {
        clustering_algorithm: parameters.clustering_algorithm,
        total_rows,
        returned_rows: members.len(),
        offset: parameters.offset,
        members,
        missing_nodes,
    })
}

pub fn get_statistics_data(
    app: &RdfGlanceApp,
    parameters: GetStatisticsDataParams,
) -> Result<StatisticsDataResult, String> {
    let statistics = current_statistics(app)?;
    let result = statistic_values(statistics, parameters.statistic)?;
    if parameters.clustering_algorithm.is_none()
        && (!parameters.cluster_ids.is_empty() || parameters.group_by.is_some())
    {
        return Err("clustering_algorithm is required when filtering or grouping by cluster".to_string());
    }
    let clusters = parameters
        .clustering_algorithm
        .map(|algorithm| statistic_values(statistics, algorithm.statistic()))
        .transpose()?;
    if let Some(clusters) = clusters {
        validate_cluster_filter(&parameters.cluster_ids, &cluster_counts(clusters)?)?;
    }

    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let mut values = statistics
        .nodes
        .iter()
        .zip(result)
        .enumerate()
        .filter(|(index, _)| {
            parameters.cluster_ids.is_empty()
                || clusters.is_some_and(|clusters| parameters.cluster_ids.contains(&clusters[*index]))
        })
        .map(|(index, ((node_index, _), value))| {
            let (iri, _) = data
                .node_data
                .get_node_by_index(*node_index)
                .ok_or("statistics node is unavailable")?;
            Ok((
                NodeValue {
                    iri: iri.to_string(),
                    value: *value,
                },
                clusters.map(|clusters| clusters[index]),
            ))
        })
        .collect::<Result<Vec<_>, String>>()?;
    values.sort_by(|left, right| {
        let order = match parameters.order {
            StatisticsOrder::Highest => right.0.value.total_cmp(&left.0.value),
            StatisticsOrder::Lowest => left.0.value.total_cmp(&right.0.value),
        };
        order.then_with(|| left.0.iri.cmp(&right.0.iri))
    });

    let total_rows = values.len();
    let mut groups = Vec::new();
    let mut flat_values = Vec::new();
    if parameters.group_by == Some(StatisticsGroupBy::Cluster) {
        let mut grouped = BTreeMap::<u32, ClusterStatisticsData>::new();
        for (value, cluster_id) in values {
            let cluster_id = cluster_id.ok_or("clustering_algorithm is required when grouping by cluster")?;
            let group = grouped
                .entry(cluster_id as u32)
                .or_insert_with(|| ClusterStatisticsData {
                    cluster_id,
                    node_count: 0,
                    returned_rows: 0,
                    values: Vec::new(),
                });
            group.node_count += 1;
            if group.values.len() < parameters.limit_per_cluster {
                group.values.push(value);
            }
        }
        let mut remaining = parameters.limit;
        for mut group in grouped.into_values() {
            group.values.truncate(remaining);
            group.returned_rows = group.values.len();
            remaining -= group.returned_rows;
            groups.push(group);
        }
    } else {
        flat_values = values
            .into_iter()
            .take(parameters.limit)
            .map(|(value, _)| value)
            .collect();
    }
    Ok(StatisticsDataResult {
        statistic: parameters.statistic,
        order: parameters.order,
        total_rows,
        returned_rows: flat_values.len() + groups.iter().map(|group| group.returned_rows).sum::<usize>(),
        values: flat_values,
        clustering_algorithm: parameters.clustering_algorithm,
        group_by: parameters.group_by,
        groups,
    })
}

pub fn run_algorithm(app: &mut RdfGlanceApp, parameters: AlgorithmParams) -> Result<RunAlgorithmResult, String> {
    if app.background_algorithm_running() {
        return Err("A layout or statistics algorithm is already running".into());
    }
    let algorithm = parameters.algorithm.graph_algorithm();
    if app
        .visible_nodes
        .nodes
        .read()
        .map_err(|_| "graph nodes lock is poisoned")?
        .is_empty()
    {
        return Err("working graph is empty".to_string());
    }
    let statistics = app.statistics_data.get_or_insert_with(Default::default);
    app.visible_nodes.run_algorithm(
        algorithm,
        &app.visualization_style,
        statistics,
        &app.persistent_data.config_data,
        &app.ui_state.hidden_predicates,
    );
    app.visualization_style.use_size_overwrite = true;
    app.visualization_style.use_color_overwrite = true;
    let info = statistics_info(app)?;
    let clustering_algorithm = match algorithm {
        GraphAlgorithm::ClusteringLouvain => Some(ClusteringAlgorithm::ClusteringLouvain),
        GraphAlgorithm::ClusteringSpectral => Some(ClusteringAlgorithm::ClusteringSpectral),
        _ => None,
    };
    let clustering = clustering_algorithm
        .map(|clustering_algorithm| {
            get_clustering_info(
                app,
                GetClusteringInfoParams {
                    clustering_algorithm,
                    offset: 0,
                    limit: default_statistics_limit(),
                },
            )
        })
        .transpose()?;
    let suggestions = if clustering_algorithm.is_some() {
        vec![
            "Use get_clustering_info to inspect cluster counts and sizes.".to_string(),
            "Use get_cluster_members to retrieve node memberships or compare the clusters of specific nodes."
                .to_string(),
        ]
    } else {
        vec!["Use get_statistics_data to retrieve concrete statistic values.".to_string()]
    };
    Ok(RunAlgorithmResult {
        row_count: info.row_count,
        statistics: info.statistics,
        clustering,
        suggestions,
    })
}
