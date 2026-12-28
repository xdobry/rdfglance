use eframe::Storage;
use egui::Ui;
use rdf_analytics::domain::{
    type_index::{TypeData, ValueTypes},
    visual_query::{
        DegreeFilter as QueryDegreeFilter, GroupedResultColumn, HavingFilter, HavingOperator, PredicateFilter,
        QueryAggregation, QueryReference, ResultAggregate, ResultColumn, TableQuery, VisualQuery, node_degree,
        query_instances_for_table_query,
    },
};
use rdf_glance::domain::{
    LabelContext, RdfData, SearchResult,
    graph_model::short_iri,
    type_index::{ColumnDesc, InstanceView, TypeInstanceIndexView},
    visual_query::{FilterEvaluator, TableQueryView, VisualQueryView},
};
use rdf_glance::uistate::actions::NodeAction;
use rdf_glance::{
    IriIndex,
    uistate::{DisplayType, ImportFormat},
};
use rdf_glance::{
    RdfGlanceApp,
    uistate::{DataLoading, SystemMessage, events::AppEvent},
};
use rmcp::schemars::JsonSchema;
use serde::Serialize;
use std::{
    collections::BTreeMap,
    net::IpAddr,
    path::Path,
    sync::{Arc, RwLock, atomic::Ordering},
};
use tokio::sync::{mpsc::Receiver, oneshot};

use crate::mcp::{
    DegreeDirection, DegreeFilter, DegreeOperator, DisplayTypeName, GetTypeInstanceRangeParams, InstanceScope,
    InstanceSort, LoadProjectParams, SaveProjectParams, SortOrder, TakeScreenShotParams, UiCommand, UrlDataFormat,
};
use crate::tool_api::{
    DatasetProfile, Filter, InstanceQueryRangeResult, InstanceQueryResult, NodeInfo, NodePropertyInfo,
    NodeReferenceInfo, NumericValueStatistics, PredicateProfile, SearchNodeResult, SearchResultKind,
    TypeInstanceColumn, TypeInstanceInfo, TypeInstancesValueStatistics, ValueFrequency, VisualQueryAggregateColumn,
    VisualQueryAggregationResult, VisualQueryAggregationSpec, VisualQueryColumn, VisualQueryGroupColumn,
    VisualQueryHavingOperator, VisualQueryInfo, VisualQueryRangeParams, VisualQueryRangeResult,
    VisualQueryResultAggregate, VisualQueryRunParams, VisualQueryRunResult, VisualQuerySort, VisualQuerySpec,
    dataset_profile_from_index,
};

pub struct RdfGlanceMcpApp {
    ui_rx: Receiver<UiCommand>,
    my_app: RdfGlanceApp,
    dataset_profile: Arc<RwLock<DatasetProfile>>,
    pending_load: Option<(oneshot::Sender<Result<DatasetProfile, String>>, Arc<DataLoading>)>,
    visual_query_spec: Option<VisualQuerySpec>,
    pending_screenshots: Vec<(TakeScreenShotParams, oneshot::Sender<Result<String, String>>)>,
}

struct PropertyColumn {
    name: String,
    iri: String,
    predicate_index: IriIndex,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ViewContext {
    pub view: DisplayTypeName,
    #[schemars(
        description = "Selected RDF data language, not the application interface language; null when unavailable."
    )]
    pub data_language: Option<String>,
    #[schemars(
        description = "Selection relevant to the active view. Missing fields mean no selection or not applicable."
    )]
    pub context: ViewSelection,
}

#[derive(Debug, Default, Serialize, JsonSchema)]
pub struct ViewSelection {
    #[schemars(description = "Node currently shown in Browse, when present.")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_node: Option<String>,
    #[schemars(description = "Focused working graph node, when present; not necessarily the only selected node.")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focused_node: Option<String>,
    #[schemars(
        description = "Selected working graph node IRIs, including the focused node; empty when none are selected. Not a viewport visibility list."
    )]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_nodes: Option<Vec<String>>,
    #[schemars(description = "Selected type IRI in Table, Meta Graph, or Visual Query, when present.")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected_type: Option<String>,
}

fn view_context(app: &RdfGlanceApp) -> Result<ViewContext, String> {
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let data_language = data
        .node_data
        .get_language(app.ui_state.display_language)
        .map(str::to_string);
    let mut context = ViewSelection::default();
    let view = match app.display_type {
        DisplayType::Browse => {
            context.current_node = app
                .current_iri
                .and_then(|index| data.node_data.get_node_by_index(index).map(|(iri, _)| iri.to_string()));
            DisplayTypeName::Browse
        }
        DisplayType::Graph => {
            let nodes = app
                .visible_nodes
                .nodes
                .read()
                .map_err(|_| "graph nodes lock is poisoned")?;
            let mut selected = Vec::new();
            for node in nodes.iter() {
                if app.ui_state.selected_node == Some(node.node_index)
                    || app.ui_state.selected_nodes.contains(&node.node_index)
                {
                    let iri = data
                        .node_data
                        .get_node_by_index(node.node_index)
                        .ok_or("graph node is unavailable")?
                        .0
                        .to_string();
                    if app.ui_state.selected_node == Some(node.node_index) {
                        context.focused_node = Some(iri.clone());
                    }
                    selected.push(iri);
                }
            }
            selected.sort();
            context.selected_nodes = Some(selected);
            DisplayTypeName::Graph
        }
        DisplayType::Table => {
            context.selected_type = app
                .type_index
                .selected_type
                .and_then(|index| data.node_data.get_type(index).map(str::to_string));
            DisplayTypeName::Table
        }
        DisplayType::MetaGraph => {
            context.selected_type = app
                .ui_state
                .selected_node
                .filter(|index| app.meta_nodes.get_pos(*index).is_some())
                .and_then(|index| data.node_data.get_type(index).map(str::to_string));
            DisplayTypeName::MetaGraph
        }
        DisplayType::VisualQuery => {
            context.selected_type = app
                .ui_state
                .visual_query
                .selected_type_iri
                .and_then(|index| data.node_data.get_type(index).map(str::to_string));
            DisplayTypeName::VisualQuery
        }
        DisplayType::Prefixes => DisplayTypeName::Prefixes,
        DisplayType::Configuration => DisplayTypeName::Configuration,
        DisplayType::Statistics => DisplayTypeName::Statistics,
        DisplayType::ReferenceResolver => DisplayTypeName::ReferenceResolver,
    };
    Ok(ViewContext {
        view,
        data_language,
        context,
    })
}

fn validate_remote_data_url(value: &str) -> Result<(), String> {
    let url = url::Url::parse(value).map_err(|error| format!("invalid URL: {error}"))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err("URL scheme must be http or https".to_string());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err("URL must not contain credentials".to_string());
    }
    let host = url.host_str().ok_or_else(|| "URL must include a host".to_string())?;
    if host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host.to_ascii_lowercase().ends_with(".local")
    {
        return Err("local hosts cannot be loaded by this tool".to_string());
    }
    let ip_literal = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(address) = ip_literal.parse::<IpAddr>()
        && !is_public_ip(address)
    {
        return Err("private or local IP addresses cannot be loaded by this tool".to_string());
    }
    Ok(())
}

fn is_public_ip(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            let [first, second, third, _] = address.octets();
            !address.is_private()
                && !address.is_loopback()
                && !address.is_link_local()
                && !address.is_broadcast()
                && !address.is_unspecified()
                && !address.is_multicast()
                && !(first == 100 && (64..=127).contains(&second))
                && !(first == 192 && second == 0 && third == 0)
                && !(first == 192 && second == 0 && third == 2)
                && !(first == 198 && (second == 18 || second == 19))
                && !(first == 198 && second == 51 && third == 100)
                && !(first == 203 && second == 0 && third == 113)
                && first < 240
        }
        IpAddr::V6(address) => {
            if let Some(mapped) = address.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(mapped));
            }
            let segments = address.segments();
            !address.is_loopback()
                && !address.is_unspecified()
                && !address.is_multicast()
                && segments[0] & 0xfe00 != 0xfc00
                && segments[0] & 0xffc0 != 0xfe80
                && segments[0] & 0xe000 == 0x2000
        }
    }
}

fn save_project_file(app: &RdfGlanceApp, parameters: SaveProjectParams) -> Result<String, String> {
    let path = Path::new(&parameters.file_name);
    if path.exists() && !parameters.overwrite {
        return Err(format!(
            "project file already exists: {}; set overwrite to true to replace it",
            parameters.file_name
        ));
    }
    app.store(path)
        .map_err(|error| format!("could not save project '{}': {error}", parameters.file_name))?;
    Ok(parameters.file_name)
}

fn load_project_file(
    app: &mut RdfGlanceApp,
    parameters: LoadProjectParams,
    dataset_profile: &Arc<RwLock<DatasetProfile>>,
    visual_query_spec: &mut Option<VisualQuerySpec>,
) -> Result<String, String> {
    let path = Path::new(&parameters.file_name);
    if !path.is_file() {
        return Err(format!("project file not found: {}", parameters.file_name));
    }
    let has_loaded_data = !app
        .rdf_data
        .read()
        .map_err(|_| "dataset lock is poisoned")?
        .node_data
        .is_empty();
    if has_loaded_data && !parameters.replace_current {
        return Err("a dataset is already loaded; set replace_current to true to replace it".to_string());
    }

    app.try_load_project(path, false)
        .map_err(|error| format!("could not load project '{}': {error}", parameters.file_name))?;
    let profile = {
        let rdf_data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
        dataset_profile_from_index(&rdf_data, &app.type_index.type_instance_index, &app.visualization_style)
    };
    *dataset_profile
        .write()
        .map_err(|_| "dataset profile lock is poisoned")? = profile;
    *visual_query_spec = None;
    let file_name: Box<str> = parameters.file_name.clone().into_boxed_str();
    if !app
        .persistent_data
        .last_projects
        .iter()
        .any(|existing| existing == &file_name)
    {
        app.persistent_data.last_projects.push(file_name);
    }
    Ok(parameters.file_name)
}

impl RdfGlanceMcpApp {
    pub fn new(
        storage: Option<&dyn Storage>,
        args: Vec<String>,
        ui_rx: Receiver<UiCommand>,
        dataset_profile: Arc<RwLock<DatasetProfile>>,
    ) -> Self {
        let my_app = RdfGlanceApp::new(storage, args);

        Self {
            ui_rx,
            my_app,
            dataset_profile,
            pending_load: None,
            visual_query_spec: None,
            pending_screenshots: Vec::new(),
        }
    }

    fn start_data_load(
        &mut self,
        reply: oneshot::Sender<Result<DatasetProfile, String>>,
        start: impl FnOnce(&mut RdfGlanceApp),
    ) {
        if self.my_app.load_handle.is_some() || self.my_app.data_loading.is_some() {
            let _ = reply.send(Err("loading is already in progress".to_string()));
            return;
        }
        if self.my_app.system_message.has_message() {
            let _ = reply.send(Err("dismiss the current application message before loading".to_string()));
            return;
        }
        start(&mut self.my_app);
        if let Some(loading) = &self.my_app.data_loading {
            self.pending_load = Some((reply, Arc::clone(loading)));
        } else {
            let _ = reply.send(Err("loading could not be started".to_string()));
        }
    }

    fn process_mcp_commands(&mut self, ctx: &egui::Context) {
        while self.my_app.load_handle.is_none() && self.my_app.data_loading.is_none() {
            let Ok(command) = self.ui_rx.try_recv() else { break };
            match command {
                UiCommand::WgGetNodes { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::get_nodes(&self.my_app, &parameters));
                }
                UiCommand::WgFindNodes { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::find_nodes(&self.my_app, &parameters));
                }
                UiCommand::WgFindShortestConnection { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::find_shortest_connection(
                        &mut self.my_app,
                        parameters,
                    ));
                }
                UiCommand::WgGetEdges { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::get_edges(&self.my_app, &parameters));
                }
                UiCommand::WgLayout { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::layout(&mut self.my_app, parameters));
                }
                UiCommand::WgHistory { undo, reply } => {
                    let _ = reply.send(crate::working_graph::history(&mut self.my_app, undo));
                }
                UiCommand::WgExport {
                    parameters,
                    format,
                    reply,
                } => {
                    let _ = reply.send(crate::working_graph::export(&self.my_app, parameters, format));
                }
                UiCommand::WgAddNodes { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::add_nodes(&mut self.my_app, parameters));
                }
                UiCommand::WgRemoveNodes { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::remove_nodes(&mut self.my_app, parameters));
                }
                UiCommand::WgRemoveUnconnected { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::remove_unconnected(&mut self.my_app, parameters));
                }
                UiCommand::FindShortestTypePaths { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::find_shortest_type_paths(&self.my_app, parameters));
                }
                UiCommand::WgAddTypeInstances { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::add_type_instances(&mut self.my_app, parameters));
                }
                UiCommand::WgSetHiddenPredicates { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::set_hidden_predicates(
                        &mut self.my_app,
                        parameters,
                    ));
                }
                UiCommand::WgSetView { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::set_view(&mut self.my_app, parameters));
                }
                UiCommand::WgExpand { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::expand(&mut self.my_app, parameters));
                }
                UiCommand::WgInfo { reply } => {
                    let _ = reply.send(crate::working_graph::info(&self.my_app));
                }
                UiCommand::WgClean { reply } => {
                    let _ = reply.send(crate::working_graph::clean(&mut self.my_app));
                }
                UiCommand::WgRunAlgorithm { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::run_algorithm(&mut self.my_app, parameters));
                }
                UiCommand::StatisticsInfo { reply } => {
                    let _ = reply.send(crate::working_graph::statistics_info(&self.my_app));
                }
                UiCommand::GetStatisticsData { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::get_statistics_data(&self.my_app, parameters));
                }
                UiCommand::ExportStatisticsData { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::export_statistics_data(&self.my_app, parameters));
                }
                UiCommand::GetClusteringInfo { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::get_clustering_info(&self.my_app, parameters));
                }
                UiCommand::GetClusterMembers { parameters, reply } => {
                    let _ = reply.send(crate::working_graph::get_cluster_members(&self.my_app, parameters));
                }
                UiCommand::WgResetStatistics { reply } => {
                    let _ = reply.send(crate::working_graph::reset_statistics(&mut self.my_app));
                }
                UiCommand::GetViewContext { reply } => {
                    let _ = reply.send(view_context(&self.my_app));
                }
                UiCommand::SwitchDisplay { display_type, reply } => {
                    self.my_app.display_type = match display_type {
                        crate::mcp::DisplayTypeName::Browse => DisplayType::Browse,
                        crate::mcp::DisplayTypeName::Graph => DisplayType::Graph,
                        crate::mcp::DisplayTypeName::Table => DisplayType::Table,
                        crate::mcp::DisplayTypeName::Prefixes => DisplayType::Prefixes,
                        crate::mcp::DisplayTypeName::Configuration => DisplayType::Configuration,
                        crate::mcp::DisplayTypeName::MetaGraph => DisplayType::MetaGraph,
                        crate::mcp::DisplayTypeName::Statistics => DisplayType::Statistics,
                        crate::mcp::DisplayTypeName::VisualQuery => DisplayType::VisualQuery,
                        crate::mcp::DisplayTypeName::ReferenceResolver => DisplayType::ReferenceResolver,
                    };
                    let _ = reply.send(Ok(display_type));
                }
                UiCommand::LoadData { parameters, reply } => {
                    if self.my_app.load_handle.is_some() || self.my_app.data_loading.is_some() {
                        let _ = reply.send(Err("loading is already in progress".to_string()));
                    } else if self.my_app.system_message.has_message() {
                        let _ = reply.send(Err("dismiss the current application message before loading".to_string()));
                    } else if !std::path::Path::new(&parameters.file).is_file() {
                        let _ = reply.send(Err(format!("file not found: {}", parameters.file)));
                    } else {
                        self.my_app.load_ttl(&parameters.file, false);
                        if let Some(loading) = &self.my_app.data_loading {
                            self.pending_load = Some((reply, Arc::clone(loading)));
                        } else {
                            let _ = reply.send(Err("loading could not be started".to_string()));
                        }
                    }
                }
                UiCommand::LoadDataDirectory { parameters, reply } => {
                    if !Path::new(&parameters.directory).is_dir() {
                        let _ = reply.send(Err(format!("directory not found: {}", parameters.directory)));
                    } else {
                        let directory = parameters.directory;
                        self.start_data_load(reply, move |app| app.load_ttl_dir(&directory));
                    }
                }
                UiCommand::LoadDataFromUrl { parameters, reply } => {
                    if let Err(error) = validate_remote_data_url(&parameters.url) {
                        let _ = reply.send(Err(error));
                        continue;
                    }
                    let format = match parameters.format {
                        UrlDataFormat::Turtle => ImportFormat::Turtle,
                        UrlDataFormat::RdfXml => ImportFormat::RdfXml,
                        UrlDataFormat::NTriples => ImportFormat::NTriples,
                    };
                    let url = parameters.url;
                    self.start_data_load(reply, move |app| app.load_ttl_from_url(&url, format, false));
                }
                UiCommand::SaveProject { parameters, reply } => {
                    let _ = reply.send(save_project_file(&self.my_app, parameters));
                }
                UiCommand::LoadProject { parameters, reply } => {
                    let result = load_project_file(
                        &mut self.my_app,
                        parameters,
                        &self.dataset_profile,
                        &mut self.visual_query_spec,
                    );
                    let _ = reply.send(result);
                }
                UiCommand::ResetData { reply } => {
                    let result = reset_data(&mut self.my_app, &self.dataset_profile);
                    if result.is_ok() {
                        self.visual_query_spec = None;
                    }
                    let _ = reply.send(result);
                }
                UiCommand::ShowTypeInstances { parameters, reply } => {
                    let rdf_data = match self.my_app.rdf_data.read() {
                        Ok(rdf_data) => rdf_data,
                        Err(_) => {
                            let _ = reply.send(Err("no data lock".to_string()));
                            continue;
                        }
                    };
                    let Some(type_index) = rdf_data
                        .node_data
                        .indexers
                        .type_indexer
                        .get_index_opt(&parameters.type_name)
                    else {
                        let _ = reply.send(Err(format!(
                            "no type with name {} found. Consult resource again",
                            parameters.type_name
                        )));
                        continue;
                    };
                    let Some(type_data) = self.my_app.type_index.type_instance_index.types.get(&type_index) else {
                        let _ = reply.send(Err(format!("no instances found for type {}", parameters.type_name)));
                        continue;
                    };
                    let Some(instance_view) = self.my_app.type_index.instance_views.get(&type_index) else {
                        let _ = reply.send(Err(format!("no instances found for type {}", parameters.type_name)));
                        continue;
                    };
                    let working_instances = match parameters.scope {
                        InstanceScope::Dataset => None,
                        InstanceScope::WorkingGraph => {
                            let nodes = match self.my_app.visible_nodes.nodes.read() {
                                Ok(nodes) => nodes,
                                Err(_) => {
                                    let _ = reply.send(Err("graph nodes lock is poisoned".to_string()));
                                    continue;
                                }
                            };
                            Some(
                                nodes
                                    .iter()
                                    .filter_map(|node| {
                                        let (_, object) = rdf_data.node_data.get_node_by_index(node.node_index)?;
                                        object.types.contains(&type_index).then_some(node.node_index)
                                    })
                                    .collect::<Vec<_>>(),
                            )
                        }
                    };
                    let instances = match select_type_instances(
                        instance_view,
                        type_data,
                        working_instances.as_deref().unwrap_or(&type_data.instances),
                        &rdf_data,
                        &parameters.filters,
                        &parameters.degree_filters,
                        parameters.sort_by.as_ref(),
                        self.my_app.ui_state.display_language,
                    ) {
                        Ok(instances) => instances,
                        Err(error) => {
                            let _ = reply.send(Err(error));
                            continue;
                        }
                    };
                    let count = instances.len();
                    let columns = type_property_columns(type_data, &rdf_data);
                    let result_columns = columns.iter().map(|column| column.name.clone()).collect();
                    drop(rdf_data);
                    self.my_app
                        .queue_node_action(NodeAction::ShowTypeInstances(type_index, instances));
                    let _ = reply.send(Ok(InstanceQueryResult {
                        columns: result_columns,
                        count,
                    }));
                }
                UiCommand::GetTypeInstanceRange { parameters, reply } => {
                    let rdf_data = match self.my_app.rdf_data.read() {
                        Ok(rdf_data) => rdf_data,
                        Err(_) => {
                            let _ = reply.send(Err("no data lock".to_string()));
                            continue;
                        }
                    };
                    let result = instance_query_range(&self.my_app.type_index, &rdf_data, &parameters);
                    let _ = reply.send(result);
                }
                UiCommand::TypeInstanceInfo { reply } => {
                    let result = self
                        .my_app
                        .rdf_data
                        .read()
                        .map_err(|_| "dataset lock is poisoned".to_string())
                        .and_then(|rdf_data| type_instance_info(&self.my_app.type_index, &rdf_data));
                    let _ = reply.send(result);
                }
                UiCommand::TypeInstancesExport { file_name, reply } => {
                    let _ = reply.send(self.export_type_instances(&file_name));
                }
                UiCommand::TypeInstancesValueStatistics { data_property, reply } => {
                    let _ = reply.send(self.type_instances_value_statistics(&data_property));
                }
                UiCommand::QueryRun { parameters, reply } => {
                    let result = self.run_visual_query(parameters, ctx.content_rect().width());
                    let _ = reply.send(result);
                }
                UiCommand::QueryRunAggregate { parameters, reply } => {
                    let _ = reply.send(self.run_visual_query_aggregation(parameters));
                }
                UiCommand::QueryInfo { reply } => {
                    let _ = reply.send(self.visual_query_info());
                }
                UiCommand::QueryReset { reply } => {
                    self.my_app.visual_query.clean();
                    self.visual_query_spec = None;
                    let _ = reply.send(Ok("Visual Query reset".to_string()));
                }
                UiCommand::QueryExport {
                    file_name,
                    use_aggregation_result,
                    reply,
                } => {
                    let _ = reply.send(self.export_visual_query(&file_name, use_aggregation_result));
                }
                UiCommand::QueryGetRange { parameters, reply } => {
                    let _ = reply.send(self.visual_query_range(&parameters));
                }
                UiCommand::ShowNode { parameters, reply } => {
                    let rdf_data = match self.my_app.rdf_data.read() {
                        Ok(rdf_data) => rdf_data,
                        Err(_) => {
                            let _ = reply.send(Err("no data lock".to_string()));
                            continue;
                        }
                    };
                    let Some(node_index) = resolve_node_index(&rdf_data, &parameters.iri) else {
                        let _ = reply.send(Err(format!("no node with IRI {} found", parameters.iri)));
                        continue;
                    };
                    let Some((node_iri, _)) = rdf_data.node_data.get_node_by_index(node_index) else {
                        let _ = reply.send(Err(format!("no node with IRI {} found", parameters.iri)));
                        continue;
                    };
                    let node_iri = node_iri.to_string();
                    drop(rdf_data);
                    self.my_app.queue_node_action(NodeAction::BrowseNode(node_index));
                    let _ = reply.send(Ok(node_iri));
                }
                UiCommand::GetNodeInfo { parameters, reply } => {
                    let rdf_data = match self.my_app.rdf_data.read() {
                        Ok(rdf_data) => rdf_data,
                        Err(_) => {
                            let _ = reply.send(Err("no data lock".to_string()));
                            continue;
                        }
                    };
                    let result = parameters
                        .node_iris
                        .iter()
                        .map(|iri| node_info(&rdf_data, iri))
                        .collect();
                    let _ = reply.send(result);
                }
                UiCommand::Search { parameters, reply } => {
                    let rdf_data = match self.my_app.rdf_data.read() {
                        Ok(rdf_data) => rdf_data,
                        Err(_) => {
                            let _ = reply.send(Err("no data lock".to_string()));
                            continue;
                        }
                    };
                    let result = search_results(&self.my_app, &rdf_data, &parameters);
                    drop(rdf_data);

                    match result {
                        Ok(matches) => {
                            if parameters.search_literals {
                                self.my_app.search_string = parameters.search_text;
                                self.my_app.search_case_sensitive = true;
                                self.my_app.search_results = matches.iter().filter_map(|(_, result)| *result).collect();
                                self.my_app.display_type = DisplayType::Browse;
                            }
                            let _ = reply.send(Ok(matches.into_iter().map(|(result, _)| result).collect()));
                        }
                        Err(error) => {
                            let _ = reply.send(Err(error));
                        }
                    }
                }
                UiCommand::GetPrefixes { reply } => {
                    let prefixes = self
                        .my_app
                        .rdf_data
                        .read()
                        .map(|rdf_data| {
                            rdf_data
                                .prefix_manager
                                .prefixes
                                .iter()
                                .map(|(full_iri, prefix)| (prefix.to_string(), full_iri.to_string()))
                                .collect::<BTreeMap<_, _>>()
                        })
                        .map_err(|_| "no data lock".to_string());
                    let _ = reply.send(prefixes);
                }
                UiCommand::TakeScreenShot { parameters, reply } => {
                    self.pending_screenshots.push((parameters, reply));
                }
            }
        }
    }
}

fn screenshot_pixels(
    screenshot: &egui::ColorImage,
    rect: Option<egui::Rect>,
    pixels_per_point: f32,
) -> Result<(Vec<u8>, u32, u32), String> {
    let [width, height] = screenshot.size;
    let (left, top, right, bottom) = if let Some(rect) = rect {
        if !rect.is_finite() || !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
            return Err("invalid screenshot content bounds".to_string());
        }
        (
            (rect.min.x * pixels_per_point).floor().clamp(0.0, width as f32) as usize,
            (rect.min.y * pixels_per_point).floor().clamp(0.0, height as f32) as usize,
            (rect.max.x * pixels_per_point).ceil().clamp(0.0, width as f32) as usize,
            (rect.max.y * pixels_per_point).ceil().clamp(0.0, height as f32) as usize,
        )
    } else {
        (0, 0, width, height)
    };
    if right <= left || bottom <= top {
        return Err("screenshot content is not visible".to_string());
    }
    let mut rgba = Vec::with_capacity((right - left) * (bottom - top) * 4);
    for row in top..bottom {
        for pixel in &screenshot.pixels[row * width + left..row * width + right] {
            rgba.extend_from_slice(&pixel.to_srgba_unmultiplied());
        }
    }
    Ok((rgba, (right - left) as u32, (bottom - top) as u32))
}

#[derive(Clone)]
struct QueryValueColumn {
    info: VisualQueryColumn,
    source: QueryValueSource,
}

#[derive(Clone, Copy)]
enum QueryValueSource {
    Node {
        table_index: usize,
        predicate_index: Option<IriIndex>,
    },
    Aggregation {
        aggregation_index: usize,
    },
}

enum QuerySort {
    Iri {
        table_idx: usize,
        is_asc: bool,
    },
    Degree {
        table_idx: usize,
        direction: DegreeDirection,
        predicate: Option<IriIndex>,
        is_asc: bool,
    },
    Instance {
        table_idx: usize,
        predicate: IriIndex,
        value_type: ValueTypes,
        is_asc: bool,
    },
}

impl RdfGlanceMcpApp {
    fn run_visual_query(
        &mut self,
        parameters: VisualQueryRunParams,
        viewport_width: f32,
    ) -> Result<VisualQueryRunResult, String> {
        let rdf_data = self.my_app.rdf_data.read().map_err(|_| "no data lock".to_string())?;
        let mut visual_query = VisualQueryView::default();
        let mut root = build_visual_query(
            &parameters.query,
            &self.my_app.type_index.type_instance_index,
            &mut visual_query,
            &rdf_data,
        )?;
        let (tables_per_row, aggregations_per_row) = root.refresh_table_data();

        rdf_glance::ui::visual_query::layout_query_tree(viewport_width, &mut root, &mut visual_query.table_views);

        let root_type = root.type_iri;
        let root_type_data = self
            .my_app
            .type_index
            .type_instance_index
            .types
            .get(&root_type)
            .ok_or_else(|| format!("no instance data for query type {root_type}"))?;
        let matching_instances = query_instances_for_table_query(root_type_data, &root, &rdf_data.node_data);
        let (instances, aggregated_values) = root.compute_instances(&rdf_data.node_data, &matching_instances);
        visual_query.selected_table = Some(root.id);
        visual_query.query.tables_pro_row = tables_per_row;
        visual_query.query.aggregations_pro_row = aggregations_per_row;
        visual_query.query.set_joined_rows(instances, aggregated_values);
        visual_query.query.root_table = Some(root);
        let root_table = visual_query
            .query
            .root_table
            .as_ref()
            .ok_or_else(|| "no Visual Query exists; query_run must be used first".to_string())?;
        let mut sorting = Vec::new();
        collect_query_sorting(
            &parameters.query,
            root_table,
            &visual_query.query,
            &self.my_app.type_index.type_instance_index,
            &rdf_data,
            &mut sorting,
        )?;
        for sort in sorting.into_iter().rev() {
            match sort {
                QuerySort::Iri { table_idx, is_asc } => {
                    visual_query.query.sort_iri(table_idx, &rdf_data.node_data, is_asc)
                }
                QuerySort::Degree {
                    table_idx,
                    direction,
                    predicate,
                    is_asc,
                } => visual_query
                    .query
                    .sort_degree(table_idx, direction, predicate, &rdf_data.node_data, is_asc),
                QuerySort::Instance {
                    table_idx,
                    predicate,
                    value_type,
                    is_asc,
                } => visual_query.query.sort_instances(
                    table_idx,
                    predicate,
                    &rdf_data.node_data,
                    value_type,
                    is_asc,
                    self.my_app.ui_state.display_language,
                ),
            }
        }

        if let Some(aggregation) = &parameters.aggregation {
            run_grouping(&mut visual_query, aggregation, &rdf_data, &self.my_app)?;
        }
        let selected_columns = query_value_columns(&visual_query, &rdf_data, true)?;
        let columns = selected_columns
            .iter()
            .map(|column| column.info.clone())
            .collect::<Vec<_>>();
        let row_count = visual_query.query.len();
        let aggregation_result = grouped_result_layout(&visual_query.query, &rdf_data)?;
        let state = &mut self.my_app.ui_state.visual_query;
        state.show_grouped_results = aggregation_result.is_some();
        state.grouping_error = None;
        state.grouped_scroll_pos = 0.0;
        state.grouped_scroll_drag = None;
        state.grouped_column_widths.clear();
        state.grouped_column_resize = None;
        state.grouped_column_menu = None;
        self.my_app.visual_query = visual_query;
        self.my_app.ui_state.visual_query.selected_type_iri = Some(root_type);
        self.my_app.display_type = DisplayType::VisualQuery;
        self.visual_query_spec = Some(parameters.query);
        Ok(VisualQueryRunResult {
            row_count,
            columns,
            aggregation_result,
        })
    }

    fn run_visual_query_aggregation(
        &mut self,
        parameters: VisualQueryAggregationSpec,
    ) -> Result<VisualQueryAggregationResult, String> {
        if self.visual_query_spec.is_none() {
            return Err("no Visual Query exists; query_run must be used first".to_string());
        }
        let rdf_data = self.my_app.rdf_data.read().map_err(|_| "no data lock".to_string())?;
        run_grouping_with_context(
            &mut self.my_app.visual_query,
            &parameters,
            &rdf_data,
            &self.my_app.type_index.type_instance_index,
            self.my_app.ui_state.display_language,
        )?;
        let layout = grouped_result_layout(&self.my_app.visual_query.query, &rdf_data)?
            .ok_or_else(|| "aggregation result is unavailable".to_string())?;
        let state = &mut self.my_app.ui_state.visual_query;
        state.show_grouped_results = true;
        state.grouping_error = None;
        state.grouped_scroll_pos = 0.0;
        state.grouped_scroll_drag = None;
        state.grouped_column_widths.clear();
        state.grouped_column_resize = None;
        state.grouped_column_menu = None;
        Ok(layout)
    }

    fn visual_query_info(&self) -> Result<VisualQueryInfo, String> {
        let query = self
            .visual_query_spec
            .clone()
            .ok_or_else(|| "no Visual Query exists; query_run must be used first".to_string())?;
        let rdf_data = self.my_app.rdf_data.read().map_err(|_| "no data lock".to_string())?;
        let columns = query_value_columns(&self.my_app.visual_query, &rdf_data, true)?
            .into_iter()
            .map(|column| column.info)
            .collect();
        Ok(VisualQueryInfo {
            row_count: self.my_app.visual_query.query.len(),
            columns,
            query,
            aggregation_result: grouped_result_layout(&self.my_app.visual_query.query, &rdf_data)?,
        })
    }

    fn visual_query_range(&self, parameters: &VisualQueryRangeParams) -> Result<VisualQueryRangeResult, String> {
        if parameters.to < parameters.from {
            return Err("to must be greater than or equal to from".to_string());
        }
        if self.visual_query_spec.is_none() {
            return Err("no Visual Query exists; query_run must be used first".to_string());
        }
        let rdf_data = self.my_app.rdf_data.read().map_err(|_| "no data lock".to_string())?;
        if parameters.use_aggregation_result {
            if parameters.columns.as_ref().is_some_and(|columns| !columns.is_empty()) {
                return Err("columns selection is not supported for aggregation results".to_string());
            }
            let result = self
                .my_app
                .visual_query
                .query
                .grouped_result
                .as_ref()
                .ok_or_else(|| "no aggregation result exists; run query_run_aggregate first".to_string())?;
            let layout = grouped_result_layout(&self.my_app.visual_query.query, &rdf_data)?
                .ok_or_else(|| "no aggregation result exists".to_string())?;
            let from = parameters.from.min(result.rows.len());
            let to = parameters
                .to
                .min(parameters.from.saturating_add(100))
                .min(result.rows.len());
            let rows = result.rows[from..to]
                .iter()
                .map(|row| {
                    row.iter()
                        .map(|value| {
                            rdf_glance::integration::visual_query::grouped_value_text(value, &rdf_data.node_data)
                                .into_owned()
                        })
                        .collect()
                })
                .collect();
            return Ok(VisualQueryRangeResult {
                columns: Vec::new(),
                aggregation_columns: Some(layout.columns),
                rows,
            });
        }
        let columns = match &parameters.columns {
            None => query_value_columns(&self.my_app.visual_query, &rdf_data, true)?,
            Some(requested) => {
                let all_columns = query_value_columns(&self.my_app.visual_query, &rdf_data, false)?;
                select_query_columns(&all_columns, requested, &rdf_data)?
            }
        };
        let row_count = self.my_app.visual_query.query.len();
        let from = parameters.from.min(row_count);
        let to = parameters.to.min(parameters.from.saturating_add(100)).min(row_count);
        let rows = query_rows(&self.my_app, &rdf_data.node_data, &columns, from, to)?;
        Ok(VisualQueryRangeResult {
            columns: columns.into_iter().map(|column| column.info).collect(),
            aggregation_columns: None,
            rows,
        })
    }

    fn export_type_instances(&self, file_name: &str) -> Result<String, String> {
        let type_index = &self.my_app.type_index;
        let selected_type = type_index
            .selected_type
            .ok_or_else(|| "no type is currently selected".to_string())?;
        let instance_view = type_index
            .instance_views
            .get(&selected_type)
            .ok_or_else(|| "the selected type has no table view".to_string())?;
        let rdf_data = self.my_app.rdf_data.read().map_err(|_| "no data lock".to_string())?;
        let mut writer = csv::Writer::from_path(file_name)
            .map_err(|error| format!("could not create type instances CSV file '{file_name}': {error}"))?;
        rdf_glance::ui::table_view::export_csv_writer(
            instance_view,
            &rdf_data,
            &mut writer,
            self.my_app.persistent_data.config_data.iri_display,
            self.my_app.ui_state.display_language,
        )
        .map_err(|error| format!("could not export type instances CSV to '{file_name}': {error}"))?;
        Ok(file_name.to_string())
    }

    fn type_instances_value_statistics(&self, data_property: &str) -> Result<TypeInstancesValueStatistics, String> {
        let type_index = self
            .my_app
            .type_index
            .selected_type
            .ok_or_else(|| "no type is currently selected".to_string())?;
        let type_data = self
            .my_app
            .type_index
            .type_instance_index
            .types
            .get(&type_index)
            .ok_or_else(|| "the selected type has no instance data".to_string())?;
        let rdf_data = self.my_app.rdf_data.read().map_err(|_| "no data lock".to_string())?;
        let predicate_index = rdf_data
            .node_data
            .indexers
            .predicate_indexer
            .get_index_opt(data_property)
            .filter(|predicate| type_data.properties.contains_key(predicate))
            .ok_or_else(|| format!("data property {data_property} does not exist in the current type instances"))?;
        let type_data_view = self
            .my_app
            .type_index
            .instance_views
            .get(&type_index)
            .ok_or_else(|| "the selected type has no instance data".to_string())?;
        let statistics = type_data_view.calculate_value_statistics(&type_data, predicate_index, &rdf_data.node_data);
        let most_frequent_values = statistics
            .most_frequent_values
            .into_iter()
            .filter_map(|(value_index, count)| {
                rdf_data
                    .node_data
                    .indexers
                    .short_literal_indexer
                    .index_to_str(value_index)
                    .map(|value| ValueFrequency {
                        value: value.to_string(),
                        count,
                    })
            })
            .collect();
        Ok(TypeInstancesValueStatistics {
            count: statistics.count,
            missing: statistics.missing,
            most_frequent_values,
            num_statistic: statistics.num_statistic.map(|statistics| NumericValueStatistics {
                max: statistics.max,
                count: statistics.count,
                min: statistics.min,
                avg: statistics.avg,
                sum: statistics.sum,
            }),
        })
    }

    fn export_visual_query(&self, file_name: &str, use_aggregation_result: bool) -> Result<String, String> {
        if self.visual_query_spec.is_none() {
            return Err("no Visual Query exists; query_run must be used first".to_string());
        }
        if use_aggregation_result && self.my_app.visual_query.query.grouped_result.is_none() {
            return Err("no aggregation result exists; run query_run_aggregate first".to_string());
        }
        let rdf_data = self.my_app.rdf_data.read().map_err(|_| "no data lock".to_string())?;
        let mut writer = csv::Writer::from_path(file_name)
            .map_err(|error| format!("could not create Visual Query CSV file '{file_name}': {error}"))?;
        let label_context = LabelContext::new(
            self.my_app.ui_state.display_language,
            self.my_app.persistent_data.config_data.iri_display,
            &rdf_data.prefix_manager,
        );
        self.my_app
            .visual_query
            .export_displayed_csv(&mut writer, &rdf_data.node_data, &label_context, use_aggregation_result)
            .map_err(|error| format!("could not export Visual Query CSV to '{file_name}': {error}"))?;
        Ok(file_name.to_string())
    }
}

fn grouping_column(
    column: &VisualQueryGroupColumn,
    query: &VisualQuery,
    rdf_data: &RdfData,
) -> Result<ResultColumn, String> {
    let table = query
        .root_table
        .as_ref()
        .and_then(|root| root.iter_tables().take(query.tables_pro_row).nth(column.table_idx))
        .ok_or_else(|| format!("unknown joined table index {}", column.table_idx))?;
    if column.predicate == "@id" {
        Ok(ResultColumn::Iri(table.id))
    } else {
        Ok(ResultColumn::Property {
            table: table.id,
            predicate: resolve_query_predicate(&column.predicate, rdf_data)?,
        })
    }
}

fn grouping_aggregate(
    aggregate: &VisualQueryResultAggregate,
    query: &VisualQuery,
    rdf_data: &RdfData,
) -> Result<ResultAggregate, String> {
    use VisualQueryResultAggregate as A;
    Ok(match aggregate {
        A::CountRows => ResultAggregate::CountRows,
        A::Count { column } => ResultAggregate::Count(grouping_column(column, query, rdf_data)?),
        A::CountDistinct { column } => ResultAggregate::CountDistinct(grouping_column(column, query, rdf_data)?),
        A::Sum { column } => ResultAggregate::Sum(grouping_column(column, query, rdf_data)?),
        A::Avg { column } => ResultAggregate::Avg(grouping_column(column, query, rdf_data)?),
        A::Min { column } => ResultAggregate::Min(grouping_column(column, query, rdf_data)?),
        A::Max { column } => ResultAggregate::Max(grouping_column(column, query, rdf_data)?),
    })
}

fn run_grouping(
    view: &mut VisualQueryView,
    spec: &VisualQueryAggregationSpec,
    data: &RdfData,
    app: &RdfGlanceApp,
) -> Result<(), String> {
    run_grouping_with_context(
        view,
        spec,
        data,
        &app.type_index.type_instance_index,
        app.ui_state.display_language,
    )
}

fn run_grouping_with_context(
    view: &mut VisualQueryView,
    spec: &VisualQueryAggregationSpec,
    data: &RdfData,
    type_index: &rdf_analytics::domain::type_index::TypeInstanceIndex,
    language: rdf_glance::domain::LangIndex,
) -> Result<(), String> {
    let query = &mut view.query;
    let group_by = spec
        .group_by
        .iter()
        .map(|column| grouping_column(column, query, data))
        .collect::<Result<Vec<_>, _>>()?;
    let aggregates = spec
        .aggregates
        .iter()
        .map(|aggregate| grouping_aggregate(aggregate, query, data))
        .collect::<Result<Vec<_>, _>>()?;
    let column_count = group_by.len() + aggregates.len();
    if let Some(sort) = spec.sorting.iter().find(|sort| sort.column >= column_count) {
        return Err(format!("aggregation sort column {} is out of range", sort.column));
    }
    let having = spec
        .having
        .iter()
        .map(|filter| HavingFilter {
            aggregate_index: filter.aggregate_index,
            operator: match filter.operator {
                VisualQueryHavingOperator::Eq => HavingOperator::Eq,
                VisualQueryHavingOperator::Ne => HavingOperator::Ne,
                VisualQueryHavingOperator::Lt => HavingOperator::Lt,
                VisualQueryHavingOperator::Lte => HavingOperator::Lte,
                VisualQueryHavingOperator::Gt => HavingOperator::Gt,
                VisualQueryHavingOperator::Gte => HavingOperator::Gte,
            },
            value: filter.value.clone(),
        })
        .collect();
    let previous = query.grouping.replace(QueryAggregation {
        group_by,
        aggregates,
        having,
    });
    if let Err(error) = query.run_grouping(&data.node_data, type_index, &data.prefix_manager, language) {
        query.grouping = previous;
        return Err(error);
    }
    let result = query.grouped_result.as_mut().expect("successful grouping has a result");
    for sort in spec.sorting.iter().rev() {
        rdf_glance::ui::visual_query_grouping::sort_grouped_result(
            result,
            sort.column,
            matches!(sort.order, SortOrder::Asc),
            &data.node_data,
        );
    }
    Ok(())
}

fn grouped_result_layout(query: &VisualQuery, data: &RdfData) -> Result<Option<VisualQueryAggregationResult>, String> {
    let Some(result) = &query.grouped_result else {
        return Ok(None);
    };
    let root = query.root_table.as_ref().ok_or("aggregation result has no query")?;
    let column_info = |column: ResultColumn| -> Result<VisualQueryGroupColumn, String> {
        let (id, predicate) = match column {
            ResultColumn::Iri(id) => (id, "@id".to_string()),
            ResultColumn::Property { table, predicate } => {
                let iri = data
                    .node_data
                    .get_predicate(predicate)
                    .ok_or("invalid aggregation predicate")?;
                (table, data.prefix_manager.get_prefixed(iri))
            }
        };
        let table_idx = root
            .iter_tables()
            .take(query.tables_pro_row)
            .position(|table| table.id == id)
            .ok_or("aggregation result refers to an unavailable table")?;
        Ok(VisualQueryGroupColumn { table_idx, predicate })
    };
    let aggregate_info = |aggregate: ResultAggregate| -> Result<VisualQueryResultAggregate, String> {
        use VisualQueryResultAggregate as A;
        Ok(match aggregate {
            ResultAggregate::CountRows => A::CountRows,
            ResultAggregate::Count(column) => A::Count {
                column: column_info(column)?,
            },
            ResultAggregate::CountDistinct(column) => A::CountDistinct {
                column: column_info(column)?,
            },
            ResultAggregate::Sum(column) => A::Sum {
                column: column_info(column)?,
            },
            ResultAggregate::Avg(column) => A::Avg {
                column: column_info(column)?,
            },
            ResultAggregate::Min(column) => A::Min {
                column: column_info(column)?,
            },
            ResultAggregate::Max(column) => A::Max {
                column: column_info(column)?,
            },
        })
    };
    let columns = result
        .columns
        .iter()
        .map(|column| {
            Ok(match *column {
                GroupedResultColumn::GroupKey(column) => VisualQueryAggregateColumn::GroupKey {
                    column: column_info(column)?,
                },
                GroupedResultColumn::Aggregate(aggregate) => VisualQueryAggregateColumn::Aggregate {
                    aggregate: aggregate_info(aggregate)?,
                },
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(Some(VisualQueryAggregationResult {
        row_count: result.rows.len(),
        columns,
    }))
}

fn build_visual_query(
    spec: &VisualQuerySpec,
    type_index: &rdf_analytics::domain::type_index::TypeInstanceIndex,
    visual_query: &mut VisualQueryView,
    rdf_data: &RdfData,
) -> Result<TableQuery, String> {
    let type_index_value = resolve_query_type(spec.type_iri.as_str(), rdf_data)?;
    let type_data = type_index
        .types
        .get(&type_index_value)
        .ok_or_else(|| format!("no instances found for type {}", spec.type_iri))?;

    let instance_iris = spec
        .instance_iris
        .as_ref()
        .map(|iris| -> Result<std::collections::HashSet<IriIndex>, String> {
            let mut indices = std::collections::HashSet::new();
            for iri in iris {
                if let Some(index) = resolve_node_index(rdf_data, iri) {
                    indices.insert(index);
                }
            }
            Ok(indices)
        })
        .transpose()?;

    let predicate_filters = spec
        .predicate_filters
        .iter()
        .map(|filter| {
            let predicate_index = resolve_query_predicate(&filter.predicate_iri, rdf_data)?;
            if !type_data.properties.contains_key(&predicate_index) {
                return Err(format!(
                    "predicate {} is not a property of type {}",
                    filter.predicate_iri, spec.type_iri
                ));
            }
            Ok(PredicateFilter {
                predicate_iri: predicate_index,
                filter_type: filter.filter_type,
                filter_value: filter.filter_value.clone(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let degree_filters = spec
        .degree_filters
        .iter()
        .map(|filter| {
            Ok(QueryDegreeFilter {
                direction: filter.direction,
                predicate: resolve_degree_predicate(rdf_data, filter.predicate.as_deref())?,
                operator: filter.operator,
                value: filter.value,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    let visible_predicate_indices = spec
        .visible_predicates
        .iter()
        .map(|predicate_iri| {
            let predicate_index = resolve_query_predicate(predicate_iri, rdf_data)?;
            if !type_data.properties.contains_key(&predicate_index) {
                return Err(format!(
                    "predicate {} is not a property of type {}",
                    predicate_iri, spec.type_iri
                ));
            }
            Ok(predicate_index)
        })
        .collect::<Result<std::collections::HashSet<_>, String>>()?;
    for sort in &spec.sorting {
        match sort {
            VisualQuerySort::Column((predicate_iri, _))
            | VisualQuerySort::Key(InstanceSort::Property {
                predicate: predicate_iri,
                ..
            }) => {
                if predicate_iri == "@id" {
                    continue;
                }
                let predicate_index = resolve_query_predicate(predicate_iri, rdf_data)?;
                if !type_data.properties.contains_key(&predicate_index) {
                    return Err(format!(
                        "sort predicate {} is not a property of type {}",
                        predicate_iri, spec.type_iri
                    ));
                }
            }
            VisualQuerySort::Key(InstanceSort::Degree { predicate, .. }) => {
                resolve_degree_predicate(rdf_data, predicate.as_deref())?;
            }
        }
    }

    let mut references = Vec::with_capacity(spec.references.len());
    for reference in &spec.references {
        if reference.not_exists {
            validate_existence_query(&reference.table_query)?;
        }
        let predicate_index = resolve_query_predicate(&reference.predicate, rdf_data)?;
        let target_type = resolve_query_type(&reference.table_query.type_iri, rdf_data)?;
        let reference_types = if reference.is_outgoing {
            &type_data.references
        } else {
            &type_data.rev_references
        };
        let characteristics = reference_types.get(&predicate_index).ok_or_else(|| {
            let direction = if reference.is_outgoing { "outgoing" } else { "incoming" };
            format!(
                "predicate {} is not an {direction} reference for type {}",
                reference.predicate, spec.type_iri
            )
        })?;
        if !characteristics.types.contains(&target_type) {
            return Err(format!(
                "predicate {} does not reference type {} from type {}",
                reference.predicate, reference.table_query.type_iri, spec.type_iri
            ));
        }
        references.push(QueryReference {
            predicate: predicate_index,
            table_query: build_visual_query(&reference.table_query, type_index, visual_query, rdf_data)?,
            is_outgoing: reference.is_outgoing,
            not_exists: reference.not_exists,
        });
    }

    let mut predicates_with_iris = type_data
        .properties
        .keys()
        .copied()
        .map(|predicate_index| {
            let predicate_iri = rdf_data
                .node_data
                .get_predicate(predicate_index)
                .ok_or_else(|| format!("invalid predicate index {predicate_index}"))?;
            Ok((prefixed_iri(rdf_data, predicate_iri)?, predicate_index))
        })
        .collect::<Result<Vec<_>, String>>()?;
    predicates_with_iris.sort_by(|left, right| left.0.cmp(&right.0));
    let visible_predicates = predicates_with_iris
        .into_iter()
        .map(|(_, predicate_index)| ColumnDesc {
            predicate_index,
            width: 120.0,
            visible: spec.visible_predicates.is_empty() || visible_predicate_indices.contains(&predicate_index),
        })
        .collect();
    let table_id = visual_query.allocate_table_id();
    visual_query.table_views.insert(
        table_id,
        TableQueryView {
            show_iri: spec.show_iri.unwrap_or_else(|| type_data.properties.is_empty()),
            visible_predicates,
            ..Default::default()
        },
    );

    Ok(TableQuery {
        id: table_id,
        type_iri: type_index_value,
        instance_iris,
        predicate_filters,
        degree_filters,
        references,
        ..Default::default()
    })
}

fn validate_existence_query(spec: &VisualQuerySpec) -> Result<(), String> {
    if !spec.sorting.is_empty() {
        return Err("sorting is not supported inside a not_exists query".to_string());
    }
    for reference in &spec.references {
        validate_existence_query(&reference.table_query)?;
    }
    Ok(())
}

fn collect_query_sorting(
    spec: &VisualQuerySpec,
    table: &TableQuery,
    query: &VisualQuery,
    type_index: &rdf_analytics::domain::type_index::TypeInstanceIndex,
    rdf_data: &RdfData,
    sorting: &mut Vec<QuerySort>,
) -> Result<(), String> {
    for sort in &spec.sorting {
        let (predicate_iri, is_asc) = match sort {
            VisualQuerySort::Column((predicate, is_asc)) => (predicate, *is_asc),
            VisualQuerySort::Key(InstanceSort::Property { predicate, order }) => {
                (predicate, matches!(order, SortOrder::Asc))
            }
            VisualQuerySort::Key(InstanceSort::Degree {
                direction,
                predicate,
                order,
            }) => {
                if table.row_index >= query.tables_pro_row {
                    return Err(format!(
                        "cannot sort table {} by degree because it has no instance column",
                        table.row_index
                    ));
                }
                sorting.push(QuerySort::Degree {
                    table_idx: table.row_index,
                    direction: *direction,
                    predicate: resolve_degree_predicate(rdf_data, predicate.as_deref())?,
                    is_asc: matches!(order, SortOrder::Asc),
                });
                continue;
            }
        };
        if predicate_iri == "@id" {
            if table.row_index >= query.tables_pro_row {
                return Err(format!(
                    "cannot sort table {} by IRI because it has no instance column",
                    table.row_index
                ));
            }
            sorting.push(QuerySort::Iri {
                table_idx: table.row_index,
                is_asc,
            });
            continue;
        }
        let predicate_index = resolve_query_predicate(predicate_iri, rdf_data)?;
        if table.row_index >= query.tables_pro_row {
            return Err(format!(
                "cannot sort table {} because it has no instance column",
                table.row_index
            ));
        }
        let value_type = query.value_type(table.row_index, predicate_index, type_index);
        sorting.push(QuerySort::Instance {
            table_idx: table.row_index,
            predicate: predicate_index,
            value_type,
            is_asc,
        });
    }
    for (reference_spec, reference_table) in spec.references.iter().zip(&table.references) {
        if reference_spec.not_exists {
            continue;
        }
        collect_query_sorting(
            &reference_spec.table_query,
            &reference_table.table_query,
            query,
            type_index,
            rdf_data,
            sorting,
        )?;
    }
    Ok(())
}

fn resolve_query_type(type_iri: &str, rdf_data: &RdfData) -> Result<IriIndex, String> {
    let prefixed_iri = rdf_data.prefix_manager.get_prefixed(type_iri);
    let full_iri = rdf_data
        .prefix_manager
        .get_full_opt(type_iri)
        .unwrap_or_else(|| type_iri.into());
    rdf_data
        .node_data
        .indexers
        .type_indexer
        .get_index_opt(type_iri)
        .or_else(|| rdf_data.node_data.indexers.type_indexer.get_index_opt(&prefixed_iri))
        .or_else(|| rdf_data.node_data.indexers.type_indexer.get_index_opt(&full_iri))
        .ok_or_else(|| format!("no type with IRI {type_iri} found"))
}

fn resolve_query_predicate(predicate_iri: &str, rdf_data: &RdfData) -> Result<IriIndex, String> {
    let prefixed_iri = rdf_data.prefix_manager.get_prefixed(predicate_iri);
    let full_iri = rdf_data
        .prefix_manager
        .get_full_opt(predicate_iri)
        .unwrap_or_else(|| predicate_iri.into());
    rdf_data
        .node_data
        .indexers
        .predicate_indexer
        .get_index_opt(predicate_iri)
        .or_else(|| {
            rdf_data
                .node_data
                .indexers
                .predicate_indexer
                .get_index_opt(&prefixed_iri)
        })
        .or_else(|| rdf_data.node_data.indexers.predicate_indexer.get_index_opt(&full_iri))
        .ok_or_else(|| format!("no predicate with IRI {predicate_iri} found"))
}

fn prefixed_iri(rdf_data: &RdfData, iri: &str) -> Result<String, String> {
    Ok(rdf_data.prefix_manager.get_prefixed(iri))
}

fn query_value_columns(
    visual_query: &VisualQueryView,
    rdf_data: &RdfData,
    visible_only: bool,
) -> Result<Vec<QueryValueColumn>, String> {
    use rdf_glance::integration::visual_query::VisualQueryColumnKind;

    if visual_query.query.root_table.is_none() {
        return Err("no Visual Query exists; query_run must be used first".to_string());
    }

    visual_query
        .result_columns(!visible_only)
        .into_iter()
        .map(|column| {
            let type_iri = rdf_data
                .node_data
                .get_type(column.type_iri)
                .ok_or_else(|| format!("invalid type index {}", column.type_iri))?;
            let (predicate_index, aggregation) = match column.kind {
                VisualQueryColumnKind::Iri => (None, None),
                VisualQueryColumnKind::Property(predicate) => (Some(predicate), None),
                VisualQueryColumnKind::Aggregation(predicate, aggregation) => (Some(predicate), Some(aggregation)),
            };
            let predicate = if let Some(index) = predicate_index {
                let iri = rdf_data
                    .node_data
                    .get_predicate(index)
                    .ok_or_else(|| format!("invalid predicate index {index}"))?;
                prefixed_iri(rdf_data, iri)?
            } else {
                "@id".to_string()
            };
            Ok(QueryValueColumn {
                info: VisualQueryColumn {
                    predicate,
                    type_iri: prefixed_iri(rdf_data, type_iri)?,
                    aggregation,
                    table_idx: column.table_idx,
                },
                source: if aggregation.is_some() {
                    QueryValueSource::Aggregation {
                        aggregation_index: column.source_index,
                    }
                } else {
                    QueryValueSource::Node {
                        table_index: column.source_index,
                        predicate_index,
                    }
                },
            })
        })
        .collect()
}

fn select_query_columns(
    available: &[QueryValueColumn],
    requested: &[VisualQueryColumn],
    rdf_data: &RdfData,
) -> Result<Vec<QueryValueColumn>, String> {
    if requested.is_empty() {
        return Ok(available.to_vec());
    }
    for column in requested {
        let predicate = rdf_data.prefix_manager.get_prefixed(&column.predicate);
        let type_iri = rdf_data.prefix_manager.get_prefixed(&column.type_iri);
        if !available.iter().any(|available_column| {
            available_column.info.predicate == predicate
                && available_column.info.type_iri == type_iri
                && available_column.info.aggregation == column.aggregation
                && available_column.info.table_idx == column.table_idx
        }) {
            return Err(format!(
                "unknown Visual Query column ({}, {}, {:?}, table {})",
                column.type_iri, column.predicate, column.aggregation, column.table_idx
            ));
        }
    }
    Ok(available
        .iter()
        .filter(|available_column| {
            requested.iter().any(|requested| {
                rdf_data.prefix_manager.get_prefixed(&requested.predicate) == available_column.info.predicate
                    && rdf_data.prefix_manager.get_prefixed(&requested.type_iri) == available_column.info.type_iri
                    && requested.aggregation == available_column.info.aggregation
                    && requested.table_idx == available_column.info.table_idx
            })
        })
        .cloned()
        .collect())
}

fn query_rows(
    app: &RdfGlanceApp,
    node_data: &rdf_glance::domain::NodeData,
    columns: &[QueryValueColumn],
    from: usize,
    to: usize,
) -> Result<Vec<Vec<String>>, String> {
    let mut rows = Vec::with_capacity(to.saturating_sub(from));
    for row_index in from..to {
        rows.push(query_row(app, node_data, columns, row_index)?);
    }
    Ok(rows)
}

fn query_row(
    app: &RdfGlanceApp,
    node_data: &rdf_glance::domain::NodeData,
    columns: &[QueryValueColumn],
    row_index: usize,
) -> Result<Vec<String>, String> {
    let query = &app.visual_query.query;
    let mut row = Vec::with_capacity(columns.len());
    for column in columns {
        let value = match column.source {
            QueryValueSource::Node {
                table_index,
                predicate_index,
            } => {
                if query.tables_pro_row == 0 {
                    return Err("Visual Query has node columns but no instance rows".to_string());
                }
                let index = row_index
                    .checked_mul(query.tables_pro_row)
                    .and_then(|offset| offset.checked_add(table_index))
                    .ok_or_else(|| "Visual Query row index overflow".to_string())?;
                let node_index = *query
                    .instances
                    .get(index)
                    .ok_or_else(|| format!("Visual Query result is missing row {row_index}"))?;
                match (node_data.get_node_by_index(node_index), predicate_index) {
                    (Some((iri, _)), None) => iri.to_string(),
                    (Some((_, node)), Some(predicate)) => node
                        .get_property(predicate, app.ui_state.display_language)
                        .map(|literal| literal.as_str_ref(&node_data.indexers).to_string())
                        .unwrap_or_default(),
                    (None, _) => String::new(),
                }
            }
            QueryValueSource::Aggregation { aggregation_index } => {
                if query.aggregations_pro_row == 0 {
                    return Err("Visual Query has aggregation columns but no aggregation rows".to_string());
                }
                let index = row_index
                    .checked_mul(query.aggregations_pro_row)
                    .and_then(|offset| offset.checked_add(aggregation_index))
                    .ok_or_else(|| "Visual Query aggregation index overflow".to_string())?;
                query
                    .aggregated_values
                    .get(index)
                    .ok_or_else(|| format!("Visual Query result is missing aggregation row {row_index}"))?
                    .to_display_str(&node_data.indexers)
                    .to_string()
            }
        };
        row.push(value);
    }
    Ok(row)
}

fn reset_data(app: &mut RdfGlanceApp, dataset_profile: &RwLock<DatasetProfile>) -> Result<DatasetProfile, String> {
    if app.load_handle.is_some() || app.data_loading.is_some() {
        return Err("cannot reset data while loading is in progress".to_string());
    }
    let mut profile = dataset_profile
        .write()
        .map_err(|_| "dataset profile lock is poisoned".to_string())?;
    app.clean_data();
    app.statistics_data = None;
    *profile = DatasetProfile::default();
    Ok(profile.clone())
}

fn node_info(rdf_data: &RdfData, requested_iri: &str) -> Result<NodeInfo, String> {
    let node_index =
        resolve_node_index(rdf_data, requested_iri).ok_or_else(|| format!("no node with IRI {requested_iri} found"))?;
    let (iri, node) = rdf_data
        .node_data
        .get_node_by_index(node_index)
        .ok_or_else(|| format!("node with IRI {requested_iri} is unavailable"))?;

    let types = node
        .types
        .iter()
        .map(|type_index| {
            rdf_data
                .node_data
                .get_type(*type_index)
                .map(str::to_string)
                .ok_or_else(|| format!("node {iri} has an invalid type index {type_index}"))
        })
        .collect::<Result<Vec<_>, _>>()?;

    let properties = node
        .properties
        .iter()
        .map(|(predicate_index, literal)| {
            let predicate = rdf_data
                .node_data
                .get_predicate(*predicate_index)
                .ok_or_else(|| format!("node {iri} has an invalid predicate index {predicate_index}"))?;
            let datatype = match literal {
                rdf_glance::domain::Literal::TypedString(datatype_index, _) => Some(
                    rdf_data
                        .node_data
                        .indexers
                        .datatype_indexer
                        .index_to_str(*datatype_index as IriIndex)
                        .ok_or_else(|| format!("node {iri} has an invalid datatype index {datatype_index}"))?
                        .to_string(),
                ),
                _ => None,
            };
            Ok(NodePropertyInfo {
                predicate: predicate.to_string(),
                value: literal.as_str_ref(&rdf_data.node_data.indexers).to_string(),
                datatype,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;

    Ok(NodeInfo {
        iri: iri.to_string(),
        types,
        properties,
        references: node_reference_infos(&rdf_data.node_data, &node.references, iri)?,
        reverse_references: node_reference_infos(&rdf_data.node_data, &node.reverse_references, iri)?,
        is_blank_node: node.is_blank_node,
        has_subject: node.has_subject,
    })
}

fn iri_label(app: &RdfGlanceApp, rdf_data: &RdfData, iri: &str) -> String {
    let node_data = &rdf_data.node_data;
    node_data
        .get_node(iri)
        .and_then(|node| {
            node.node_label_opt(
                &app.visualization_style,
                app.ui_state.display_language,
                &node_data.indexers,
            )
            .or_else(|| {
                node.get_property(0, app.ui_state.display_language)
                    .map(|value| value.as_str_ref(&node_data.indexers))
            })
            .or_else(|| {
                node.properties.iter().find_map(|(predicate, value)| {
                    (*predicate == 0 && !matches!(value, rdf_glance::domain::Literal::NoValue()))
                        .then(|| value.as_str_ref(&node_data.indexers))
                })
            })
        })
        .unwrap_or_else(|| short_iri(iri))
        .to_string()
}

fn search_results(
    app: &RdfGlanceApp,
    rdf_data: &RdfData,
    parameters: &crate::mcp::SearchParams,
) -> Result<Vec<(SearchNodeResult, Option<SearchResult>)>, String> {
    let mut candidates = Vec::new();
    if parameters.search_text.is_empty() || parameters.max_result == 0 {
        return Ok(Vec::new());
    }
    let node_data = &rdf_data.node_data;
    if parameters.search_literals {
        for result in rdf_data.search_nodes(&parameters.search_text, true) {
            let (iri, _) = node_data
                .get_node_by_index(result.node_index)
                .ok_or_else(|| format!("search result node {} is unavailable", result.node_index))?;
            let property = node_data
                .get_predicate(result.found_property_index)
                .ok_or_else(|| format!("search result property {} is unavailable", result.found_property_index))?;
            candidates.push((SearchResultKind::Literal, iri.as_ref(), Some(property), Some(result)));
        }
    }
    let type_index = &app.type_index.type_instance_index;
    if parameters.search_type_iris {
        for type_index in type_index.types.keys() {
            if let Some(iri) = node_data
                .get_type(*type_index)
                .filter(|iri| *iri != "_untyped" && iri.contains(&parameters.search_text))
            {
                candidates.push((SearchResultKind::TypeIri, iri, None, None));
            }
        }
    }
    if parameters.search_predicate_iris {
        for predicate_index in &type_index.predicates {
            if let Some(iri) = node_data
                .get_predicate(*predicate_index)
                .filter(|iri| iri.contains(&parameters.search_text))
            {
                candidates.push((SearchResultKind::PredicateIri, iri, None, None));
            }
        }
    }
    if parameters.search_instance_iris {
        for (iri, node) in node_data.iter() {
            if !node.is_blank_node && iri.contains(&parameters.search_text) {
                candidates.push((SearchResultKind::InstanceIri, iri.as_ref(), None, None));
            }
        }
    }
    candidates.sort_unstable_by(|left, right| (left.0, left.1, left.2).cmp(&(right.0, right.1, right.2)));
    candidates.truncate(parameters.max_result);
    candidates
        .into_iter()
        .map(|(kind, iri, _, literal)| {
            if let Some(literal) = literal {
                return Ok((
                    search_node_result(app, rdf_data, &literal, &parameters.search_text)?,
                    Some(literal),
                ));
            }
            let mut result = iri_search_result(app, rdf_data, iri, kind);
            if kind == SearchResultKind::InstanceIri {
                let node = node_data
                    .get_node(iri)
                    .ok_or_else(|| format!("search result node {iri} is unavailable"))?;
                let types = node
                    .types
                    .iter()
                    .map(|index| {
                        node_data
                            .get_type(*index)
                            .ok_or_else(|| format!("node {iri} has an invalid type index {index}"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                result.type_labels = Some(
                    types
                        .iter()
                        .map(|iri| PredicateProfile {
                            iri: (*iri).to_string(),
                            label: iri_label(app, rdf_data, iri),
                        })
                        .collect(),
                );
                result.types = Some(types.into_iter().map(str::to_string).collect());
            }
            Ok((result, None))
        })
        .collect()
}

fn iri_search_result(app: &RdfGlanceApp, rdf_data: &RdfData, iri: &str, kind: SearchResultKind) -> SearchNodeResult {
    SearchNodeResult {
        kind,
        iri: iri.to_string(),
        label: iri_label(app, rdf_data, iri),
        types: None,
        type_labels: None,
        property: None,
        property_label: None,
        value: None,
    }
}

fn search_node_result(
    app: &RdfGlanceApp,
    rdf_data: &RdfData,
    result: &SearchResult,
    search_text: &str,
) -> Result<SearchNodeResult, String> {
    let node_data = &rdf_data.node_data;
    let (iri, node) = node_data
        .get_node_by_index(result.node_index)
        .ok_or_else(|| format!("search result node {} is unavailable", result.node_index))?;
    let types = node
        .types
        .iter()
        .map(|type_index| {
            node_data
                .get_type(*type_index)
                .map(str::to_string)
                .ok_or_else(|| format!("node {iri} has an invalid type index {type_index}"))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let predicate = node_data.get_predicate(result.found_property_index).ok_or_else(|| {
        format!(
            "node {iri} has an invalid property index {}",
            result.found_property_index
        )
    })?;
    let value = node
        .properties
        .iter()
        .find_map(|(predicate_index, literal)| {
            if *predicate_index != result.found_property_index {
                return None;
            }
            let value = literal.as_str_ref(&node_data.indexers);
            value.contains(search_text).then(|| value.to_string())
        })
        .ok_or_else(|| format!("matching value for property {predicate} on node {iri} is unavailable"))?;

    Ok(SearchNodeResult {
        kind: SearchResultKind::Literal,
        iri: iri.to_string(),
        label: iri_label(app, rdf_data, iri),
        type_labels: Some(
            types
                .iter()
                .map(|iri| PredicateProfile {
                    iri: iri.to_string(),
                    label: iri_label(app, rdf_data, iri),
                })
                .collect(),
        ),
        types: Some(types),
        property: Some(predicate.to_string()),
        property_label: Some(iri_label(app, rdf_data, predicate)),
        value: Some(value),
    })
}

fn node_reference_infos(
    node_data: &rdf_glance::domain::NodeData,
    references: &[(IriIndex, IriIndex)],
    subject_iri: &str,
) -> Result<Vec<NodeReferenceInfo>, String> {
    references
        .iter()
        .map(|(predicate_index, node_index)| {
            let predicate = node_data.get_predicate(*predicate_index).ok_or_else(|| {
                format!("node {subject_iri} has an invalid reference predicate index {predicate_index}")
            })?;
            let (node_iri, _) = node_data
                .get_node_by_index(*node_index)
                .ok_or_else(|| format!("node {subject_iri} has an invalid reference node index {node_index}"))?;
            Ok(NodeReferenceInfo {
                predicate: predicate.to_string(),
                node_iri: node_iri.to_string(),
            })
        })
        .collect()
}

pub(crate) fn resolve_node_index(rdf_data: &RdfData, iri: &str) -> Option<IriIndex> {
    rdf_data.node_data.get_node_index(iri).or_else(|| {
        rdf_data
            .node_data
            .get_node_index(&rdf_data.prefix_manager.get_prefixed(iri))
            .or_else(|| {
                let full_iri = rdf_data.prefix_manager.get_full_opt(iri)?;
                rdf_data.node_data.get_node_index(&full_iri)
            })
    })
}

fn type_property_columns(type_data: &TypeData, rdf_data: &RdfData) -> Vec<PropertyColumn> {
    let mut columns: Vec<PropertyColumn> = type_data
        .properties
        .keys()
        .filter_map(|predicate_index| {
            let iri = rdf_data.node_data.get_predicate(*predicate_index)?;
            Some(PropertyColumn {
                name: short_iri(iri).to_string(),
                iri: iri.to_string(),
                predicate_index: *predicate_index,
            })
        })
        .collect();
    columns.sort_by(|left, right| left.name.cmp(&right.name).then(left.iri.cmp(&right.iri)));
    columns
}

fn visible_property_columns(instance_view: &InstanceView, rdf_data: &RdfData) -> Vec<PropertyColumn> {
    instance_view
        .display_properties
        .iter()
        .filter(|column| column.visible)
        .filter_map(|column| {
            let iri = rdf_data.node_data.get_predicate(column.predicate_index)?;
            Some(PropertyColumn {
                name: short_iri(iri).to_string(),
                iri: iri.to_string(),
                predicate_index: column.predicate_index,
            })
        })
        .collect()
}

fn type_instance_info(type_index_view: &TypeInstanceIndexView, rdf_data: &RdfData) -> Result<TypeInstanceInfo, String> {
    let selected_type = type_index_view
        .selected_type
        .ok_or_else(|| "no type is currently selected".to_string())?;
    let type_iri = rdf_data
        .node_data
        .get_type(selected_type)
        .ok_or("the selected type is unavailable")?
        .to_string();
    let type_data = type_index_view
        .type_instance_index
        .types
        .get(&selected_type)
        .ok_or("the selected type has no instance data")?;
    let instance_view = type_index_view
        .instance_views
        .get(&selected_type)
        .ok_or("the selected type has no table view")?;
    let type_data_view = type_index_view
        .instance_views
        .get(&selected_type)
        .ok_or_else(|| "the selected type has no instance data".to_string())?;
    let selected_node = instance_view
        .selected_idx
        .filter(|(index, _)| type_data_view.filtered_instances.contains(index))
        .and_then(|(index, _)| {
            rdf_data
                .node_data
                .get_node_by_index(index)
                .map(|(iri, _)| iri.to_string())
        });
    let mut columns = vec![
        TypeInstanceColumn {
            name: "iri".into(),
            predicate: None,
        },
        TypeInstanceColumn {
            name: "out/in".into(),
            predicate: None,
        },
    ];
    columns.extend(
        visible_property_columns(instance_view, rdf_data)
            .into_iter()
            .map(|column| TypeInstanceColumn {
                name: column.name,
                predicate: Some(column.iri),
            }),
    );
    Ok(TypeInstanceInfo {
        type_iri,
        row_count: type_data_view.filtered_instances.len(),
        total_row_count: type_data.instances.len(),
        selected_node,
        columns,
    })
}

fn instance_query_range(
    type_index_view: &TypeInstanceIndexView,
    rdf_data: &RdfData,
    parameters: &GetTypeInstanceRangeParams,
) -> Result<InstanceQueryRangeResult, String> {
    if parameters.to < parameters.from {
        return Err("to must be greater than or equal to from".to_string());
    }
    let selected_type = type_index_view
        .selected_type
        .ok_or_else(|| "no type is currently selected".to_string())?;
    let instance_view = type_index_view
        .instance_views
        .get(&selected_type)
        .ok_or_else(|| "the selected type has no table view".to_string())?;
    let property_columns = visible_property_columns(instance_view, rdf_data);

    let selected_columns: Vec<&PropertyColumn> = match &parameters.columns {
        None => property_columns.iter().collect(),
        Some(names) => {
            let mut selected = Vec::new();
            for name in names {
                if name == "iri" {
                    continue;
                }
                let matching_columns: Vec<&PropertyColumn> = property_columns
                    .iter()
                    .filter(|column| column.name == name.as_str() || column.iri == name.as_str())
                    .collect();
                match matching_columns.as_slice() {
                    [column] => selected.push(*column),
                    [] => return Err(format!("unknown property column {name}")),
                    _ => return Err(format!("property column {name} is ambiguous; use its full IRI")),
                }
            }
            selected
        }
    };

    let mut columns = Vec::with_capacity(selected_columns.len() + 1);
    columns.push("iri".to_string());
    columns.extend(selected_columns.iter().map(|column| column.name.clone()));

    let instances = &instance_view.filtered_instances;
    let start = parameters.from.min(instances.len());
    let end = parameters
        .to
        .min(parameters.from.saturating_add(100))
        .min(instances.len());
    let mut rows = Vec::with_capacity(end.saturating_sub(start));
    for instance_index in &instances[start..end] {
        let Some((iri, node)) = rdf_data.node_data.get_node_by_index(*instance_index) else {
            return Err(format!("instance {instance_index} is no longer available"));
        };
        let mut row = Vec::with_capacity(columns.len());
        row.push(iri.to_string());
        for column in &selected_columns {
            let value = node
                .get_property(column.predicate_index, 0)
                .map(|literal| literal.as_str_ref(&rdf_data.node_data.indexers).to_string())
                .unwrap_or_default();
            row.push(value);
        }
        rows.push(row);
    }

    Ok(InstanceQueryRangeResult { columns, rows })
}

pub(crate) fn filter_type_instances(
    type_data: &TypeData,
    rdf_data: &RdfData,
    filters: &[Filter],
) -> Result<Vec<IriIndex>, String> {
    filter_type_instance_list(type_data, &type_data.instances, rdf_data, filters)
}

fn filter_type_instance_list(
    type_data: &TypeData,
    instances: &[IriIndex],
    rdf_data: &RdfData,
    filters: &[Filter],
) -> Result<Vec<IriIndex>, String> {
    let predicate_filters: Result<Vec<PredicateFilter>, String> = filters
        .iter()
        .map(|filter| {
            let predicate_indexer = &rdf_data.node_data.indexers.predicate_indexer;
            let predicate_iri = predicate_indexer
                .get_index_opt(&filter.attribute)
                .or_else(|| {
                    let prefixed_iri = rdf_data.prefix_manager.get_prefixed(&filter.attribute);
                    predicate_indexer.get_index_opt(&prefixed_iri)
                })
                .ok_or_else(|| format!("no predicate with IRI {} found", filter.attribute))?;
            if !type_data.properties.contains_key(&predicate_iri) {
                return Err(format!("property {} is not used for the type", filter.attribute));
            }
            Ok(PredicateFilter {
                predicate_iri,
                filter_type: filter.operator,
                filter_value: filter.value.clone(),
            })
        })
        .collect();
    let predicate_filters = predicate_filters?;
    let evaluator = FilterEvaluator::from_predicate_filters(&predicate_filters);

    Ok(instances
        .iter()
        .copied()
        .filter(|instance| evaluator.match_object(*instance, &rdf_data.node_data))
        .collect())
}

fn resolve_degree_predicate(rdf_data: &RdfData, predicate: Option<&str>) -> Result<Option<IriIndex>, String> {
    let Some(predicate) = predicate else {
        return Ok(None);
    };
    let indexer = &rdf_data.node_data.indexers.predicate_indexer;
    let index = indexer
        .get_index_opt(predicate)
        .or_else(|| indexer.get_index_opt(&rdf_data.prefix_manager.get_prefixed(predicate)))
        .ok_or_else(|| format!("no object predicate with IRI {predicate} found"))?;
    if !rdf_data.node_data.node_cache.cache.values().any(|node| {
        node.references
            .iter()
            .any(|(reference_predicate, _)| *reference_predicate == index)
    }) {
        return Err(format!("predicate {predicate} is not an object predicate"));
    }
    Ok(Some(index))
}

fn instance_degree(
    rdf_data: &RdfData,
    instance: IriIndex,
    direction: DegreeDirection,
    predicate: Option<IriIndex>,
) -> usize {
    let Some((_, node)) = rdf_data.node_data.get_node_by_index(instance) else {
        return 0;
    };
    node_degree(node, direction, predicate)
}

fn select_type_instances(
    instance_view: &InstanceView,
    type_data: &TypeData,
    candidates: &[IriIndex],
    rdf_data: &RdfData,
    filters: &[Filter],
    degree_filters: &[DegreeFilter],
    sort_by: Option<&InstanceSort>,
    language: u16,
) -> Result<Vec<IriIndex>, String> {
    let mut instances = filter_type_instance_list(type_data, candidates, rdf_data, filters)?;
    for filter in degree_filters {
        let predicate = resolve_degree_predicate(rdf_data, filter.predicate.as_deref())?;
        instances.retain(|instance| {
            let degree = instance_degree(rdf_data, *instance, filter.direction, predicate);
            match filter.operator {
                DegreeOperator::Eq => degree == filter.value,
                DegreeOperator::Lt => degree < filter.value,
                DegreeOperator::Lte => degree <= filter.value,
                DegreeOperator::Gt => degree > filter.value,
                DegreeOperator::Gte => degree >= filter.value,
            }
        });
    }
    if let Some(sort) = sort_by {
        instances.sort_by(|left, right| {
            let left = rdf_data.node_data.get_node_by_index(*left).map(|(iri, _)| iri);
            let right = rdf_data.node_data.get_node_by_index(*right).map(|(iri, _)| iri);
            left.cmp(&right)
        });
        match sort {
            InstanceSort::Property { predicate, order } => {
                let indexer = &rdf_data.node_data.indexers.predicate_indexer;
                let index = indexer
                    .get_index_opt(predicate)
                    .or_else(|| indexer.get_index_opt(&rdf_data.prefix_manager.get_prefixed(predicate)))
                    .ok_or_else(|| format!("no predicate with IRI {predicate} found"))?;
                if !type_data.properties.contains_key(&index) {
                    return Err(format!("property {predicate} is not used for the type"));
                }
                instance_view.sort_instance_list(
                    type_data,
                    &mut instances,
                    index,
                    matches!(order, SortOrder::Asc),
                    &rdf_data.node_data,
                    language,
                );
            }
            InstanceSort::Degree {
                direction,
                predicate,
                order,
            } => {
                let predicate = resolve_degree_predicate(rdf_data, predicate.as_deref())?;
                instances.sort_by_cached_key(|instance| {
                    let degree = instance_degree(rdf_data, *instance, *direction, predicate);
                    match order {
                        SortOrder::Asc => degree,
                        SortOrder::Desc => usize::MAX - degree,
                    }
                });
            }
        }
    }
    Ok(instances)
}

impl eframe::App for RdfGlanceMcpApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if let Some(app_event) = self.my_app.app_event.take() {
            match app_event {
                AppEvent::DataSetChange => {
                    self.visual_query_spec = None;
                    self.my_app.visual_query.clean();
                    self.my_app.ui_state.visual_query.clean();
                    if let Ok(rdf_data) = self.my_app.rdf_data.read() {
                        let profile = dataset_profile_from_index(
                            &rdf_data,
                            &self.my_app.type_index.type_instance_index,
                            &self.my_app.visualization_style,
                        );
                        if let Ok(mut dataset_profile) = self.dataset_profile.write() {
                            *dataset_profile = profile;
                        }
                    }
                }
            }
        }
        if self.pending_load.is_some() && self.my_app.load_handle.is_none() {
            let (reply, loading) = self.pending_load.take().unwrap();
            let result = if loading.stop_loading.load(Ordering::Relaxed) {
                Err("loading was stopped".to_string())
            } else if let SystemMessage::Error(error) = &self.my_app.system_message {
                Err(error.clone())
            } else {
                self.dataset_profile
                    .read()
                    .map(|profile| profile.clone())
                    .map_err(|_| "dataset profile lock is poisoned".to_string())
            };
            let _ = reply.send(result);
        }
        self.process_mcp_commands(ctx);
        if self.my_app.load_handle.is_none() && !self.ui_rx.is_empty() {
            ctx.request_repaint();
        }
        self.my_app.logic(ctx, frame);
    }

    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        self.my_app.ui(ui, frame);
        for (parameters, reply) in self.pending_screenshots.drain(..) {
            let rect = if parameters.content_only {
                match self.my_app.ui_state.screenshot_content_rect {
                    Some(rect) => Some(rect),
                    None => {
                        let _ = reply.send(Err("the current view has no screenshot content available".to_string()));
                        continue;
                    }
                }
            } else {
                None
            };
            let pixels_per_point = ui.ctx().pixels_per_point();
            ui.ctx().request_screenshot(move |screenshot| {
                let result =
                    screenshot_pixels(&screenshot, rect, pixels_per_point).and_then(|(rgba, width, height)| {
                        image::save_buffer(
                            &parameters.target_file_location,
                            &rgba,
                            width,
                            height,
                            image::ColorType::Rgba8,
                        )
                        .map(|()| parameters.target_file_location)
                        .map_err(|error| format!("failed to save screenshot: {error}"))
                    });
                let _ = reply.send(result);
            });
        }
    }

    fn save(&mut self, storage: &mut dyn Storage) {
        self.my_app.save(storage);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mcp::{LoadDataDirectoryParams, UiCommand},
        tool_api::{VisualQueryFilter, VisualQueryRunParams},
    };
    use rdf_glance::domain::visual_query::FilterType;
    use std::path::PathBuf;

    #[test]
    fn type_instance_info_reports_filtered_rows_selection_and_visible_columns() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let mut app = RdfGlanceApp::new(None, vec![]);
        app.load_ttl(data_path.to_str().unwrap(), true);
        app.join_load(false);
        let rdf_data = app.rdf_data.read().unwrap();
        let selected_type = rdf_data
            .node_data
            .indexers
            .type_indexer
            .get_index_opt("dbo:ProgrammingLanguage")
            .unwrap();
        app.type_index.selected_type = Some(selected_type);
        let type_data = app
            .type_index
            .type_instance_index
            .types
            .get_mut(&selected_type)
            .unwrap();
        let instance_view = app.type_index.instance_views.get_mut(&selected_type).unwrap();
        let total = type_data.instances.len();
        instance_view.filtered_instances = type_data.instances.iter().take(2).copied().collect();
        let selected = instance_view.filtered_instances[1];
        let expected_iri = rdf_data.node_data.get_node_by_index(selected).unwrap().0.to_string();
        let instance_view = app.type_index.instance_views.get_mut(&selected_type).unwrap();
        instance_view.selected_idx = Some((selected, 1));
        let hidden = instance_view.display_properties[0].predicate_index;
        instance_view.display_properties[0].visible = false;
        let hidden_iri = rdf_data.node_data.get_predicate(hidden).unwrap();

        let result = type_instance_info(&app.type_index, &rdf_data).unwrap();
        assert_eq!(result.type_iri, "dbo:ProgrammingLanguage");
        assert_eq!(result.row_count, 2);
        assert_eq!(result.total_row_count, total);
        assert_eq!(result.selected_node.as_deref(), Some(expected_iri.as_str()));
        assert_eq!(result.columns[0].name, "iri");
        assert_eq!(result.columns[1].name, "out/in");
        assert!(
            result
                .columns
                .iter()
                .all(|column| column.predicate.as_deref() != Some(hidden_iri))
        );

        app.type_index
            .instance_views
            .get_mut(&selected_type)
            .unwrap()
            .filtered_instances
            .clear();
        let empty = type_instance_info(&app.type_index, &rdf_data).unwrap();
        assert_eq!(empty.row_count, 0);
        assert!(empty.selected_node.is_none());
        app.type_index.selected_type = None;
        assert!(type_instance_info(&app.type_index, &rdf_data).is_err());
    }

    #[test]
    fn type_instance_info_command_reads_table_without_switching_view() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        mcp_app.my_app.display_type = DisplayType::Graph;
        let (reply, result) = oneshot::channel();
        ui_tx.try_send(UiCommand::TypeInstanceInfo { reply }).unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let info = result.blocking_recv().unwrap().unwrap();
        assert!(info.row_count > 0);
        assert!(info.selected_node.is_some());
        assert_eq!(mcp_app.my_app.display_type, DisplayType::Graph);
    }

    #[test]
    fn remote_data_url_validation_rejects_local_targets() {
        assert!(validate_remote_data_url("https://example.com/data.ttl").is_ok());
        assert!(validate_remote_data_url("file:///tmp/data.ttl").is_err());
        assert!(validate_remote_data_url("http://localhost/data.ttl").is_err());
        assert!(validate_remote_data_url("http://127.0.0.1/data.ttl").is_err());
        assert!(validate_remote_data_url("http://[::1]/data.ttl").is_err());
    }

    #[test]
    fn directory_load_uses_the_background_loader() {
        let source_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let directory = std::env::temp_dir().join(format!("rdfglance-load-dir-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::copy(&source_path, directory.join("programming_languages.ttl")).unwrap();

        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        let (reply, _result) = oneshot::channel();
        ui_tx
            .blocking_send(UiCommand::LoadDataDirectory {
                parameters: LoadDataDirectoryParams {
                    directory: directory.to_string_lossy().into_owned(),
                },
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        mcp_app.my_app.join_load(false);
        assert!(!mcp_app.my_app.rdf_data.read().unwrap().node_data.is_empty());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn project_save_and_load_require_explicit_replacement() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let mut source = RdfGlanceApp::new(None, vec![]);
        source.load_ttl(data_path.to_str().unwrap(), true);
        source.join_load(false);

        let project_path = std::env::temp_dir().join(format!("rdfglance-project-{}.rdfglance", std::process::id()));
        let _ = std::fs::remove_file(&project_path);
        let file_name = project_path.to_string_lossy().into_owned();
        assert_eq!(
            save_project_file(
                &source,
                SaveProjectParams {
                    file_name: file_name.clone(),
                    overwrite: false,
                }
            )
            .unwrap(),
            file_name
        );
        assert!(
            save_project_file(
                &source,
                SaveProjectParams {
                    file_name: file_name.clone(),
                    overwrite: false,
                }
            )
            .is_err()
        );
        save_project_file(
            &source,
            SaveProjectParams {
                file_name: file_name.clone(),
                overwrite: true,
            },
        )
        .unwrap();

        let profile = Arc::new(RwLock::new(DatasetProfile::default()));
        let mut query_spec = Some(VisualQuerySpec {
            type_iri: "dbo:ProgrammingLanguage".into(),
            instance_iris: None,
            visible_predicates: Vec::new(),
            show_iri: None,
            sorting: Vec::new(),
            degree_filters: Vec::new(),
            predicate_filters: Vec::new(),
            references: Vec::new(),
        });
        let mut empty_app = RdfGlanceApp::new(None, vec![]);
        load_project_file(
            &mut empty_app,
            LoadProjectParams {
                file_name: file_name.clone(),
                replace_current: false,
            },
            &profile,
            &mut query_spec,
        )
        .unwrap();
        assert!(query_spec.is_none());
        assert!(profile.read().unwrap().nodes > 0);

        let mut occupied_app = RdfGlanceApp::new(None, vec![]);
        occupied_app.load_ttl(data_path.to_str().unwrap(), true);
        occupied_app.join_load(false);
        assert!(
            load_project_file(
                &mut occupied_app,
                LoadProjectParams {
                    file_name: file_name.clone(),
                    replace_current: false,
                },
                &profile,
                &mut query_spec,
            )
            .is_err()
        );
        load_project_file(
            &mut occupied_app,
            LoadProjectParams {
                file_name,
                replace_current: true,
            },
            &profile,
            &mut query_spec,
        )
        .unwrap();
        std::fs::remove_file(project_path).unwrap();
    }

    #[test]
    fn screenshot_pixels_crops_and_scales_visible_bounds() {
        let pixels = (0..24).map(|index| egui::Color32::from_rgb(index, 0, 0)).collect();
        let screenshot = egui::ColorImage::new([6, 4], pixels);
        let rect = egui::Rect::from_min_max(egui::pos2(0.6, 0.5), egui::pos2(2.1, 1.5));
        let (rgba, width, height) = screenshot_pixels(&screenshot, Some(rect), 2.0).unwrap();
        assert_eq!((width, height), (4, 2));
        assert_eq!(
            rgba.chunks_exact(4).map(|pixel| pixel[0]).collect::<Vec<_>>(),
            [7, 8, 9, 10, 13, 14, 15, 16]
        );

        let outside = egui::Rect::from_min_max(egui::pos2(-3.0, -3.0), egui::pos2(1.0, 1.0));
        assert_eq!(screenshot_pixels(&screenshot, Some(outside), 2.0).unwrap().1, 2);
        let invisible = egui::Rect::from_min_max(egui::pos2(10.0, 10.0), egui::pos2(11.0, 11.0));
        assert!(screenshot_pixels(&screenshot, Some(invisible), 1.0).is_err());
        assert!(screenshot_pixels(&screenshot, Some(rect), 0.0).is_err());
        assert_eq!(screenshot_pixels(&screenshot, None, 1.0).unwrap().1, 6);
    }

    #[test]
    fn screenshot_content_bounds_follow_current_view() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let type_index = mcp_app
            .my_app
            .rdf_data
            .read()
            .unwrap()
            .node_data
            .indexers
            .type_indexer
            .get_index_opt("dbo:ProgrammingLanguage")
            .unwrap();
        let node_index = mcp_app.my_app.type_index.type_instance_index.types[&type_index].instances[0];
        mcp_app.my_app.type_index.selected_type = Some(type_index);
        mcp_app
            .my_app
            .visible_nodes
            .add(rdf_glance::uistate::layout::NodeLayout::new(node_index));
        mcp_app
            .run_visual_query(
                VisualQueryRunParams {
                    aggregation: None,
                    query: VisualQuerySpec {
                        type_iri: "dbo:ProgrammingLanguage".into(),
                        instance_iris: None,
                        visible_predicates: vec!["rdfs:label".into()],
                        show_iri: None,
                        sorting: Vec::new(),
                        degree_filters: Vec::new(),
                        predicate_filters: Vec::new(),
                        references: Vec::new(),
                    },
                },
                1200.0,
            )
            .unwrap();

        let context = egui::Context::default();
        let mut frame = eframe::Frame::_new_kittest();
        for display_type in [
            DisplayType::Browse,
            DisplayType::Graph,
            DisplayType::Table,
            DisplayType::Prefixes,
            DisplayType::Configuration,
            DisplayType::MetaGraph,
            DisplayType::VisualQuery,
            DisplayType::ReferenceResolver,
            DisplayType::Statistics,
        ] {
            mcp_app.my_app.display_type = display_type;
            let mut output = context.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 900.0))),
                    ..Default::default()
                },
                |ui| eframe::App::ui(&mut mcp_app, ui, &mut frame),
            );
            output.textures_delta.clear();
            let rect = mcp_app
                .my_app
                .ui_state
                .screenshot_content_rect
                .unwrap_or_else(|| panic!("missing bounds for {:?}", mcp_app.my_app.display_type));
            assert!(
                rect.is_positive() && rect.is_finite(),
                "{:?}: {rect:?}",
                mcp_app.my_app.display_type
            );
            assert!(
                rect.top() > 0.0 && rect.bottom() < 900.0,
                "{:?}: {rect:?}",
                mcp_app.my_app.display_type
            );
            if matches!(mcp_app.my_app.display_type, DisplayType::Graph | DisplayType::MetaGraph) {
                assert!(rect.right() < 900.0, "graph details panel included: {rect:?}");
            }
            if matches!(
                mcp_app.my_app.display_type,
                DisplayType::Table | DisplayType::VisualQuery
            ) {
                assert!(rect.top() > 250.0, "table controls included: {rect:?}");
            }
        }
        mcp_app.my_app.type_index.selected_type = None;
        mcp_app.my_app.display_type = DisplayType::Table;
        let mut output = context.run_ui(egui::RawInput::default(), |ui| {
            eframe::App::ui(&mut mcp_app, ui, &mut frame)
        });
        output.textures_delta.clear();
        assert!(mcp_app.my_app.ui_state.screenshot_content_rect.is_none());
    }

    #[test]
    fn value_count_filter_matches_in_type_instances_and_visual_query() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        for threshold in ["0", "1", "invalid"] {
            let rdf_data = mcp_app.my_app.rdf_data.read().unwrap();
            let type_index = rdf_data
                .node_data
                .indexers
                .type_indexer
                .get_index_opt("dbo:ProgrammingLanguage")
                .unwrap();
            let type_data = &mcp_app.my_app.type_index.type_instance_index.types[&type_index];
            let selected = filter_type_instances(
                type_data,
                &rdf_data,
                &[Filter {
                    attribute: "rdfs:label".into(),
                    operator: FilterType::ValueCountGraterThen,
                    value: threshold.into(),
                }],
            )
            .unwrap();
            if threshold == "0" {
                assert!(!selected.is_empty());
            } else if threshold == "invalid" {
                assert!(selected.is_empty());
            }
            drop(rdf_data);

            let query = VisualQuerySpec {
                type_iri: "dbo:ProgrammingLanguage".into(),
                instance_iris: None,
                visible_predicates: vec![],
                show_iri: None,
                sorting: vec![],
                predicate_filters: vec![VisualQueryFilter {
                    predicate_iri: "rdfs:label".into(),
                    filter_type: FilterType::ValueCountGraterThen,
                    filter_value: threshold.into(),
                }],
                degree_filters: vec![],
                references: vec![],
            };
            let (reply, result_rx) = oneshot::channel();
            ui_tx
                .blocking_send(UiCommand::QueryRun {
                    parameters: VisualQueryRunParams {
                        aggregation: None,
                        query,
                    },
                    reply,
                })
                .unwrap();
            mcp_app.process_mcp_commands(&egui::Context::default());
            let result = result_rx.blocking_recv().unwrap().unwrap();
            assert_eq!(result.row_count, selected.len(), "threshold {threshold}");
            let mut query_instances = mcp_app.my_app.visual_query.query.instances.clone();
            let mut selected = selected;
            query_instances.sort_unstable();
            selected.sort_unstable();
            assert_eq!(query_instances, selected, "threshold {threshold}");
        }
    }

    #[test]
    fn type_instances_value_statistics_uses_filtered_rows_and_rejects_unknown_properties() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        let rdf_data = mcp_app.my_app.rdf_data.read().unwrap();
        let selected_type = rdf_data
            .node_data
            .indexers
            .type_indexer
            .get_index_opt("dbo:ProgrammingLanguage")
            .unwrap();
        let type_data = mcp_app
            .my_app
            .type_index
            .type_instance_index
            .types
            .get(&selected_type)
            .unwrap();
        let filtered_instances = filter_type_instances(
            type_data,
            &rdf_data,
            &[Filter {
                attribute: "rdfs:label".to_string(),
                operator: FilterType::Equals,
                value: "Rust".to_string(),
            }],
        )
        .unwrap();
        assert_eq!(filtered_instances.len(), 1);
        drop(rdf_data);

        mcp_app.my_app.type_index.selected_type = Some(selected_type);
        mcp_app
            .my_app
            .type_index
            .instance_views
            .get_mut(&selected_type)
            .unwrap()
            .filtered_instances = filtered_instances;

        let (reply, result_rx) = oneshot::channel();
        ui_tx
            .blocking_send(UiCommand::TypeInstancesValueStatistics {
                data_property: "rdfs:label".to_string(),
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let statistics = result_rx.blocking_recv().unwrap().unwrap();
        assert_eq!(statistics.count, 1);
        assert_eq!(statistics.missing, 0);
        assert_eq!(statistics.most_frequent_values.len(), 1);
        assert_eq!(statistics.most_frequent_values[0].value, "Rust");
        assert_eq!(statistics.most_frequent_values[0].count, 1);
        assert!(statistics.num_statistic.is_none());
        assert!(
            mcp_app
                .type_instances_value_statistics("urn:missing-property")
                .unwrap_err()
                .contains("does not exist in the current type instances")
        );
    }

    #[test]
    fn type_instances_export_uses_selected_table_and_ui_csv_writer() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        let export_path = std::env::temp_dir().join(format!(
            "rdf-glance-instances-export-{}-{}.csv",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file_name = export_path.to_string_lossy().into_owned();
        assert!(
            mcp_app
                .export_type_instances(&file_name)
                .unwrap_err()
                .contains("no type")
        );
        assert!(!export_path.exists());

        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let rdf_data = mcp_app.my_app.rdf_data.read().unwrap();
        let selected_type = rdf_data
            .node_data
            .indexers
            .type_indexer
            .get_index_opt("dbo:ProgrammingLanguage")
            .unwrap();
        let type_data = mcp_app
            .my_app
            .type_index
            .type_instance_index
            .types
            .get(&selected_type)
            .unwrap();
        let filtered = filter_type_instances(
            type_data,
            &rdf_data,
            &[Filter {
                attribute: "rdfs:label".to_string(),
                operator: FilterType::Equals,
                value: "Rust".to_string(),
            }],
        )
        .unwrap();
        assert_eq!(filtered.len(), 1);
        let label = rdf_data
            .node_data
            .indexers
            .predicate_indexer
            .get_index_opt("rdfs:label")
            .unwrap();
        let type_index = &mut mcp_app.my_app.type_index;
        type_index.selected_type = Some(selected_type);
        let instance_view = type_index.instance_views.get_mut(&selected_type).unwrap();
        instance_view.filtered_instances = vec![filtered[0]; 101];
        assert!(instance_view.display_properties.len() > 1);
        for column in &mut instance_view.display_properties {
            column.visible = column.predicate_index == label;
        }
        let mut expected = csv::Writer::from_writer(Vec::new());
        rdf_glance::ui::table_view::export_csv_writer(
            instance_view,
            &rdf_data,
            &mut expected,
            mcp_app.my_app.persistent_data.config_data.iri_display,
            mcp_app.my_app.ui_state.display_language,
        )
        .unwrap();
        let expected = expected.into_inner().unwrap();
        drop(rdf_data);

        let (reply, result_rx) = oneshot::channel();
        ui_tx
            .blocking_send(UiCommand::TypeInstancesExport {
                file_name: file_name.clone(),
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        assert_eq!(result_rx.blocking_recv().unwrap().unwrap(), file_name);
        let contents = std::fs::read(&export_path).unwrap();
        assert_eq!(contents, expected);
        let mut reader = csv::Reader::from_reader(contents.as_slice());
        assert_eq!(reader.headers().unwrap().len(), 2);
        let records = reader.records().collect::<Result<Vec<_>, _>>().unwrap();
        assert_eq!(records.len(), 101);
        assert_eq!(&records[0][1], "Rust");
        std::fs::remove_file(&export_path).unwrap();

        let invalid_path = export_path.join("missing-parent").join("file.csv");
        assert!(
            mcp_app
                .export_type_instances(invalid_path.to_str().unwrap())
                .unwrap_err()
                .contains("could not create")
        );
    }

    #[test]
    fn visual_query_grouping_validates_and_preserves_previous_result() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        app.my_app.join_load(false);
        let aggregation = serde_json::json!({
            "group_by": [{"table_idx": 0, "predicate": "rdfs:label"}],
            "aggregates": [{"operation": "count_rows"}, {"operation": "count_distinct", "column": {"table_idx": 0, "predicate": "@id"}}],
            "sorting": [{"column": 1, "order": "desc"}]
        });
        assert!(
            app.run_visual_query_aggregation(serde_json::from_value(aggregation.clone()).unwrap())
                .is_err()
        );
        let parameters = serde_json::from_value(serde_json::json!({
            "query": {"type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:PL360"]},
            "aggregation": aggregation
        }))
        .unwrap();
        let result = app.run_visual_query(parameters, 1200.0).unwrap();
        let layout = result.aggregation_result.unwrap();
        assert_eq!(layout.row_count, 1);
        let params: VisualQueryRangeParams = serde_json::from_value(serde_json::json!({
            "from": 0, "to": 1000, "use_aggregation_result": true
        }))
        .unwrap();
        let rows = app.visual_query_range(&params).unwrap().rows;
        assert_eq!(rows, vec![vec!["PL360", "1", "1"]]);
        for invalid in [
            serde_json::json!({"aggregates": []}),
            serde_json::json!({"aggregates": [{"operation": "sum", "column": {"table_idx": 0, "predicate": "@id"}}]}),
            serde_json::json!({"aggregates": [{"operation": "count_rows"}], "having": [{"aggregate_index": 1, "operator": "eq", "value": "1"}]}),
            serde_json::json!({"aggregates": [{"operation": "count_rows"}], "sorting": [{"column": 1, "order": "asc"}]}),
            serde_json::json!({"aggregates": [{"operation": "count", "column": {"table_idx": 9, "predicate": "@id"}}]}),
        ] {
            assert!(
                app.run_visual_query_aggregation(serde_json::from_value(invalid).unwrap())
                    .is_err()
            );
            assert_eq!(
                app.visual_query_info().unwrap().aggregation_result,
                Some(layout.clone())
            );
            assert_eq!(app.visual_query_range(&params).unwrap().rows, rows);
        }
        let empty = serde_json::from_value(serde_json::json!({
            "query": {"type_iri": "dbo:ProgrammingLanguage", "instance_iris": []},
            "aggregation": {"aggregates": [{"operation": "count_rows"}]}
        }))
        .unwrap();
        let result = app.run_visual_query(empty, 1200.0).unwrap();
        assert_eq!(result.row_count, 0);
        assert_eq!(app.visual_query_range(&params).unwrap().rows, vec![vec!["0"]]);
    }

    #[test]
    fn visual_query_tools_run_read_export_and_reset_results() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(8);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let missing_query_export_path = std::env::temp_dir().join("rdf-glance-query-export-no-query.csv");
        assert!(
            mcp_app
                .export_visual_query(missing_query_export_path.to_str().unwrap(), false)
                .unwrap_err()
                .contains("query_run")
        );
        let query = VisualQuerySpec {
            type_iri: "http://dbpedia.org/ontology/ProgrammingLanguage".to_string(),
            instance_iris: None,
            visible_predicates: vec!["http://www.w3.org/2000/01/rdf-schema#label".to_string()],
            show_iri: None,
            sorting: Vec::new(),
            degree_filters: Vec::new(),
            predicate_filters: vec![VisualQueryFilter {
                predicate_iri: "http://www.w3.org/2000/01/rdf-schema#label".to_string(),
                filter_type: FilterType::Equals,
                filter_value: "Rust".to_string(),
            }],
            references: Vec::new(),
        };
        let column = VisualQueryColumn {
            predicate: "rdfs:label".to_string(),
            type_iri: "dbo:ProgrammingLanguage".to_string(),
            aggregation: None,
            table_idx: 0,
        };
        let full_iri_column = VisualQueryColumn {
            predicate: "http://www.w3.org/2000/01/rdf-schema#label".to_string(),
            type_iri: "http://dbpedia.org/ontology/ProgrammingLanguage".to_string(),
            aggregation: None,
            table_idx: 0,
        };
        let (reply, result_rx) = oneshot::channel();
        ui_tx
            .blocking_send(UiCommand::QueryRun {
                parameters: VisualQueryRunParams {
                    aggregation: None,
                    query: query.clone(),
                },
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let result = result_rx.blocking_recv().unwrap().unwrap();
        assert_eq!(result.row_count, 1);
        assert_eq!(result.columns, vec![column.clone()]);
        assert_eq!(mcp_app.my_app.display_type, DisplayType::VisualQuery);
        let root_table_id = mcp_app.my_app.visual_query.query.root_table.as_ref().unwrap().id;
        let visible_predicates = &mcp_app.my_app.visual_query.table_views[&root_table_id].visible_predicates;
        assert_eq!(visible_predicates.iter().filter(|column| column.visible).count(), 1);
        assert_ne!(
            mcp_app.my_app.visual_query.table_views[&root_table_id].position,
            egui::Pos2::ZERO
        );

        let (reply, result_rx) = oneshot::channel();
        ui_tx.blocking_send(UiCommand::QueryInfo { reply }).unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let info = result_rx.blocking_recv().unwrap().unwrap();
        assert_eq!(info.query, query);
        assert_eq!(info.columns, vec![column.clone()]);

        let (reply, result_rx) = oneshot::channel();
        ui_tx
            .blocking_send(UiCommand::QueryGetRange {
                parameters: VisualQueryRangeParams {
                    use_aggregation_result: false,
                    from: 0,
                    to: 10,
                    columns: Some(vec![full_iri_column]),
                },
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let range = result_rx.blocking_recv().unwrap().unwrap();
        assert_eq!(range.columns, vec![column]);
        assert_eq!(range.rows, vec![vec!["Rust".to_string()]]);

        let (reply, result_rx) = oneshot::channel();
        let export_path = std::env::temp_dir().join(format!(
            "rdf-glance-query-export-{}-{}.csv",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let export_file_name = export_path.to_string_lossy().into_owned();
        ui_tx
            .blocking_send(UiCommand::QueryExport {
                file_name: export_file_name.clone(),
                use_aggregation_result: false,
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let exported_path = result_rx.blocking_recv().unwrap().unwrap();
        assert_eq!(exported_path, export_file_name);
        let csv = std::fs::read_to_string(&export_path).unwrap();
        let mut reader = csv::Reader::from_reader(csv.as_bytes());
        assert_eq!(reader.headers().unwrap().len(), 1);
        assert_eq!(
            reader.records().next().unwrap().unwrap().iter().collect::<Vec<_>>(),
            vec!["Rust"]
        );
        std::fs::remove_file(export_path).unwrap();

        let (reply, result_rx) = oneshot::channel();
        ui_tx.blocking_send(UiCommand::QueryReset { reply }).unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        assert_eq!(result_rx.blocking_recv().unwrap().unwrap(), "Visual Query reset");
        assert!(mcp_app.visual_query_info().is_err());
    }

    #[test]
    fn visual_query_applies_spec_sorting_after_computing_rows() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        mcp_app
            .run_visual_query(
                VisualQueryRunParams {
                    aggregation: None,
                    query: VisualQuerySpec {
                        type_iri: "dbo:ProgrammingLanguage".to_string(),
                        instance_iris: None,
                        visible_predicates: vec!["rdfs:label".to_string()],
                        show_iri: None,
                        sorting: vec![VisualQuerySort::Column(("rdfs:label".to_string(), true))],
                        degree_filters: Vec::new(),
                        predicate_filters: Vec::new(),
                        references: Vec::new(),
                    },
                },
                1200.0,
            )
            .unwrap();
        let range = mcp_app
            .visual_query_range(&VisualQueryRangeParams {
                use_aggregation_result: false,
                from: 0,
                to: 100,
                columns: None,
            })
            .unwrap();
        let labels = range.rows.iter().map(|row| row[0].as_str()).collect::<Vec<_>>();
        assert!(labels.windows(2).all(|pair| pair[0] <= pair[1]));
        drop(ui_tx);
    }

    #[test]
    fn visual_query_filters_instance_iris_on_root_and_nested_tables() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        let mut request = serde_json::json!({"query": {
            "type_iri": "dbo:Person", "instance_iris": ["dbr:Niklaus_Wirth"],
            "visible_predicates": ["rdfs:label"],
            "predicate_filters": [{"predicate_iri": "rdfs:label", "filter_type": "Equals", "filter_value": "Niklaus Wirth"}],
            "degree_filters": [{"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 1}]
        }});
        let parameters: VisualQueryRunParams = serde_json::from_value(request.clone()).unwrap();
        let expected_spec = parameters.query.clone();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 1);
        assert_eq!(mcp_app.visual_query_info().unwrap().query, expected_spec);

        request["query"]["predicate_filters"][0]["filter_value"] = "not Niklaus Wirth".into();
        let parameters = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 0);
        request["query"]["predicate_filters"] = serde_json::json!([]);
        for iri in ["dbr:PL360", "dbr:NonexistentQueryInstance"] {
            request["query"]["instance_iris"] = serde_json::json!([iri]);
            let parameters = serde_json::from_value(request.clone()).unwrap();
            assert_eq!(
                mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count,
                0,
                "{iri}"
            );
        }
        for (iri, expected_rows) in [("unknown:person", 0), ("http://dbpedia.org/resource/Niklaus_Wirth", 1)] {
            request["query"]["instance_iris"] = serde_json::json!([iri]);
            let parameters = serde_json::from_value(request.clone()).unwrap();
            assert_eq!(
                mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count,
                expected_rows
            );
        }

        let mut nested = serde_json::json!({"query": {
            "type_iri": "dbo:Person", "instance_iris": ["dbr:Niklaus_Wirth"],
            "visible_predicates": ["rdfs:label"],
            "references": [{"predicate": "dbo:designer", "is_outgoing": false, "table_query": {
                "type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:PL360"],
                "visible_predicates": ["rdfs:label"]
            }}]
        }});
        let parameters = serde_json::from_value(nested.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 1);
        let range = mcp_app
            .visual_query_range(&VisualQueryRangeParams {
                use_aggregation_result: false,
                from: 0,
                to: 10,
                columns: None,
            })
            .unwrap();
        assert_eq!(range.rows, vec![vec!["Niklaus Wirth", "PL360"]]);

        nested["query"]["references"][0]["table_query"]["instance_iris"] =
            serde_json::json!(["dbr:NonexistentQueryInstance"]);
        let parameters = serde_json::from_value(nested.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 0);

        nested["query"]["references"][0]["table_query"]["instance_iris"] = serde_json::json!(["dbr:PL360"]);
    }

    #[test]
    fn visual_query_instance_iri_lists_match_any_and_preserve_empty_lists() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let mut request = serde_json::json!({"query": {
            "type_iri": "dbo:Person", "visible_predicates": ["rdfs:label"],
            "instance_iris": ["dbr:Niklaus_Wirth", "dbr:Dennis_Ritchie", "dbr:Niklaus_Wirth", "dbr:NonexistentQueryInstance"]
        }});
        let parameters: VisualQueryRunParams = serde_json::from_value(request.clone()).unwrap();
        let expected = parameters.query.clone();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 2);
        assert_eq!(mcp_app.visual_query_info().unwrap().query, expected);
        request["query"]["instance_iris"] = serde_json::json!([]);
        let parameters = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 0);
        request["query"]["instance_iris"] = serde_json::json!(["dbr:Niklaus_Wirth", "unknown:bad"]);
        let parameters = serde_json::from_value(request).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 1);
    }

    #[test]
    fn visual_query_not_exists_filters_nested_paths_without_output_columns() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let mut request = serde_json::json!({"query": {
            "type_iri": "dbo:Person", "visible_predicates": ["rdfs:label"],
            "instance_iris": ["dbr:Niklaus_Wirth", "dbr:Dennis_Ritchie"],
            "references": [{"predicate": "dbo:designer", "is_outgoing": false, "not_exists": true, "table_query": {
                "type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:PL360"]
            }}]
        }});
        let parameters: VisualQueryRunParams = serde_json::from_value(request.clone()).unwrap();
        let expected = parameters.query.clone();
        let result = mcp_app.run_visual_query(parameters, 1200.0).unwrap();
        assert_eq!(result.row_count, 1);
        assert_eq!(result.columns.len(), 1);
        assert_eq!(mcp_app.visual_query_info().unwrap().query, expected);
        let range = mcp_app
            .visual_query_range(&VisualQueryRangeParams {
                use_aggregation_result: false,
                from: 0,
                to: 10,
                columns: Some(vec![]),
            })
            .unwrap();
        assert!(range.columns.iter().all(|column| column.type_iri == "dbo:Person"));
        let range = mcp_app
            .visual_query_range(&VisualQueryRangeParams {
                use_aggregation_result: false,
                from: 0,
                to: 10,
                columns: None,
            })
            .unwrap();
        assert_eq!(range.rows, vec![vec!["Dennis Ritchie"]]);
        mcp_app.my_app.visual_query.synchronize_table_views();
        let root = mcp_app.my_app.visual_query.query.root_table.as_ref().unwrap();
        assert_eq!(root.iter_tables().count(), 1);
        assert_eq!(root.iter_all_tables().count(), 2);
        assert!(
            mcp_app
                .my_app
                .visual_query
                .table_views
                .contains_key(&root.references[0].table_query.id)
        );

        request["query"]["instance_iris"] = serde_json::json!(["dbr:Niklaus_Wirth"]);
        request["query"]["references"][0]["table_query"]["references"] = serde_json::json!([{
            "predicate": "dbp:typing", "table_query": {"type_iri": "dbo:Typing", "instance_iris": ["dbr:Dynamic_type"]}
        }]);
        let parameters = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 1);
        request["query"]["references"][0]["table_query"]["references"][0]["table_query"]["instance_iris"] =
            serde_json::json!(["dbr:Static_type"]);
        let parameters = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 0);
        request["query"]["references"][0]["table_query"]["references"][0]["not_exists"] = true.into();
        let parameters = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 1);

        request["query"]["references"][0]["table_query"]["sorting"] = serde_json::json!([["rdfs:label", true]]);
        let parameters = serde_json::from_value(request).unwrap();
        assert!(
            mcp_app
                .run_visual_query(parameters, 1200.0)
                .unwrap_err()
                .contains("not_exists")
        );
    }

    #[test]
    fn visual_query_combines_positive_and_negative_references() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let mut request = serde_json::json!({"query": {
            "type_iri": "dbo:Person", "instance_iris": ["dbr:Niklaus_Wirth"], "visible_predicates": ["rdfs:label"],
            "references": [
                {"predicate": "dbo:designer", "is_outgoing": false, "not_exists": true, "table_query": {"type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:PLANC"]}},
                {"predicate": "dbo:designer", "is_outgoing": false, "table_query": {"type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:PL360"], "visible_predicates": ["rdfs:label"]}},
                {"predicate": "dbo:designer", "is_outgoing": false, "not_exists": true, "table_query": {"type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:NonexistentQueryInstance"]}}
            ]
        }});
        let parameters = serde_json::from_value(request.clone()).unwrap();
        let result = mcp_app.run_visual_query(parameters, 1200.0).unwrap();
        assert_eq!(result.row_count, 1);
        assert_eq!(result.columns.len(), 2);
        let range = mcp_app
            .visual_query_range(&VisualQueryRangeParams {
                use_aggregation_result: false,
                from: 0,
                to: 10,
                columns: None,
            })
            .unwrap();
        assert_eq!(range.rows, vec![vec!["Niklaus Wirth", "PL360"]]);
        request["query"]["references"][2]["table_query"]["instance_iris"] = serde_json::json!(["dbr:PL360"]);
        let parameters = serde_json::from_value(request).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 0);
    }

    #[test]
    fn visual_query_not_exists_supports_outgoing_and_nested_filters() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let mut request = serde_json::json!({"query": {
            "type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:PL360"],
            "references": [{"predicate": "dbo:designer", "not_exists": true, "table_query": {
                "type_iri": "dbo:Person", "instance_iris": ["dbr:Niklaus_Wirth"],
                "predicate_filters": [{"predicate_iri": "rdfs:label", "filter_type": "Equals", "filter_value": "not Niklaus Wirth"}]
            }}]
        }});
        let parameters = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 1);
        request["query"]["references"][0]["table_query"]["predicate_filters"][0]["filter_value"] =
            "Niklaus Wirth".into();
        let parameters = serde_json::from_value(request.clone()).unwrap();
        assert_eq!(mcp_app.run_visual_query(parameters, 1200.0).unwrap().row_count, 0);
        request["query"]["references"][0]["table_query"]["aggregations"] = serde_json::json!([]);
        assert!(serde_json::from_value::<VisualQueryRunParams>(request).is_err());
    }

    #[test]
    fn visual_query_degree_filters_and_sorts_nested_rows() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        let parameters: VisualQueryRunParams = serde_json::from_value(serde_json::json!({"query": {
            "type_iri": "dbo:Person", "visible_predicates": ["rdfs:label"],
            "degree_filters": [{"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 2}],
            "sorting": [{"kind": "degree", "direction": "in", "predicate": "dbo:designer", "order": "desc"}, ["rdfs:label", true]],
            "references": [{"predicate": "dbo:designer", "is_outgoing": false, "table_query": {
                "type_iri": "dbo:ProgrammingLanguage", "visible_predicates": ["rdfs:label"],
                "degree_filters": [{"direction": "out", "predicate": "dbo:influencedBy", "operator": "gte", "value": 2}],
                "sorting": [{"kind": "degree", "direction": "out", "predicate": "dbo:influencedBy", "order": "asc"}]
            }}]
        }})).unwrap();
        let expected_spec = parameters.query.clone();
        let result = mcp_app.run_visual_query(parameters, 1200.0).unwrap();
        assert!(result.row_count > 1);
        assert_eq!(mcp_app.visual_query_info().unwrap().query, expected_spec);
        let rdf_data = mcp_app.my_app.rdf_data.read().unwrap();
        let designer = resolve_query_predicate("dbo:designer", &rdf_data).unwrap();
        let influenced = resolve_query_predicate("dbo:influencedBy", &rdf_data).unwrap();
        let label = resolve_query_predicate("rdfs:label", &rdf_data).unwrap();
        let language = mcp_app.my_app.ui_state.display_language;
        let query = &mcp_app.my_app.visual_query.query;
        let rows: Vec<_> = query.instances.chunks(query.tables_pro_row).collect();
        assert!(rows.iter().all(|row| {
            let person = rdf_data.node_data.get_node_by_index(row[0]).unwrap().1;
            let language = rdf_data.node_data.get_node_by_index(row[1]).unwrap().1;
            person
                .reverse_references
                .iter()
                .filter(|(predicate, _)| *predicate == designer)
                .count()
                >= 2
                && language
                    .references
                    .iter()
                    .filter(|(predicate, _)| *predicate == influenced)
                    .count()
                    >= 2
        }));
        for pair in rows.windows(2) {
            let left_person = rdf_data.node_data.get_node_by_index(pair[0][0]).unwrap().1;
            let right_person = rdf_data.node_data.get_node_by_index(pair[1][0]).unwrap().1;
            let left_degree = left_person
                .reverse_references
                .iter()
                .filter(|(predicate, _)| *predicate == designer)
                .count();
            let right_degree = right_person
                .reverse_references
                .iter()
                .filter(|(predicate, _)| *predicate == designer)
                .count();
            assert!(left_degree >= right_degree);
            if left_degree == right_degree {
                let left_label = left_person
                    .get_property(label, language)
                    .map(|literal| literal.as_str_ref(&rdf_data.node_data.indexers));
                let right_label = right_person
                    .get_property(label, language)
                    .map(|literal| literal.as_str_ref(&rdf_data.node_data.indexers));
                if let (Some(left_label), Some(right_label)) = (left_label, right_label) {
                    assert!(left_label <= right_label);
                }
                if pair[0][0] == pair[1][0] {
                    let left = rdf_data.node_data.get_node_by_index(pair[0][1]).unwrap().1;
                    let right = rdf_data.node_data.get_node_by_index(pair[1][1]).unwrap().1;
                    assert!(
                        left.references
                            .iter()
                            .filter(|(predicate, _)| *predicate == influenced)
                            .count()
                            <= right
                                .references
                                .iter()
                                .filter(|(predicate, _)| *predicate == influenced)
                                .count()
                    );
                }
            }
        }
    }

    #[test]
    fn visual_query_rejects_invalid_degree_predicates_and_aggregate_sorts() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        for predicate in ["rdfs:label", "dbo:MissingPredicate"] {
            let parameters = serde_json::from_value(serde_json::json!({"query": {
                "type_iri": "dbo:Person",
                "degree_filters": [{"direction": "in", "predicate": predicate, "operator": "eq", "value": 0}]
            }}))
            .unwrap();
            assert!(mcp_app.run_visual_query(parameters, 1200.0).is_err(), "{predicate}");
            let parameters = serde_json::from_value(serde_json::json!({"query": {
                "type_iri": "dbo:Person",
                "sorting": [{"kind": "degree", "direction": "in", "predicate": predicate, "order": "asc"}]
            }}))
            .unwrap();
            assert!(mcp_app.run_visual_query(parameters, 1200.0).is_err(), "{predicate}");
        }
        let parameters = serde_json::from_value(serde_json::json!({"query": {
            "type_iri": "dbo:Person",
            "degree_filters": [{"direction": "in", "predicate": "http://dbpedia.org/ontology/designer", "operator": "eq", "value": 0}],
            "sorting": [{"kind": "degree", "direction": "in", "predicate": "http://dbpedia.org/ontology/designer", "order": "asc"}]
        }}))
        .unwrap();
        assert!(mcp_app.run_visual_query(parameters, 1200.0).is_ok());
    }

    #[test]
    fn visual_query_run_layouts_reference_tables() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        mcp_app
            .run_visual_query(
                VisualQueryRunParams {
                    aggregation: None,
                    query: VisualQuerySpec {
                        type_iri: "dbo:Person".to_string(),
                        instance_iris: None,
                        visible_predicates: Vec::new(),
                        show_iri: None,
                        sorting: Vec::new(),
                        degree_filters: Vec::new(),
                        predicate_filters: Vec::new(),
                        references: vec![crate::tool_api::VisualQueryReference {
                            predicate: "dbo:designer".to_string(),
                            table_query: Box::new(VisualQuerySpec {
                                type_iri: "dbo:ProgrammingLanguage".to_string(),
                                instance_iris: None,
                                visible_predicates: Vec::new(),
                                show_iri: None,
                                sorting: Vec::new(),
                                degree_filters: Vec::new(),
                                predicate_filters: Vec::new(),
                                references: Vec::new(),
                            }),
                            is_outgoing: false,
                            not_exists: false,
                        }],
                    },
                },
                1200.0,
            )
            .unwrap();

        let root = mcp_app.my_app.visual_query.query.root_table.as_ref().unwrap();
        let child = &root.references[0].table_query;
        let root_position = mcp_app.my_app.visual_query.table_views[&root.id].position;
        let child_position = mcp_app.my_app.visual_query.table_views[&child.id].position;
        assert_ne!(root_position, child_position);
        assert!(child_position.x > root_position.x);
        drop(ui_tx);
    }

    #[test]
    fn visible_predicates_are_scoped_to_repeated_type_occurrences() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        let result = mcp_app
            .run_visual_query(
                VisualQueryRunParams {
                    aggregation: None,
                    query: VisualQuerySpec {
                        type_iri: "dbo:ProgrammingLanguage".to_string(),
                        instance_iris: None,
                        visible_predicates: vec!["rdfs:label".to_string()],
                        show_iri: None,
                        sorting: Vec::new(),
                        degree_filters: Vec::new(),
                        predicate_filters: Vec::new(),
                        references: vec![crate::tool_api::VisualQueryReference {
                            predicate: "dbo:influencedBy".to_string(),
                            table_query: Box::new(VisualQuerySpec {
                                type_iri: "dbo:ProgrammingLanguage".to_string(),
                                instance_iris: None,
                                visible_predicates: vec!["dbo:latestReleaseDate".to_string()],
                                show_iri: None,
                                sorting: Vec::new(),
                                degree_filters: Vec::new(),
                                predicate_filters: Vec::new(),
                                references: Vec::new(),
                            }),
                            is_outgoing: true,
                            not_exists: false,
                        }],
                    },
                },
                1200.0,
            )
            .unwrap();

        assert_eq!(
            result.columns,
            vec![
                VisualQueryColumn {
                    predicate: "rdfs:label".to_string(),
                    type_iri: "dbo:ProgrammingLanguage".to_string(),
                    aggregation: None,
                    table_idx: 0,
                },
                VisualQueryColumn {
                    predicate: "dbo:latestReleaseDate".to_string(),
                    type_iri: "dbo:ProgrammingLanguage".to_string(),
                    aggregation: None,
                    table_idx: 1,
                },
            ]
        );
        let root = mcp_app.my_app.visual_query.query.root_table.as_ref().unwrap();
        let child = &root.references[0].table_query;
        let rdf_data = mcp_app.my_app.rdf_data.read().unwrap();
        let label_index = rdf_data
            .node_data
            .indexers
            .predicate_indexer
            .get_index_opt("rdfs:label")
            .unwrap();
        let release_date_index = rdf_data
            .node_data
            .indexers
            .predicate_indexer
            .get_index_opt("dbo:latestReleaseDate")
            .unwrap();
        let root_columns = &mcp_app.my_app.visual_query.table_views[&root.id].visible_predicates;
        let child_columns = &mcp_app.my_app.visual_query.table_views[&child.id].visible_predicates;
        assert!(
            root_columns
                .iter()
                .any(|column| column.predicate_index == label_index && column.visible)
        );
        assert!(
            !root_columns
                .iter()
                .any(|column| column.predicate_index == release_date_index && column.visible)
        );
        assert!(
            !child_columns
                .iter()
                .any(|column| column.predicate_index == label_index && column.visible)
        );
        assert!(
            child_columns
                .iter()
                .any(|column| column.predicate_index == release_date_index && column.visible)
        );
        drop(ui_tx);
    }

    #[test]
    fn visual_query_returns_and_sorts_iri_columns_per_table() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (_ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        for ascending in [true, false] {
            let parameters = serde_json::from_value(serde_json::json!({"query": {
                "type_iri": "dbo:Person",
                "instance_iris": ["dbr:Niklaus_Wirth"],
                "visible_predicates": ["rdfs:label"],
                "references": [{"predicate": "dbo:designer", "is_outgoing": false, "table_query": {
                    "type_iri": "dbo:ProgrammingLanguage",
                    "visible_predicates": ["rdfs:label"],
                    "show_iri": true,
                    "sorting": [["@id", ascending]]
                }}]
            }}))
            .unwrap();
            let result = mcp_app.run_visual_query(parameters, 1200.0).unwrap();
            assert!(result.row_count > 1);
            assert_eq!(
                result
                    .columns
                    .iter()
                    .map(|column| (column.predicate.as_str(), column.table_idx))
                    .collect::<Vec<_>>(),
                [("rdfs:label", 0), ("@id", 1), ("rdfs:label", 1)]
            );
            assert_eq!(mcp_app.visual_query_info().unwrap().columns, result.columns);
            let range = mcp_app
                .visual_query_range(&VisualQueryRangeParams {
                    use_aggregation_result: false,
                    from: 0,
                    to: result.row_count,
                    columns: Some(vec![result.columns[1].clone()]),
                })
                .unwrap();
            assert!(
                range
                    .rows
                    .iter()
                    .all(|row| row.len() == 1 && row[0].starts_with("dbr:"))
            );
            assert!(range.rows.windows(2).all(|rows| {
                if ascending {
                    rows[0][0] <= rows[1][0]
                } else {
                    rows[0][0] >= rows[1][0]
                }
            }));
        }
    }

    #[test]
    fn visual_query_accepts_full_iris_without_known_prefixes() {
        let data_path = std::env::temp_dir().join(format!(
            "rdf-glance-full-iri-query-{}-{}.ttl",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(
            &data_path,
            "@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n\
             <urn:test:Alice> rdf:type <urn:test:Person> .\n\
             <urn:test:Alice> <urn:test:name> \"Alice\" .\n\
             <urn:test:Bob> rdf:type <urn:test:NoProperties> .\n",
        )
        .unwrap();
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        let result = mcp_app
            .run_visual_query(
                VisualQueryRunParams {
                    aggregation: None,
                    query: VisualQuerySpec {
                        type_iri: "urn:test:Person".to_string(),
                        instance_iris: Some(vec!["urn:test:Alice".to_string()]),
                        visible_predicates: vec!["urn:test:name".to_string()],
                        show_iri: None,
                        sorting: Vec::new(),
                        degree_filters: Vec::new(),
                        predicate_filters: vec![VisualQueryFilter {
                            predicate_iri: "urn:test:name".to_string(),
                            filter_type: FilterType::Equals,
                            filter_value: "Alice".to_string(),
                        }],
                        references: Vec::new(),
                    },
                },
                1200.0,
            )
            .unwrap();
        assert_eq!(result.row_count, 1);
        assert_eq!(
            result.columns,
            vec![VisualQueryColumn {
                predicate: "urn:test:name".to_string(),
                type_iri: "urn:test:Person".to_string(),
                aggregation: None,
                table_idx: 0,
            }]
        );
        let parameters = serde_json::from_value(serde_json::json!({
            "query": {"type_iri": "urn:test:NoProperties"}
        }))
        .unwrap();
        let defaults = mcp_app.run_visual_query(parameters, 1200.0).unwrap();
        assert_eq!(defaults.columns.len(), 1);
        assert_eq!(defaults.columns[0].predicate, "@id");
        let range = mcp_app
            .visual_query_range(&VisualQueryRangeParams {
                use_aggregation_result: false,
                from: 0,
                to: 1,
                columns: None,
            })
            .unwrap();
        assert_eq!(range.rows, [["urn:test:Bob"]]);
        std::fs::remove_file(data_path).unwrap();
        drop(ui_tx);
    }

    #[test]
    fn reset_data_clears_dataset_and_profile() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let mut app = RdfGlanceApp::new(None, vec![]);
        app.load_ttl(data_path.to_str().unwrap(), true);
        app.join_load(false);
        assert!(!app.is_empty());
        let profile = RwLock::new(DatasetProfile {
            nodes: 42,
            ..Default::default()
        });

        let result = reset_data(&mut app, &profile).expect("reset should succeed");
        assert!(app.is_empty());
        assert_eq!(result.nodes, 0);
        assert_eq!(profile.read().unwrap().nodes, 0);
    }

    #[test]
    fn select_type_instances_filters_and_sorts_by_degree_and_property() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let mut app = RdfGlanceApp::new(None, vec![]);
        app.load_ttl(data_path.to_str().unwrap(), true);
        app.join_load(false);
        let rdf_data = app.rdf_data.read().unwrap();
        let type_index = rdf_data
            .node_data
            .indexers
            .type_indexer
            .get_index_opt("dbo:ProgrammingLanguage")
            .unwrap();
        let type_data = app.type_index.type_instance_index.types.get(&type_index).unwrap();
        let instance_view = app.type_index.instance_views.get(&type_index).unwrap();
        let language = app.ui_state.display_language;
        let label_filter = Filter {
            attribute: "rdfs:label".into(),
            value: ".QL".into(),
            operator: FilterType::Equals,
        };
        for (operator, value, expected) in [("eq", 1, 1), ("lt", 1, 0), ("lte", 1, 1), ("gt", 1, 0), ("gte", 1, 1)] {
            let degree_filter: DegreeFilter = serde_json::from_value(serde_json::json!({
                "direction": "out", "predicate": "dbo:influencedBy", "operator": operator, "value": value
            }))
            .unwrap();
            let filters = [Filter {
                attribute: label_filter.attribute.clone(),
                value: label_filter.value.clone(),
                operator: label_filter.operator,
            }];
            let selected = select_type_instances(
                instance_view,
                type_data,
                &type_data.instances,
                &rdf_data,
                &filters,
                &[degree_filter],
                None,
                language,
            )
            .unwrap();
            assert_eq!(selected.len(), expected, "operator {operator}");
        }
        let ql = resolve_node_index(&rdf_data, "dbr:.QL").unwrap();
        assert_eq!(instance_degree(&rdf_data, ql, DegreeDirection::Out, None), 6);
        let incoming = instance_degree(&rdf_data, ql, DegreeDirection::In, None);
        assert_eq!(
            instance_degree(&rdf_data, ql, DegreeDirection::Total, None),
            incoming + 6
        );

        for direction in ["in", "out", "total"] {
            for order in ["asc", "desc"] {
                let sort: InstanceSort = serde_json::from_value(serde_json::json!({
                    "kind": "degree", "direction": direction, "predicate": "dbo:influencedBy", "order": order
                }))
                .unwrap();
                let selected = select_type_instances(
                    instance_view,
                    type_data,
                    &type_data.instances,
                    &rdf_data,
                    &[],
                    &[],
                    Some(&sort),
                    language,
                )
                .unwrap();
                let predicate = resolve_degree_predicate(&rdf_data, Some("dbo:influencedBy")).unwrap();
                let direction = match direction {
                    "in" => DegreeDirection::In,
                    "out" => DegreeDirection::Out,
                    _ => DegreeDirection::Total,
                };
                for pair in selected.windows(2) {
                    let left = instance_degree(&rdf_data, pair[0], direction, predicate);
                    let right = instance_degree(&rdf_data, pair[1], direction, predicate);
                    assert!(if order == "asc" { left <= right } else { left >= right });
                    if left == right {
                        assert!(
                            rdf_data.node_data.get_node_by_index(pair[0]).unwrap().0
                                <= rdf_data.node_data.get_node_by_index(pair[1]).unwrap().0
                        );
                    }
                }
            }
        }
        let property_sort: InstanceSort =
            serde_json::from_value(serde_json::json!({"kind": "property", "predicate": "rdfs:label", "order": "asc"}))
                .unwrap();
        let selected = select_type_instances(
            instance_view,
            type_data,
            &type_data.instances,
            &rdf_data,
            &[],
            &[],
            Some(&property_sort),
            language,
        )
        .unwrap();
        let label = rdf_data
            .node_data
            .indexers
            .predicate_indexer
            .get_index_opt("rdfs:label")
            .unwrap();
        let labels: Vec<_> = selected
            .iter()
            .filter_map(|instance| {
                rdf_data
                    .node_data
                    .get_node_by_index(*instance)
                    .unwrap()
                    .1
                    .get_property(label, language)
                    .map(|literal| literal.as_str_ref(&rdf_data.node_data.indexers))
            })
            .collect();
        assert!(labels.windows(2).all(|pair| pair[0] <= pair[1]));

        for predicate in ["rdfs:label", "dbo:MissingPredicate"] {
            let filter: DegreeFilter = serde_json::from_value(
                serde_json::json!({"direction": "in", "predicate": predicate, "operator": "eq", "value": 0}),
            )
            .unwrap();
            assert!(
                select_type_instances(
                    instance_view,
                    type_data,
                    &type_data.instances,
                    &rdf_data,
                    &[],
                    &[filter],
                    None,
                    language
                )
                .is_err()
            );
        }
    }

    #[test]
    fn degree_counts_self_references_and_combines_filters() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let mut app = RdfGlanceApp::new(None, vec![]);
        app.load_ttl(data_path.to_str().unwrap(), true);
        app.join_load(false);
        let mut rdf_data = app.rdf_data.write().unwrap();
        let ql = resolve_node_index(&rdf_data, "dbr:.QL").unwrap();
        let predicate = resolve_degree_predicate(&rdf_data, Some("dbo:influencedBy"))
            .unwrap()
            .unwrap();
        let original_in = instance_degree(&rdf_data, ql, DegreeDirection::In, Some(predicate));
        let original_out = instance_degree(&rdf_data, ql, DegreeDirection::Out, Some(predicate));
        let (_, node) = rdf_data.node_data.get_node_by_index_mut(ql).unwrap();
        node.references.extend([(predicate, ql), (predicate, ql)]);
        node.reverse_references.extend([(predicate, ql), (predicate, ql)]);
        assert_eq!(
            instance_degree(&rdf_data, ql, DegreeDirection::In, Some(predicate)),
            original_in + 2
        );
        assert_eq!(
            instance_degree(&rdf_data, ql, DegreeDirection::Out, Some(predicate)),
            original_out + 2
        );
        assert_eq!(
            instance_degree(&rdf_data, ql, DegreeDirection::Total, Some(predicate)),
            original_in + original_out + 4
        );

        let type_index = rdf_data
            .node_data
            .indexers
            .type_indexer
            .get_index_opt("dbo:ProgrammingLanguage")
            .unwrap();
        let type_data = app.type_index.type_instance_index.types.get(&type_index).unwrap();
        let instance_view = app.type_index.instance_views.get(&type_index).unwrap();
        let property_filter = Filter {
            attribute: "rdfs:label".into(),
            value: ".QL".into(),
            operator: FilterType::Equals,
        };
        let degree_filters: Vec<DegreeFilter> = serde_json::from_value(serde_json::json!([
            {"direction": "total", "operator": "gte", "value": 10},
            {"direction": "out", "predicate": "dbo:designer", "operator": "eq", "value": 0}
        ]))
        .unwrap();
        let result = select_type_instances(
            instance_view,
            type_data,
            &type_data.instances,
            &rdf_data,
            &[property_filter],
            &degree_filters,
            None,
            app.ui_state.display_language,
        )
        .unwrap();
        assert_eq!(result, vec![ql]);
    }

    #[test]
    fn filter_type_instances_uses_visual_query_filtering() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let data_path = data_path.to_str().expect("sample data path should be valid UTF-8");
        let mut app = RdfGlanceApp::new(None, vec![]);
        app.load_ttl(data_path, true);
        app.join_load(false);

        let rdf_data = app.rdf_data.read().expect("RDF data lock should be available");
        let type_index = app
            .type_index
            .type_instance_index
            .types
            .iter()
            .find_map(|(type_index, _)| {
                rdf_data
                    .node_data
                    .get_type(*type_index)
                    .filter(|type_iri| type_iri.ends_with("ProgrammingLanguage"))
                    .map(|_| *type_index)
            })
            .expect("programming language type should be indexed");
        let type_data = app
            .type_index
            .type_instance_index
            .types
            .get(&type_index)
            .expect("programming language type data should be indexed");
        let columns = type_property_columns(type_data, &rdf_data);
        assert!(columns.iter().any(|column| column.name == "label"));

        let label_predicate = (0..rdf_data.node_data.unique_predicates())
            .map(|predicate_index| predicate_index as IriIndex)
            .find(|predicate_index| {
                rdf_data
                    .node_data
                    .get_predicate(*predicate_index)
                    .is_some_and(|predicate_iri| predicate_iri.ends_with("label"))
            })
            .expect("label predicate should be indexed");
        let label_iri = rdf_data.node_data.get_predicate(label_predicate).unwrap();
        let label_iri = rdf_data
            .prefix_manager
            .get_full_opt(label_iri)
            .map(|iri| iri.into_string())
            .unwrap_or_else(|| label_iri.to_string());

        let unfiltered =
            filter_type_instances(type_data, &rdf_data, &[]).expect("empty filters should return all instances");
        assert_eq!(unfiltered.len(), type_data.instances.len());

        let filtered = filter_type_instances(
            type_data,
            &rdf_data,
            &[Filter {
                attribute: label_iri.to_string(),
                value: "Rust".to_string(),
                operator: FilterType::Equals,
            }],
        )
        .expect("known predicate should filter instances");
        assert_eq!(filtered.len(), 1);
        let (_, rust_node) = rdf_data
            .node_data
            .get_node_by_index(filtered[0])
            .expect("filtered instance should still exist");
        assert!(rust_node.properties.iter().any(|(predicate, literal)| {
            *predicate == label_predicate && literal.as_str_ref(&rdf_data.node_data.indexers) == "Rust"
        }));
        let rust_iri = rdf_data
            .node_data
            .get_node_by_index(filtered[0])
            .expect("filtered instance should still exist")
            .0
            .to_string();
        assert_eq!(resolve_node_index(&rdf_data, &rust_iri), Some(filtered[0]));
        let compact_rust_iri = rdf_data.prefix_manager.get_prefixed(&rust_iri);
        assert_eq!(resolve_node_index(&rdf_data, &compact_rust_iri), Some(filtered[0]));
        assert_eq!(resolve_node_index(&rdf_data, "urn:missing-node"), None);
        let rust_info = node_info(&rdf_data, &compact_rust_iri).expect("known node info should be available");
        assert_eq!(rust_info.iri, rust_iri);
        assert!(!rust_info.types.is_empty());
        assert!(
            rust_info
                .properties
                .iter()
                .any(|property| { property.predicate.ends_with("label") && property.value == "Rust" })
        );
        assert_eq!(rust_info.is_blank_node, rust_node.is_blank_node);
        assert_eq!(rust_info.has_subject, rust_node.has_subject);

        let error = filter_type_instances(
            type_data,
            &rdf_data,
            &[Filter {
                attribute: "urn:missing-predicate".to_string(),
                value: "x".to_string(),
                operator: FilterType::Equals,
            }],
        )
        .expect_err("unknown predicates should return an error");
        assert!(error.contains("urn:missing-predicate"));

        let error = filter_type_instances(
            type_data,
            &rdf_data,
            &[Filter {
                attribute: "dbp:nationality".to_string(),
                value: "American".to_string(),
                operator: FilterType::Equals,
            }],
        )
        .expect_err("known predicates unused by the type should return an error");
        assert_eq!(error, "property dbp:nationality is not used for the type");

        let type_index_view = &mut app.type_index;
        type_index_view.selected_type = Some(type_index);
        type_index_view
            .instance_views
            .get_mut(&type_index)
            .expect("selected type data should be available")
            .filtered_instances = vec![filtered[0]; 101];
        let instance_view = type_index_view
            .instance_views
            .get_mut(&type_index)
            .expect("selected type table view should be available");
        for column in &mut instance_view.display_properties {
            column.visible = column.predicate_index == label_predicate;
        }

        let selected_column = instance_query_range(
            type_index_view,
            &rdf_data,
            &GetTypeInstanceRangeParams {
                from: 0,
                to: 1,
                columns: Some(vec!["label".to_string()]),
            },
        )
        .expect("selected property column should be returned");
        assert_eq!(selected_column.columns, vec!["iri", "label"]);
        assert_eq!(selected_column.rows[0][1], "Rust");

        let page = instance_query_range(
            type_index_view,
            &rdf_data,
            &GetTypeInstanceRangeParams {
                from: 1,
                to: 3,
                columns: None,
            },
        )
        .expect("an omitted selection should return all visible columns in the requested range");
        assert_eq!(page.rows.len(), 2);
        assert_eq!(page.columns, vec!["iri", "label"]);

        let iri_only = instance_query_range(
            type_index_view,
            &rdf_data,
            &GetTypeInstanceRangeParams {
                from: 0,
                to: 1,
                columns: Some(Vec::new()),
            },
        )
        .expect("an empty property selection should return IRIs");
        assert_eq!(iri_only.columns, vec!["iri"]);
        assert_eq!(iri_only.rows[0].len(), 1);

        let capped = instance_query_range(
            type_index_view,
            &rdf_data,
            &GetTypeInstanceRangeParams {
                from: 0,
                to: usize::MAX,
                columns: Some(Vec::new()),
            },
        )
        .expect("large ranges should be capped");
        assert_eq!(capped.rows.len(), 100);
    }

    #[test]
    fn search_command_returns_enriched_results_and_updates_app_state() {
        use crate::mcp::{SearchParams, UiCommand};

        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);

        let (reply, result_rx) = oneshot::channel();
        assert!(
            ui_tx
                .try_send(UiCommand::Search {
                    parameters: SearchParams {
                        search_text: "Rust".to_string(),
                        max_result: 100,
                        search_literals: true,
                        search_type_iris: false,
                        search_predicate_iris: false,
                        search_instance_iris: false,
                    },
                    reply,
                })
                .is_ok()
        );
        mcp_app.process_mcp_commands(&egui::Context::default());

        let results = result_rx.blocking_recv().unwrap().unwrap();
        let rust_result = results
            .iter()
            .find(|result| {
                result.value.as_deref() == Some("Rust") && result.types.as_ref().is_some_and(|types| !types.is_empty())
            })
            .expect("search should return the typed Rust node and its matching value");
        assert!(rust_result.iri.contains("Rust"));
        assert!(
            rust_result
                .property
                .as_deref()
                .is_some_and(|property| property.ends_with("label"))
        );
        assert_eq!(rust_result.label, "Rust");
        assert_eq!(mcp_app.my_app.search_string, "Rust");
        assert_eq!(mcp_app.my_app.search_results.len(), results.len());
        assert_eq!(mcp_app.my_app.display_type, DisplayType::Browse);

        let rust_iri = rust_result.iri.clone();
        let (type_index, label_index) = {
            let mut rdf_data = mcp_app.my_app.rdf_data.write().unwrap();
            let node_data = &mut rdf_data.node_data;
            let label_index = node_data.get_predicate_index("ex:customLabel");
            let literal_index = node_data.indexers.short_literal_indexer.get_index("Custom Rust label");
            let node = node_data.get_node_mut(&rust_iri).unwrap();
            node.properties
                .push((label_index, rdf_glance::domain::Literal::StringShort(literal_index)));
            (node.types[0], label_index)
        };
        mcp_app
            .my_app
            .visualization_style
            .node_styles
            .get_mut(&type_index)
            .unwrap()
            .label_index = label_index;
        let (reply, result_rx) = oneshot::channel();
        ui_tx
            .try_send(UiCommand::Search {
                parameters: SearchParams {
                    search_text: rust_iri.clone(),
                    max_result: 10,
                    search_literals: false,
                    search_type_iris: false,
                    search_predicate_iris: false,
                    search_instance_iris: true,
                },
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let configured_label = result_rx.blocking_recv().unwrap().unwrap();
        assert_eq!(
            configured_label
                .iter()
                .find(|result| result.iri == rust_iri)
                .unwrap()
                .label,
            "Custom Rust label"
        );

        mcp_app.my_app.display_type = DisplayType::Graph;
        let previous_results = mcp_app.my_app.search_results.clone();
        let (reply, result_rx) = oneshot::channel();
        ui_tx
            .try_send(UiCommand::Search {
                parameters: SearchParams {
                    search_text: "Person".to_string(),
                    max_result: 100,
                    search_literals: false,
                    search_type_iris: true,
                    search_predicate_iris: true,
                    search_instance_iris: true,
                },
                reply,
            })
            .unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let iri_results = result_rx.blocking_recv().unwrap().unwrap();
        assert!(
            iri_results
                .iter()
                .any(|result| result.kind == SearchResultKind::TypeIri && result.iri == "dbo:Person")
        );
        assert_eq!(mcp_app.my_app.display_type, DisplayType::Graph);
        assert_eq!(mcp_app.my_app.search_string, "Rust");
        assert_eq!(mcp_app.my_app.search_results, previous_results);
    }

    #[test]
    fn view_context_reports_empty_active_graph_selection() {
        let (_, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.display_type = DisplayType::Graph;
        let context = view_context(&mcp_app.my_app).unwrap();
        assert_eq!(context.view, DisplayTypeName::Graph);
        assert_eq!(context.context.selected_nodes, Some(vec![]));
        assert!(context.context.focused_node.is_none());
    }

    #[test]
    fn view_context_command_reports_selection_for_active_view() {
        let data_path =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        mcp_app.my_app.load_ttl(data_path.to_str().unwrap(), true);
        mcp_app.my_app.join_load(false);
        crate::working_graph::add_nodes(
            &mut mcp_app.my_app,
            crate::working_graph::NodeListParams {
                nodes: vec!["dbr:Niklaus_Wirth".into(), "dbr:Active_Oberon".into()],
            },
        )
        .unwrap();
        let (focused, other, outside, type_index) = {
            let data = mcp_app.my_app.rdf_data.read().unwrap();
            (
                data.node_data.get_node_index("dbr:Niklaus_Wirth").unwrap(),
                data.node_data.get_node_index("dbr:Active_Oberon").unwrap(),
                data.node_data.get_node_index("dbr:AgentSpeak").unwrap(),
                data.node_data
                    .indexers
                    .type_indexer
                    .get_index_opt("dbo:ProgrammingLanguage")
                    .unwrap(),
            )
        };
        mcp_app.my_app.current_iri = Some(other);
        mcp_app.my_app.ui_state.selected_node = Some(focused);
        mcp_app.my_app.ui_state.selected_nodes.extend([focused, other, outside]);
        mcp_app.my_app.type_index.selected_type = Some(type_index);
        mcp_app.my_app.ui_state.visual_query.selected_type_iri = Some(type_index);
        mcp_app.my_app.display_type = DisplayType::Graph;
        let (reply, receiver) = oneshot::channel();
        ui_tx.try_send(UiCommand::GetViewContext { reply }).unwrap();
        mcp_app.process_mcp_commands(&egui::Context::default());
        let graph = receiver.blocking_recv().unwrap().unwrap();
        assert_eq!(graph.view, DisplayTypeName::Graph);
        assert_eq!(graph.context.focused_node.as_deref(), Some("dbr:Niklaus_Wirth"));
        assert_eq!(
            graph.context.selected_nodes.unwrap(),
            ["dbr:Active_Oberon", "dbr:Niklaus_Wirth"]
        );
        assert!(graph.context.current_node.is_none());
        assert!(graph.context.selected_type.is_none());
        assert_eq!(mcp_app.my_app.display_type, DisplayType::Graph);

        mcp_app.my_app.display_type = DisplayType::Browse;
        let browse = view_context(&mcp_app.my_app).unwrap();
        assert_eq!(browse.context.current_node.as_deref(), Some("dbr:Active_Oberon"));
        assert!(browse.context.selected_nodes.is_none());

        for display_type in [DisplayType::Table, DisplayType::VisualQuery] {
            mcp_app.my_app.display_type = display_type;
            let context = view_context(&mcp_app.my_app).unwrap();
            assert_eq!(
                context.context.selected_type.as_deref(),
                Some("dbo:ProgrammingLanguage")
            );
            assert!(context.context.current_node.is_none());
            assert!(context.context.selected_nodes.is_none());
        }
        mcp_app.my_app.display_type = DisplayType::Statistics;
        let context = serde_json::to_value(view_context(&mcp_app.my_app).unwrap()).unwrap();
        assert_eq!(context["view"], "statistics");
        assert_eq!(context["context"], serde_json::json!({}));
    }

    #[test]
    fn switch_display_command_updates_app_state_and_confirms_selection() {
        use crate::mcp::{DisplayTypeName, UiCommand};

        let (ui_tx, ui_rx) = tokio::sync::mpsc::channel(1);
        let mut mcp_app = RdfGlanceMcpApp::new(None, vec![], ui_rx, Arc::new(RwLock::new(DatasetProfile::default())));
        let (reply, result_rx) = oneshot::channel();
        assert!(
            ui_tx
                .try_send(UiCommand::SwitchDisplay {
                    display_type: DisplayTypeName::VisualQuery,
                    reply,
                })
                .is_ok()
        );

        mcp_app.process_mcp_commands(&egui::Context::default());

        assert_eq!(mcp_app.my_app.display_type, DisplayType::VisualQuery);
        assert_eq!(
            result_rx.blocking_recv().unwrap().unwrap(),
            DisplayTypeName::VisualQuery
        );
    }
}
