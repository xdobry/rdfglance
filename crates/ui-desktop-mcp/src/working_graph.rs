use std::collections::{BTreeMap, BTreeSet};

use rdf_analytics::graph_algorithms::StatisticValue;
use rdf_glance::{
    IriIndex, RdfGlanceApp,
    domain::statistics::StatisticsData,
    graph_algorithms::GraphAlgorithm,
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

pub fn clean(app: &mut RdfGlanceApp) -> Result<GraphInfo, String> {
    app.visible_nodes.clean_all();
    app.ui_state.selected_nodes.clear();
    app.ui_state.selected_node = None;
    info(app)
}

pub fn reset_statistics(app: &mut RdfGlanceApp) -> Result<GraphInfo, String> {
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
