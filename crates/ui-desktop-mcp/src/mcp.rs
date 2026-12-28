use rmcp::{
    ErrorData as McpError, ServerHandler,
    handler::server::{
        tool::ToolRouter,
        wrapper::{Json, Parameters},
    },
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars::JsonSchema,
    tool, tool_handler, tool_router,
};

use rmcp::RoleServer;
use rmcp::model::{
    ListResourcesResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse, ReadResourceResult,
    Resource, ResourceContents,
};
use rmcp::service::RequestContext;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};
use tokio::sync::{mpsc, oneshot};

pub use rdf_analytics::domain::visual_query::{DegreeDirection, DegreeOperator};

use crate::mcpapp::ViewContext;
use crate::tool_api::{
    DATASET_PROFILE_RESOURCE_URI, DatasetProfile, DatasetSummary, Filter, InstanceQueryRangeResult,
    InstanceQueryResult, NodeInfo, SearchNodeResult, TypeInstanceInfo, TypeInstancesValueStatistics, TypeProfile,
    VisualQueryAggregationResult, VisualQueryAggregationSpec, VisualQueryInfo, VisualQueryRangeParams,
    VisualQueryRangeResult, VisualQueryRunParams, VisualQueryRunResult,
};
use crate::working_graph::{
    AddTypeInstancesParams, AlgorithmParams, ClusterMembersResult, ClusteringInfo, ExpandParams, FindNodesParams,
    FindNodesResult, FindShortestConnectionParams, FindShortestTypePathsParams, FindShortestTypePathsResult,
    GetClusterMembersParams, GetClusteringInfoParams, GetEdgesParams, GetNodesParams, GetStatisticsDataParams,
    GraphEdgesResult, GraphExport, GraphExportParams, GraphHistoryResult, GraphInfo, GraphNodesResult, LayoutParams,
    NodeListParams, RemoveNodesParams, RemoveUnconnectedParams, RunAlgorithmResult, SetHiddenPredicatesParams,
    SetViewParams, ShortestConnectionResult, StatisticsDataResult, StatisticsInfo,
};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct LoadDataParams {
    pub file: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LoadDataDirectoryParams {
    pub directory: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UrlDataFormat {
    #[default]
    Turtle,
    RdfXml,
    NTriples,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LoadDataFromUrlParams {
    pub url: String,
    #[serde(default)]
    pub format: UrlDataFormat,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SaveProjectParams {
    pub file_name: String,
    #[serde(default)]
    #[schemars(description = "Allow replacing an existing project file; defaults to false.")]
    pub overwrite: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LoadProjectParams {
    pub file_name: String,
    #[serde(default)]
    #[schemars(description = "Allow replacing the currently loaded dataset and app state; defaults to false.")]
    pub replace_current: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DatasetProfileParams {
    #[serde(default = "default_true")]
    pub include_data_properties: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TypeInfoParams {
    pub type_iri: String,
    #[serde(default = "default_true")]
    pub include_data_properties: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShowTypeInstancesParams {
    pub type_name: String,
    #[serde(default)]
    #[schemars(description = "Select instances from the entire dataset (default) or the working graph.")]
    pub scope: InstanceScope,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    #[schemars(
        description = "AND-combined filters counting incoming, outgoing, or total object references in the entire dataset."
    )]
    pub degree_filters: Vec<DegreeFilter>,
    #[serde(default)]
    #[schemars(
        description = "Optional single property or degree sort, applied after filtering; equal values are ordered by IRI."
    )]
    pub sort_by: Option<InstanceSort>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstanceScope {
    #[default]
    Dataset,
    WorkingGraph,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DegreeFilter {
    #[schemars(description = "Reference direction: in, out, or total (in plus out).")]
    pub direction: DegreeDirection,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(description = "Object predicate IRI; omit to count references of all object predicates.")]
    pub predicate: Option<String>,
    #[schemars(description = "Numeric comparison: eq, lt, lte, gt, or gte.")]
    pub operator: DegreeOperator,
    #[schemars(description = "Nonnegative integer degree to compare against.")]
    pub value: usize,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    Asc,
    Desc,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum InstanceSort {
    Property {
        #[schemars(description = "Data-property IRI used for the existing table property sort.")]
        predicate: String,
        order: SortOrder,
    },
    Degree {
        #[schemars(description = "Reference direction: in, out, or total (in plus out).")]
        direction: DegreeDirection,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[schemars(description = "Object predicate IRI; omit to count references of all object predicates.")]
        predicate: Option<String>,
        order: SortOrder,
    },
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetTypeInstanceRangeParams {
    pub from: usize,
    pub to: usize,
    #[serde(default)]
    pub columns: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TypeInstancesExportParams {
    pub file_name: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TypeInstancesValueStatisticsParams {
    #[schemars(description = "Data-property IRI for the currently selected type-instance table.")]
    pub data_property: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ShowNodeParams {
    pub iri: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct GetNodeInfoParams {
    pub node_iris: Vec<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SearchParams {
    pub search_text: String,
    pub max_result: usize,
    #[serde(default = "default_true")]
    pub search_literals: bool,
    #[serde(default)]
    pub search_type_iris: bool,
    #[serde(default)]
    pub search_predicate_iris: bool,
    #[serde(default)]
    pub search_instance_iris: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TakeScreenShotParams {
    pub target_file_location: String,
    /// Capture only the current view's main content, excluding menus and controls.
    #[serde(default)]
    pub content_only: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct QueryExportParams {
    pub file_name: String,
    #[serde(default)]
    #[schemars(description = "Export the aggregation result instead of joined rows. Defaults to false.")]
    pub use_aggregation_result: bool,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, JsonSchema, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayTypeName {
    Browse,
    Graph,
    Table,
    Prefixes,
    Configuration,
    MetaGraph,
    Statistics,
    VisualQuery,
    ReferenceResolver,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct SwitchDisplayParams {
    pub display_type: DisplayTypeName,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_parameters_include_data_properties_by_default() {
        let dataset: DatasetProfileParams = serde_json::from_value(serde_json::json!({})).unwrap();
        let type_info: TypeInfoParams = serde_json::from_value(serde_json::json!({
            "type_iri": "dbo:Person"
        }))
        .unwrap();
        assert!(dataset.include_data_properties);
        assert!(type_info.include_data_properties);

        for schema in [
            serde_json::to_value(rmcp::schemars::schema_for!(DatasetProfileParams)).unwrap(),
            serde_json::to_value(rmcp::schemars::schema_for!(TypeInfoParams)).unwrap(),
        ] {
            assert!(
                !schema["required"]
                    .as_array()
                    .is_some_and(|required| required.iter().any(|field| field == "include_data_properties"))
            );
        }
    }

    #[test]
    fn show_type_instances_filters_default_to_empty() {
        let parameters: ShowTypeInstancesParams = serde_json::from_value(serde_json::json!({
            "type_name": "dbo:ProgrammingLanguage"
        }))
        .expect("filters should be optional");

        assert!(parameters.filters.is_empty());
        assert!(parameters.degree_filters.is_empty());
        assert!(parameters.sort_by.is_none());
        assert_eq!(parameters.scope, InstanceScope::Dataset);
        let working_graph: ShowTypeInstancesParams = serde_json::from_value(serde_json::json!({
            "type_name": "dbo:ProgrammingLanguage", "scope": "working_graph"
        }))
        .unwrap();
        assert_eq!(working_graph.scope, InstanceScope::WorkingGraph);
        assert!(
            serde_json::from_value::<ShowTypeInstancesParams>(serde_json::json!({
                "type_name": "dbo:ProgrammingLanguage", "scope": "invalid"
            }))
            .is_err()
        );

        let schema = serde_json::to_value(rmcp::schemars::schema_for!(ShowTypeInstancesParams))
            .expect("request schema should serialize");
        assert!(schema["required"].as_array().is_some_and(|required| {
            required
                .iter()
                .all(|field| field != "filters" && field != "degree_filters" && field != "sort_by" && field != "scope")
        }));
    }

    #[test]
    fn show_type_instances_validates_degree_and_sort_schema() {
        let valid = serde_json::json!({
            "type_name": "dbo:ProgrammingLanguage",
            "degree_filters": [{"direction": "in", "operator": "gte", "value": 2}],
            "sort_by": {"kind": "degree", "direction": "total", "order": "desc"}
        });
        assert!(serde_json::from_value::<ShowTypeInstancesParams>(valid.clone()).is_ok());
        for invalid in [
            serde_json::json!({"direction": "in", "operator": "gte", "value": -1}),
            serde_json::json!({"direction": "in", "operator": "contains", "value": 1}),
            serde_json::json!({"direction": "none", "operator": "eq", "value": 1}),
        ] {
            let mut request = valid.clone();
            request["degree_filters"][0] = invalid;
            assert!(serde_json::from_value::<ShowTypeInstancesParams>(request).is_err());
        }
        let mut invalid_sort = valid;
        invalid_sort["sort_by"] =
            serde_json::json!({"kind": "property", "predicate": "rdfs:label", "direction": "in", "order": "asc"});
        assert!(serde_json::from_value::<ShowTypeInstancesParams>(invalid_sort).is_err());
    }

    #[test]
    fn get_type_instance_range_distinguishes_omitted_and_empty_columns() {
        let all_columns: GetTypeInstanceRangeParams = serde_json::from_value(serde_json::json!({
            "from": 0,
            "to": 10
        }))
        .expect("range columns should be optional");
        assert!(all_columns.columns.is_none());

        let iri_only: GetTypeInstanceRangeParams = serde_json::from_value(serde_json::json!({
            "from": 0,
            "to": 10,
            "columns": []
        }))
        .expect("an empty column selection should be accepted");
        assert_eq!(iri_only.columns, Some(Vec::new()));
    }

    #[test]
    fn type_instances_export_requires_file_name() {
        let parameters: TypeInstancesExportParams = serde_json::from_value(serde_json::json!({
            "file_name": "exports/instances.csv"
        }))
        .unwrap();
        assert_eq!(parameters.file_name, "exports/instances.csv");
        assert!(serde_json::from_value::<TypeInstancesExportParams>(serde_json::json!({})).is_err());
        let schema = serde_json::to_value(rmcp::schemars::schema_for!(TypeInstancesExportParams)).unwrap();
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|field| field == "file_name")
        );
    }

    #[test]
    fn get_node_info_accepts_multiple_iris() {
        let parameters: GetNodeInfoParams = serde_json::from_value(serde_json::json!({
            "node_iris": ["https://example.org/a", "https://example.org/b"]
        }))
        .expect("node IRIs should deserialize");

        assert_eq!(parameters.node_iris.len(), 2);
    }

    #[test]
    fn search_requires_text_and_result_limit() {
        let parameters: SearchParams = serde_json::from_value(serde_json::json!({
            "search_text": "Rust",
            "max_result": 25
        }))
        .expect("search parameters should deserialize");

        assert_eq!(parameters.search_text, "Rust");
        assert_eq!(parameters.max_result, 25);
        assert!(parameters.search_literals);
        assert!(!parameters.search_type_iris);
        assert!(!parameters.search_predicate_iris);
        assert!(!parameters.search_instance_iris);
        assert!(serde_json::from_value::<SearchParams>(serde_json::json!({ "search_text": "Rust" })).is_err());
    }

    #[test]
    fn take_screen_shot_requires_target_file_location() {
        let parameters: TakeScreenShotParams = serde_json::from_value(serde_json::json!({
            "target_file_location": "screenshots/current.png"
        }))
        .expect("screenshot path should deserialize");
        assert_eq!(parameters.target_file_location, "screenshots/current.png");
        assert!(!parameters.content_only);
        let parameters: TakeScreenShotParams = serde_json::from_value(serde_json::json!({
            "target_file_location": "screenshots/current.png",
            "content_only": true
        }))
        .expect("content-only screenshot should deserialize");
        assert!(parameters.content_only);

        let schema = serde_json::to_value(rmcp::schemars::schema_for!(TakeScreenShotParams))
            .expect("request schema should serialize");
        assert!(
            schema["required"]
                .as_array()
                .is_some_and(|required| required.iter().any(|field| field == "target_file_location"))
        );
    }

    #[test]
    fn query_export_requires_file_name() {
        let parameters: QueryExportParams = serde_json::from_value(serde_json::json!({
            "file_name": "exports/query.csv"
        }))
        .expect("query export path should deserialize");
        assert_eq!(parameters.file_name, "exports/query.csv");
        assert!(serde_json::from_value::<QueryExportParams>(serde_json::json!({})).is_err());

        let schema = serde_json::to_value(rmcp::schemars::schema_for!(QueryExportParams))
            .expect("request schema should serialize");
        assert!(
            schema["required"]
                .as_array()
                .is_some_and(|required| required.iter().any(|field| field == "file_name"))
        );
    }

    #[test]
    fn switch_display_accepts_display_type_names() {
        let parameters: SwitchDisplayParams = serde_json::from_value(serde_json::json!({
            "display_type": "visual_query"
        }))
        .expect("display type should deserialize");
        assert_eq!(parameters.display_type, DisplayTypeName::VisualQuery);

        let schema = serde_json::to_value(rmcp::schemars::schema_for!(SwitchDisplayParams))
            .expect("request schema should serialize");
        assert!(
            schema["required"]
                .as_array()
                .is_some_and(|required| required.iter().any(|field| field == "display_type"))
        );
    }

    #[test]
    fn statistics_data_parameters_apply_defaults() {
        let parameters: GetStatisticsDataParams = serde_json::from_value(serde_json::json!({
            "statistic": "page_rank"
        }))
        .expect("statistic parameters should deserialize with defaults");
        assert_eq!(parameters.statistic, crate::working_graph::StatisticKind::PageRank);
        assert_eq!(parameters.order, crate::working_graph::StatisticsOrder::Highest);
        assert_eq!(parameters.limit, 100);
        assert!(parameters.clustering_algorithm.is_none());
        assert!(parameters.cluster_ids.is_empty());
        assert!(parameters.group_by.is_none());
        assert_eq!(parameters.limit_per_cluster, 100);
    }

    #[test]
    fn clustering_parameters_require_a_clustering_algorithm() {
        assert!(serde_json::from_value::<GetClusteringInfoParams>(serde_json::json!({})).is_err());
        assert!(
            serde_json::from_value::<GetClusterMembersParams>(serde_json::json!({
                "clustering_algorithm": "degree_centrality"
            }))
            .is_err()
        );
        let parameters: GetClusterMembersParams = serde_json::from_value(serde_json::json!({
            "clustering_algorithm": "clustering_louvain", "cluster_ids": [3.0]
        }))
        .unwrap();
        assert_eq!(parameters.cluster_ids, vec![3.0]);
        assert!(parameters.nodes.is_empty());
        assert_eq!(parameters.offset, 0);
        assert_eq!(parameters.limit, 100);
    }

    #[tokio::test]
    async fn take_screen_shot_repaints_until_reply() {
        let (ui_tx, mut ui_rx) = mpsc::channel(1);
        let (repaint_tx, mut repaint_rx) = mpsc::unbounded_channel();
        let ctx = egui::Context::default();
        ctx.set_repaint_observer(move |_| {
            let _ = repaint_tx.send(());
        });
        let server = MyMcpServer::new(ui_tx, ctx, Arc::new(RwLock::new(DatasetProfile::default())));
        let screenshot = tokio::spawn(async move {
            server
                .take_screen_shot(Parameters(TakeScreenShotParams {
                    target_file_location: "screenshot.png".to_string(),
                    content_only: false,
                }))
                .await
        });
        let UiCommand::TakeScreenShot { reply, .. } = ui_rx.recv().await.expect("screenshot command") else {
            panic!("expected screenshot command");
        };

        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            for _ in 0..3 {
                repaint_rx.recv().await.expect("repaint while screenshot is pending");
            }
        })
        .await
        .expect("follow-up repaint without user input");
        reply
            .send(Ok("screenshot.png".to_string()))
            .expect("screenshot receiver");
        let Json(path) = screenshot.await.expect("screenshot task").expect("screenshot response");
        assert_eq!(path, "screenshot.png");

        while repaint_rx.try_recv().is_ok() {}
        assert_ne!(
            tokio::time::timeout(std::time::Duration::from_millis(50), repaint_rx.recv()).await,
            Ok(Some(())),
            "repaints must stop after the reply"
        );
    }
}

pub enum UiCommand {
    WgGetNodes {
        parameters: GetNodesParams,
        reply: oneshot::Sender<Result<GraphNodesResult, String>>,
    },
    WgFindNodes {
        parameters: FindNodesParams,
        reply: oneshot::Sender<Result<FindNodesResult, String>>,
    },
    WgFindShortestConnection {
        parameters: FindShortestConnectionParams,
        reply: oneshot::Sender<Result<ShortestConnectionResult, String>>,
    },
    WgGetEdges {
        parameters: GetEdgesParams,
        reply: oneshot::Sender<Result<GraphEdgesResult, String>>,
    },
    WgLayout {
        parameters: LayoutParams,
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgHistory {
        undo: bool,
        reply: oneshot::Sender<Result<GraphHistoryResult, String>>,
    },
    WgExport {
        parameters: GraphExportParams,
        format: GraphExport,
        reply: oneshot::Sender<Result<String, String>>,
    },
    WgAddNodes {
        parameters: NodeListParams,
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgRemoveNodes {
        parameters: RemoveNodesParams,
        reply: oneshot::Sender<Result<usize, String>>,
    },
    WgRemoveUnconnected {
        parameters: RemoveUnconnectedParams,
        reply: oneshot::Sender<Result<usize, String>>,
    },
    FindShortestTypePaths {
        parameters: FindShortestTypePathsParams,
        reply: oneshot::Sender<Result<FindShortestTypePathsResult, String>>,
    },
    WgAddTypeInstances {
        parameters: AddTypeInstancesParams,
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgSetHiddenPredicates {
        parameters: SetHiddenPredicatesParams,
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgSetView {
        parameters: SetViewParams,
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgExpand {
        parameters: ExpandParams,
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgInfo {
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgClean {
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    WgRunAlgorithm {
        parameters: AlgorithmParams,
        reply: oneshot::Sender<Result<RunAlgorithmResult, String>>,
    },
    StatisticsInfo {
        reply: oneshot::Sender<Result<StatisticsInfo, String>>,
    },
    GetStatisticsData {
        parameters: GetStatisticsDataParams,
        reply: oneshot::Sender<Result<StatisticsDataResult, String>>,
    },
    ExportStatisticsData {
        parameters: GraphExportParams,
        reply: oneshot::Sender<Result<String, String>>,
    },
    GetClusteringInfo {
        parameters: GetClusteringInfoParams,
        reply: oneshot::Sender<Result<ClusteringInfo, String>>,
    },
    GetClusterMembers {
        parameters: GetClusterMembersParams,
        reply: oneshot::Sender<Result<ClusterMembersResult, String>>,
    },
    WgResetStatistics {
        reply: oneshot::Sender<Result<GraphInfo, String>>,
    },
    SwitchDisplay {
        display_type: DisplayTypeName,
        reply: oneshot::Sender<Result<DisplayTypeName, String>>,
    },
    GetViewContext {
        reply: oneshot::Sender<Result<ViewContext, String>>,
    },
    LoadData {
        parameters: LoadDataParams,
        reply: oneshot::Sender<Result<DatasetProfile, String>>,
    },
    LoadDataDirectory {
        parameters: LoadDataDirectoryParams,
        reply: oneshot::Sender<Result<DatasetProfile, String>>,
    },
    LoadDataFromUrl {
        parameters: LoadDataFromUrlParams,
        reply: oneshot::Sender<Result<DatasetProfile, String>>,
    },
    SaveProject {
        parameters: SaveProjectParams,
        reply: oneshot::Sender<Result<String, String>>,
    },
    LoadProject {
        parameters: LoadProjectParams,
        reply: oneshot::Sender<Result<String, String>>,
    },
    ResetData {
        reply: oneshot::Sender<Result<DatasetProfile, String>>,
    },
    ShowTypeInstances {
        parameters: ShowTypeInstancesParams,
        reply: oneshot::Sender<Result<InstanceQueryResult, String>>,
    },
    GetTypeInstanceRange {
        parameters: GetTypeInstanceRangeParams,
        reply: oneshot::Sender<Result<InstanceQueryRangeResult, String>>,
    },
    TypeInstanceInfo {
        reply: oneshot::Sender<Result<TypeInstanceInfo, String>>,
    },
    TypeInstancesExport {
        file_name: String,
        reply: oneshot::Sender<Result<String, String>>,
    },
    TypeInstancesValueStatistics {
        data_property: String,
        reply: oneshot::Sender<Result<TypeInstancesValueStatistics, String>>,
    },
    QueryRun {
        parameters: VisualQueryRunParams,
        reply: oneshot::Sender<Result<VisualQueryRunResult, String>>,
    },
    QueryRunAggregate {
        parameters: VisualQueryAggregationSpec,
        reply: oneshot::Sender<Result<VisualQueryAggregationResult, String>>,
    },
    QueryInfo {
        reply: oneshot::Sender<Result<VisualQueryInfo, String>>,
    },
    QueryReset {
        reply: oneshot::Sender<Result<String, String>>,
    },
    QueryExport {
        file_name: String,
        use_aggregation_result: bool,
        reply: oneshot::Sender<Result<String, String>>,
    },
    QueryGetRange {
        parameters: VisualQueryRangeParams,
        reply: oneshot::Sender<Result<VisualQueryRangeResult, String>>,
    },
    ShowNode {
        parameters: ShowNodeParams,
        reply: oneshot::Sender<Result<String, String>>,
    },
    GetNodeInfo {
        parameters: GetNodeInfoParams,
        reply: oneshot::Sender<Result<Vec<NodeInfo>, String>>,
    },
    Search {
        parameters: SearchParams,
        reply: oneshot::Sender<Result<Vec<SearchNodeResult>, String>>,
    },
    GetPrefixes {
        reply: oneshot::Sender<Result<BTreeMap<String, String>, String>>,
    },
    TakeScreenShot {
        parameters: TakeScreenShotParams,
        reply: oneshot::Sender<Result<String, String>>,
    },
}

#[derive(Clone)]
pub struct MyMcpServer {
    pub ui_tx: mpsc::Sender<UiCommand>,
    pub egui_ctx: egui::Context,
    pub tool_router: ToolRouter<Self>,
    pub dataset_profile: Arc<RwLock<DatasetProfile>>,
}

#[tool_router]
impl MyMcpServer {
    #[tool(
        description = "List working graph nodes sorted by IRI, optionally filtering by type and selection; offset defaults to 0 and limit to 100 (maximum 1000)."
    )]
    async fn wg_get_nodes(
        &self,
        Parameters(parameters): Parameters<GetNodesParams>,
    ) -> Result<Json<GraphNodesResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgGetNodes { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Check which supplied node IRIs are currently in the working graph.")]
    async fn wg_find_nodes(
        &self,
        Parameters(parameters): Parameters<FindNodesParams>,
    ) -> Result<Json<FindNodesResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgFindNodes { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Find all shortest paths between exactly two node IRIs. max_path defaults to 50 paths and max_depth to 10 edges. Hidden predicates are excluded. direction defaults to both; add_to_wg defaults to false."
    )]
    async fn wg_find_shortest_connection(
        &self,
        Parameters(parameters): Parameters<FindShortestConnectionParams>,
    ) -> Result<Json<ShortestConnectionResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgFindShortestConnection { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "List working graph edges sorted by source, predicate and target; filter by endpoint IRIs and predicates. Hidden edges are excluded unless include_hidden is true. Offset defaults to 0 and limit to 100 (maximum 1000)."
    )]
    async fn wg_get_edges(
        &self,
        Parameters(parameters): Parameters<GetEdgesParams>,
    ) -> Result<Json<GraphEdgesResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgGetEdges { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Apply a layout algorithm to the working graph, using the current node selection. Force layout runs in the background."
    )]
    async fn wg_layout(&self, Parameters(parameters): Parameters<LayoutParams>) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgLayout { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Undo the last supported working graph change; returns graph information and undo/redo availability."
    )]
    async fn wg_undo(&self) -> Result<Json<GraphHistoryResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgHistory { undo: true, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Redo the last undone working graph change; returns graph information and undo/redo availability."
    )]
    async fn wg_redo(&self) -> Result<Json<GraphHistoryResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgHistory { undo: false, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Export the working graph as SVG using the UI export and return file_name.")]
    async fn wg_export_svg(
        &self,
        Parameters(parameters): Parameters<GraphExportParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgExport {
                parameters,
                format: GraphExport::Svg,
                reply,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Export working graph nodes as CSV using the UI export and return file_name.")]
    async fn wg_export_nodes(
        &self,
        Parameters(parameters): Parameters<GraphExportParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgExport {
                parameters,
                format: GraphExport::Nodes,
                reply,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Export visible working graph edges as CSV using the UI export and return file_name.")]
    async fn wg_export_edges(
        &self,
        Parameters(parameters): Parameters<GraphExportParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgExport {
                parameters,
                format: GraphExport::Edges,
                reply,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    pub fn new(
        ui_tx: mpsc::Sender<UiCommand>,
        egui_ctx: egui::Context,
        dataset_profile: Arc<RwLock<DatasetProfile>>,
    ) -> Self {
        Self {
            ui_tx,
            egui_ctx,
            tool_router: Self::tool_router(),
            dataset_profile,
        }
    }
    #[tool(description = "Add RDF nodes to the working graph by IRI")]
    async fn wg_add_nodes(
        &self,
        Parameters(parameters): Parameters<NodeListParams>,
    ) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgAddNodes { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Remove working graph nodes using exactly one filter list: nodes_to_remove, nodes_to_keep, types_to_remove, types_to_keep, clusters_to_remove, or clusters_to_keep. A keep filter retains only matches; an empty request removes nothing. Returns the number of removed nodes."
    )]
    async fn wg_remove_nodes(
        &self,
        Parameters(parameters): Parameters<RemoveNodesParams>,
    ) -> Result<Json<usize>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgRemoveNodes { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Keep working graph components connected to at least one listed node, respecting hidden predicates. Returns the number of removed nodes."
    )]
    async fn wg_remove_unconnected(
        &self,
        Parameters(parameters): Parameters<RemoveUnconnectedParams>,
    ) -> Result<Json<usize>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgRemoveUnconnected { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Add all instances of an RDF type to the working graph, optionally filtered by data properties"
    )]
    async fn wg_add_type_instances(
        &self,
        Parameters(parameters): Parameters<AddTypeInstancesParams>,
    ) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgAddTypeInstances { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Replace the hidden RDF predicates used by working graph rendering and algorithms; an empty list shows all predicates"
    )]
    async fn wg_set_hidden_predicates(
        &self,
        Parameters(parameters): Parameters<SetHiddenPredicatesParams>,
    ) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgSetHiddenPredicates { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Expand working graph nodes by target types and directed predicates; empty lists mean all. recursive defaults to false (one level). Set recursive to true to follow matching relations transitively, including through already visible nodes. Hidden predicates and target type filters apply at every step; nonmatching nodes are not traversed. Cycles are handled and the configured visible node limit still applies."
    )]
    async fn wg_expand(&self, Parameters(parameters): Parameters<ExpandParams>) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgExpand { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Set working graph selection, highlighting, semantic zoom and viewport, and switch to the graph view"
    )]
    async fn wg_set_view(
        &self,
        Parameters(parameters): Parameters<SetViewParams>,
    ) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgSetView { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Get working graph counts, selected nodes, semantic zoom state, and highlight setting")]
    async fn wg_info(&self) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgInfo { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Remove all nodes and edges from the working graph")]
    async fn wg_clean(&self) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgClean { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Run a graph algorithm on the current working graph. page_rank follows edge direction; reverse_page_rank reverses edges for ranking. Return available statistics and suggestions; clustering also returns cluster counts and sizes (first 100 clusters, largest first). Clustering colors graph nodes by membership."
    )]
    async fn wg_run_algorithm(
        &self,
        Parameters(parameters): Parameters<AlgorithmParams>,
    ) -> Result<Json<RunAlgorithmResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgRunAlgorithm { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Show the number of rows and statistic kinds currently available for the working graph")]
    async fn statistics_info(&self) -> Result<Json<StatisticsInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::StatisticsInfo { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Return existing working graph statistic values, sorted highest or lowest first. Optional clustering_algorithm selects clustering_louvain or clustering_spectral for cluster_ids filtering or group_by: cluster. Cluster IDs are floats identifying categories, not scores. Empty cluster_ids means all. Grouping returns up to limit_per_cluster values per cluster; limit is the overall value budget, allocated in ascending cluster ID order. Statistics remain computed on the whole working graph, not within each cluster. Run missing algorithms with wg_run_algorithm first."
    )]
    async fn get_statistics_data(
        &self,
        Parameters(parameters): Parameters<GetStatisticsDataParams>,
    ) -> Result<Json<StatisticsDataResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::GetStatisticsData { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Export the current working graph statistics as CSV using the UI's columns and display settings. Run wg_run_algorithm first; returns the saved file path."
    )]
    async fn export_statistics_data(
        &self,
        Parameters(parameters): Parameters<GraphExportParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::ExportStatisticsData { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Read cluster counts and sizes for an existing clustering_algorithm (clustering_louvain or clustering_spectral). Clusters are sorted largest first, then by float cluster_id, with offset/limit pagination (default limit 100). Cluster IDs are categories valid only for this algorithm and working graph result. Run wg_run_algorithm first."
    )]
    async fn get_clustering_info(
        &self,
        Parameters(parameters): Parameters<GetClusteringInfoParams>,
    ) -> Result<Json<ClusteringInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::GetClusteringInfo { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Read node IRIs and float cluster IDs for an existing clustering_algorithm. Optional cluster_ids and nodes filters intersect; empty lists mean all. Members are sorted by IRI with offset/limit pagination (default limit 100). missing_nodes lists requested IRIs absent from the working graph. Query two nodes and compare their cluster IDs to check shared membership in this algorithm result. Does not change the UI."
    )]
    async fn get_cluster_members(
        &self,
        Parameters(parameters): Parameters<GetClusterMembersParams>,
    ) -> Result<Json<ClusterMembersResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::GetClusterMembers { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Clear calculated working graph statistics and reset statistics styling")]
    async fn wg_reset_statistics(&self) -> Result<Json<GraphInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::WgResetStatistics { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Get the active view, data language and relevant current selection without changing the UI. Use this to resolve references such as 'this node'."
    )]
    async fn get_view_context(&self) -> Result<Json<ViewContext>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::GetViewContext { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Switch the application to a display type")]
    async fn switch_display(
        &self,
        Parameters(parameters): Parameters<SwitchDisplayParams>,
    ) -> Result<Json<DisplayTypeName>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::SwitchDisplay {
                display_type: parameters.display_type,
                reply,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Add a local file to the current dataset and return summary statistics. Supported extensions: ttl, rdf, nt, trig, nq, jsonld, csv, json, xml, ndjson."
    )]
    async fn load_data(&self, Parameters(args): Parameters<LoadDataParams>) -> Result<Json<DatasetSummary>, McpError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::LoadData {
                parameters: args,
                reply: reply_tx,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        let profile = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;
        Ok(Json(profile.into()))
    }

    #[tool(
        description = "Recursively load supported RDF files from a local directory and return dataset summary statistics."
    )]
    async fn load_data_directory(
        &self,
        Parameters(parameters): Parameters<LoadDataDirectoryParams>,
    ) -> Result<Json<DatasetSummary>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::LoadDataDirectory { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        let profile = receiver
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;
        Ok(Json(profile.into()))
    }

    #[tool(
        description = "Load RDF from an HTTP(S) URL and return dataset summary statistics. Format defaults to turtle; local and private literal addresses are rejected."
    )]
    async fn load_data_from_url(
        &self,
        Parameters(parameters): Parameters<LoadDataFromUrlParams>,
    ) -> Result<Json<DatasetSummary>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::LoadDataFromUrl { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        let profile = receiver
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;
        Ok(Json(profile.into()))
    }

    #[tool(
        description = "Save the current dataset and supported app state to an RDFGlance project file. Existing files are not replaced unless overwrite is true."
    )]
    async fn save_project(
        &self,
        Parameters(parameters): Parameters<SaveProjectParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::SaveProject { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Load an RDFGlance project file. If dataset data is already loaded, set replace_current to true to replace it."
    )]
    async fn load_project(
        &self,
        Parameters(parameters): Parameters<LoadProjectParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::LoadProject { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Clear the current dataset and its derived views")]
    async fn reset_data(&self) -> Result<Json<DatasetProfile>, McpError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::ResetData { reply: reply_tx })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        let profile = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;
        Ok(Json(profile))
    }

    #[tool(description = "Get the current dataset profile, optionally omitting type data properties")]
    async fn get_dataset_profile(
        &self,
        Parameters(parameters): Parameters<DatasetProfileParams>,
    ) -> Result<Json<DatasetProfile>, McpError> {
        let profile = self
            .dataset_profile
            .read()
            .map_err(|_| McpError::internal_error("Dataset profile lock is poisoned", None))?;

        let mut profile = profile.clone();
        if !parameters.include_data_properties {
            for type_profile in &mut profile.types {
                type_profile.properties = None;
            }
        }
        Ok(Json(profile))
    }

    #[tool(description = "Get the profile of one type by its stored prefixed IRI, optionally omitting data properties")]
    async fn get_type_info(
        &self,
        Parameters(parameters): Parameters<TypeInfoParams>,
    ) -> Result<Json<TypeProfile>, McpError> {
        let profile = self
            .dataset_profile
            .read()
            .map_err(|_| McpError::internal_error("Dataset profile lock is poisoned", None))?;
        let mut type_profile = profile
            .types
            .iter()
            .find(|type_profile| type_profile.iri == parameters.type_iri)
            .cloned()
            .ok_or_else(|| McpError::invalid_params(format!("Type not found: {}", parameters.type_iri), None))?;
        if !parameters.include_data_properties {
            type_profile.properties = None;
        }
        Ok(Json(type_profile))
    }

    #[tool(
        description = "Find shortest directed paths between RDF types using reference relationships derived from observed instance data, not RDFS/OWL domain or range. Returns at most max_paths paths; paths_truncated reports omitted equally short paths."
    )]
    async fn find_shortest_type_paths(
        &self,
        Parameters(parameters): Parameters<FindShortestTypePathsParams>,
    ) -> Result<Json<FindShortestTypePathsResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::FindShortestTypePaths { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Return a map of dataset prefixes to their full IRIs")]
    async fn get_prefixes(&self) -> Result<Json<BTreeMap<String, String>>, McpError> {
        let (reply_tx, reply_rx) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::GetPrefixes { reply: reply_tx })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();

        let prefixes = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;
        Ok(Json(prefixes))
    }

    #[tool(
        description = "Save a PNG screenshot of the current application viewport or its visible main content to a local file path"
    )]
    async fn take_screen_shot(
        &self,
        Parameters(parameters): Parameters<TakeScreenShotParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply_tx, mut reply_rx) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::TakeScreenShot {
                parameters,
                reply: reply_tx,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();

        let mut repaint_interval = tokio::time::interval(std::time::Duration::from_millis(16));
        repaint_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let response = loop {
            tokio::select! {
                response = &mut reply_rx => break response,
                _ = repaint_interval.tick() => self.egui_ctx.request_repaint(),
            }
        };
        let path = response
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;
        Ok(Json(path))
    }

    #[tool(
        description = "Show type instances from the dataset or working graph in the table; optionally filter data properties and dataset-wide reference degrees, then sort by a property or degree."
    )]
    async fn show_type_instances(
        &self,
        Parameters(args): Parameters<ShowTypeInstancesParams>,
    ) -> Result<Json<InstanceQueryResult>, McpError> {
        let (reply_tx, reply_rx) = oneshot::channel();

        // Send command to egui thread
        self.ui_tx
            .send(UiCommand::ShowTypeInstances {
                parameters: args,
                reply: reply_tx,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;

        // Wake up egui
        self.egui_ctx.request_repaint();

        // Wait asynchronously for UI response
        let result = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?;

        let result = result.map_err(|e| McpError::internal_error(e, None))?;

        Ok(Json(result))
    }

    #[tool(
        description = "Get a range of rows from the most recently shown type instances. The range is [from, to), limited to 100 rows. The IRI column is always included. Omit columns to return all properties, or pass an empty list to return only IRIs. Select properties by column name or full IRI."
    )]
    async fn get_type_instance_range(
        &self,
        Parameters(args): Parameters<GetTypeInstanceRangeParams>,
    ) -> Result<Json<InstanceQueryRangeResult>, McpError> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.ui_tx
            .send(UiCommand::GetTypeInstanceRange {
                parameters: args,
                reply: reply_tx,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;

        self.egui_ctx.request_repaint();

        let result = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?;
        let result = result.map_err(|error| McpError::internal_error(error, None))?;

        Ok(Json(result))
    }

    #[tool(
        description = "Read the selected type-instance table's type IRI, filtered and total row counts, selected node IRI, and visible columns without changing the UI. Fails if no type is selected."
    )]
    async fn type_instance_info(&self) -> Result<Json<TypeInstanceInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::TypeInstanceInfo { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Export the currently selected type instance table to a CSV file and return the saved path. Exports all filtered rows and visible property columns using the current display settings."
    )]
    async fn type_instances_export(
        &self,
        Parameters(parameters): Parameters<TypeInstancesExportParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::TypeInstancesExport {
                file_name: parameters.file_name,
                reply,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Calculate value statistics for a data property in the currently selected type-instance table, using its filtered rows."
    )]
    async fn type_instances_value_statistics(
        &self,
        Parameters(parameters): Parameters<TypeInstancesValueStatisticsParams>,
    ) -> Result<Json<TypeInstancesValueStatistics>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::TypeInstancesValueStatistics {
                data_property: parameters.data_property,
                reply,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Run a Visual Query using prefixed or full IRIs and optionally aggregate its joined rows using aggregation. Each query node supports instance_iris, data-property and dataset-wide degree filters, references, and ordered property/degree sorting; set not_exists for negated references. visible_predicates selects data columns (empty means all); show_iri includes @id and defaults to true for types without properties. Use table_idx and predicate (@id for IRI) to identify aggregation input columns. Old per-table aggregations are not supported."
    )]
    async fn query_run(
        &self,
        Parameters(parameters): Parameters<VisualQueryRunParams>,
    ) -> Result<Json<VisualQueryRunResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::QueryRun { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Aggregate the existing joined Visual Query rows without rerunning the query. Supports group_by, aggregates, HAVING filters and ordered result-column sorting. Replaces the previous aggregation result."
    )]
    async fn query_run_aggregate(
        &self,
        Parameters(parameters): Parameters<VisualQueryAggregationSpec>,
    ) -> Result<Json<VisualQueryAggregationResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::QueryRunAggregate { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Get the current Visual Query, joined result layout and row count, and aggregation result layout and row count if available."
    )]
    async fn query_info(&self) -> Result<Json<VisualQueryInfo>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::QueryInfo { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Reset the current Visual Query and discard its result")]
    async fn query_reset(&self) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::QueryReset { reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Export the joined Visual Query result as CSV. Set use_aggregation_result to true to export the aggregation result instead; errors if unavailable."
    )]
    async fn query_export(
        &self,
        Parameters(parameters): Parameters<QueryExportParams>,
    ) -> Result<Json<String>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::QueryExport {
                file_name: parameters.file_name,
                use_aggregation_result: parameters.use_aggregation_result,
                reply,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(
        description = "Get a Visual Query result range [from, to), limited to 100 rows. By default reads joined rows: omit columns for visible columns or pass [] for all. Set use_aggregation_result to true to read grouped rows and aggregation_columns; columns selection is not supported for grouped rows. Errors if aggregation is unavailable."
    )]
    async fn query_get_range(
        &self,
        Parameters(parameters): Parameters<VisualQueryRangeParams>,
    ) -> Result<Json<VisualQueryRangeResult>, McpError> {
        let (reply, receiver) = oneshot::channel();
        self.ui_tx
            .send(UiCommand::QueryGetRange { parameters, reply })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;
        self.egui_ctx.request_repaint();
        Ok(Json(
            receiver
                .await
                .map_err(|_| McpError::internal_error("egui did not respond", None))?
                .map_err(|error| McpError::internal_error(error, None))?,
        ))
    }

    #[tool(description = "Show the RDF node with the given IRI in the browse view")]
    async fn show_node(&self, Parameters(args): Parameters<ShowNodeParams>) -> Result<Json<String>, McpError> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.ui_tx
            .send(UiCommand::ShowNode {
                parameters: args,
                reply: reply_tx,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;

        self.egui_ctx.request_repaint();

        let iri = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;

        Ok(Json(iri))
    }

    #[tool(
        description = "Search literals and selected stored RDF IRI categories; only literal matches appear in the browse view"
    )]
    async fn search(
        &self,
        Parameters(args): Parameters<SearchParams>,
    ) -> Result<Json<Vec<SearchNodeResult>>, McpError> {
        if !args.search_literals && !args.search_type_iris && !args.search_predicate_iris && !args.search_instance_iris
        {
            return Err(McpError::invalid_params("Select at least one search category", None));
        }
        let (reply_tx, reply_rx) = oneshot::channel();

        self.ui_tx
            .send(UiCommand::Search {
                parameters: args,
                reply: reply_tx,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;

        self.egui_ctx.request_repaint();

        let results = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;

        Ok(Json(results))
    }

    #[tool(
        description = "Get RDF types, properties and their value types, references, reverse references, and node flags for one or more node IRIs"
    )]
    async fn get_node_info(
        &self,
        Parameters(args): Parameters<GetNodeInfoParams>,
    ) -> Result<Json<Vec<NodeInfo>>, McpError> {
        let (reply_tx, reply_rx) = oneshot::channel();

        self.ui_tx
            .send(UiCommand::GetNodeInfo {
                parameters: args,
                reply: reply_tx,
            })
            .await
            .map_err(|_| McpError::internal_error("egui application is no longer running", None))?;

        self.egui_ctx.request_repaint();

        let nodes = reply_rx
            .await
            .map_err(|_| McpError::internal_error("egui did not respond", None))?
            .map_err(|error| McpError::internal_error(error, None))?;

        Ok(Json(nodes))
    }
}

#[tool_handler]
impl ServerHandler for MyMcpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_resources()
                .enable_resources_subscribe()
                .enable_resources_list_changed()
                .build(),
        )
        .with_server_info(Implementation::new(env!("CARGO_PKG_NAME"), env!("CARGO_PKG_VERSION")))
        .with_instructions(include_str!("mcp-instructions.md"))
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, McpError> {
        Ok(ListResourcesResult::with_all_items(vec![
            Resource::new(DATASET_PROFILE_RESOURCE_URI, "dataset-profile")
                .with_title("Current dataset profile")
                .with_description("Mapped TypeInstanceIndex for the dataset currently loaded in RDFGlance")
                .with_mime_type("application/json"),
        ]))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, McpError> {
        if request.uri != DATASET_PROFILE_RESOURCE_URI {
            return Err(McpError::invalid_params(
                format!("Unknown resource URI: {}", request.uri),
                None,
            ));
        }

        let profile = self
            .dataset_profile
            .read()
            .map_err(|_| McpError::internal_error("Dataset profile lock is poisoned", None))?;
        let json = serde_json::to_string_pretty(&*profile)
            .map_err(|error| McpError::internal_error(error.to_string(), None))?;
        let contents = ResourceContents::text(json, DATASET_PROFILE_RESOURCE_URI).with_mime_type("application/json");
        Ok(ReadResourceResult::new(vec![contents]).into())
    }
}
