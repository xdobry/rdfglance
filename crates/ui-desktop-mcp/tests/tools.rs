use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{Arc, RwLock},
    time::Duration,
};

use egui::Context;
use rdf_analytics::graph_algorithms::StatisticValue;
use rdf_glance::RdfGlanceApp;
use rdf_glance::domain::{statistics::StatisticsResult, visual_query::FilterType};
use rdf_glance_desktop_mcp::{
    mcp::{MyMcpServer, UiCommand},
    tool_api::{Filter, dataset_profile_from_index},
    working_graph::{
        self, AddTypeInstancesParams, AlgorithmParams, DirectedPredicate, Direction, ExpandParams,
        FindShortestConnectionParams, FindShortestTypePathsParams, GetStatisticsDataParams, NodeListParams,
        RemoveNodesParams, RemoveUnconnectedParams, SetHiddenPredicatesParams, StatisticKind, StatisticsOrder,
    },
};
use rmcp::{
    ClientHandler, ServiceExt,
    model::{CallToolRequestParams, ClientConfig},
};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Default)]
struct TestClient;

impl ClientHandler for TestClient {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::default()
    }
}

#[tokio::test]
async fn get_dataset_profile_returns_loaded_app_profile() {
    let data_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
    let data_path = data_path.to_str().expect("sample data path should be valid UTF-8");

    let mut app = RdfGlanceApp::new(None, vec![]);
    app.load_ttl(data_path, true);
    app.join_load(false);

    let (expected_profile, expected_label_property) = {
        let rdf_data = app.rdf_data.read().expect("RDF data lock should be available");
        let type_index = rdf_data
            .node_data
            .indexers
            .type_indexer
            .get_index_opt("dbo:ProgrammingLanguage")
            .expect("programming language type should be indexed");
        let label_property = app
            .visualization_style
            .node_styles
            .get(&type_index)
            .and_then(|style| rdf_data.node_data.get_predicate(style.label_index).map(str::to_string));
        let profile =
            dataset_profile_from_index(&rdf_data, &app.type_index.type_instance_index, &app.visualization_style);
        (profile, label_property)
    };
    assert!(expected_profile.nodes > 0);
    assert!(!expected_profile.types.is_empty());
    let programming_language = expected_profile
        .types
        .iter()
        .find(|type_profile| type_profile.iri == "dbo:ProgrammingLanguage")
        .expect("programming language profile should be present");
    assert!(expected_label_property.as_ref().is_some_and(|iri| iri.contains(':')));
    assert_eq!(programming_language.label_property, expected_label_property);

    let dataset_profile = Arc::new(RwLock::new(expected_profile.clone()));
    let (ui_tx, _ui_rx) = mpsc::channel::<UiCommand>(1);
    let server = MyMcpServer::new(ui_tx, Context::default(), dataset_profile);
    let (server_transport, client_transport) = tokio::io::duplex(16 * 1024);
    let server_handle = tokio::spawn(async move {
        server
            .serve(server_transport)
            .await
            .expect("MCP server should start")
            .waiting()
            .await
            .expect("MCP server should stop cleanly");
    });

    let client = TestClient
        .serve(client_transport)
        .await
        .expect("MCP client should connect");
    let tools = client.list_all_tools().await.expect("tools should be listed");
    for name in [
        "get_clustering_info",
        "get_cluster_members",
        "wg_layout",
        "wg_get_nodes",
        "wg_find_nodes",
        "wg_find_shortest_connection",
        "wg_get_edges",
        "wg_remove_nodes",
        "wg_remove_unconnected",
        "export_statistics_data",
        "save_project",
        "load_project",
        "load_data_directory",
        "load_data_from_url",
        "find_shortest_type_paths",
        "get_view_context",
        "type_instance_info",
        "wg_undo",
        "wg_redo",
        "wg_export_svg",
        "wg_export_nodes",
        "wg_export_edges",
    ] {
        assert!(tools.iter().any(|tool| tool.name == name), "missing {name}");
    }
    let result = client
        .call_tool(CallToolRequestParams::new("get_dataset_profile"))
        .await
        .expect("get_dataset_profile should succeed");

    assert_eq!(
        result.structured_content,
        Some(serde_json::to_value(expected_profile).expect("profile should serialize"))
    );

    client.cancel().await.expect("MCP client should cancel");
    server_handle.await.expect("MCP server task should finish");
}

#[tokio::test]
async fn type_instance_info_transport_returns_table_status() {
    use rdf_glance_desktop_mcp::tool_api::{TypeInstanceColumn, TypeInstanceInfo};
    let (ui_tx, mut ui_rx) = mpsc::channel::<UiCommand>(1);
    let server = MyMcpServer::new(ui_tx, Context::default(), Arc::new(RwLock::new(Default::default())));
    let (server_transport, client_transport) = tokio::io::duplex(16 * 1024);
    let server_handle = tokio::spawn(async move {
        server.serve(server_transport).await.unwrap().waiting().await.unwrap();
    });
    let ui_handle = tokio::spawn(async move {
        let UiCommand::TypeInstanceInfo { reply } = ui_rx.recv().await.unwrap() else {
            panic!("expected type_instance_info command");
        };
        reply
            .send(Ok(TypeInstanceInfo {
                type_iri: "dbo:Person".into(),
                row_count: 1,
                total_row_count: 2,
                selected_node: Some("dbr:Niklaus_Wirth".into()),
                columns: vec![TypeInstanceColumn {
                    name: "label".into(),
                    predicate: Some("rdfs:label".into()),
                }],
            }))
            .unwrap();
    });
    let client = TestClient.serve(client_transport).await.unwrap();
    let result = client
        .call_tool(CallToolRequestParams::new("type_instance_info"))
        .await
        .unwrap();
    assert_eq!(
        result.structured_content.unwrap(),
        serde_json::json!({
            "type_iri": "dbo:Person", "row_count": 1, "total_row_count": 2,
            "selected_node": "dbr:Niklaus_Wirth", "columns": [{"name": "label", "predicate": "rdfs:label"}]
        })
    );
    ui_handle.await.unwrap();
    client.cancel().await.unwrap();
    server_handle.await.unwrap();
}

#[tokio::test]
async fn get_view_context_transport_returns_structured_selection() {
    use rdf_glance_desktop_mcp::{
        mcp::DisplayTypeName,
        mcpapp::{ViewContext, ViewSelection},
    };

    let (ui_tx, mut ui_rx) = mpsc::channel::<UiCommand>(1);
    let server = MyMcpServer::new(ui_tx, Context::default(), Arc::new(RwLock::new(Default::default())));
    let (server_transport, client_transport) = tokio::io::duplex(16 * 1024);
    let server_handle = tokio::spawn(async move {
        server.serve(server_transport).await.unwrap().waiting().await.unwrap();
    });
    let ui_handle = tokio::spawn(async move {
        let UiCommand::GetViewContext { reply } = ui_rx.recv().await.unwrap() else {
            panic!("expected get_view_context command");
        };
        reply
            .send(Ok(ViewContext {
                view: DisplayTypeName::Graph,
                data_language: Some("en".into()),
                context: ViewSelection {
                    focused_node: Some("dbr:Niklaus_Wirth".into()),
                    selected_nodes: Some(vec!["dbr:Niklaus_Wirth".into()]),
                    ..Default::default()
                },
            }))
            .unwrap();
    });
    let client = TestClient.serve(client_transport).await.unwrap();
    let result = client
        .call_tool(CallToolRequestParams::new("get_view_context"))
        .await
        .unwrap();
    assert_eq!(
        result.structured_content.unwrap(),
        serde_json::json!({
            "view": "graph", "data_language": "en",
            "context": {"focused_node": "dbr:Niklaus_Wirth", "selected_nodes": ["dbr:Niklaus_Wirth"]}
        })
    );
    ui_handle.await.unwrap();
    client.cancel().await.unwrap();
    server_handle.await.unwrap();
}

#[tokio::test]
async fn query_run_transport_accepts_instance_lists_and_negated_references() {
    let (ui_tx, mut ui_rx) = mpsc::channel::<UiCommand>(1);
    let server = MyMcpServer::new(ui_tx, Context::default(), Arc::new(RwLock::new(Default::default())));
    let (server_transport, client_transport) = tokio::io::duplex(16 * 1024);
    let server_handle = tokio::spawn(async move {
        server.serve(server_transport).await.unwrap().waiting().await.unwrap();
    });
    let ui_handle = tokio::spawn(async move {
        let UiCommand::QueryRun { parameters, reply } = ui_rx.recv().await.unwrap() else {
            panic!("expected query_run command");
        };
        assert_eq!(parameters.query.instance_iris.unwrap(), vec!["dbr:Niklaus_Wirth"]);
        assert!(parameters.query.references[0].not_exists);
        assert_eq!(
            parameters.query.references[0]
                .table_query
                .instance_iris
                .as_ref()
                .unwrap(),
            &["dbr:PL360"]
        );
        reply
            .send(Ok(rdf_glance_desktop_mcp::tool_api::VisualQueryRunResult {
                row_count: 0,
                columns: vec![],
                aggregation_result: None,
            }))
            .unwrap();
    });
    let client = TestClient.serve(client_transport).await.unwrap();
    let tools = client.list_all_tools().await.unwrap();
    let query_tool = tools.iter().find(|tool| tool.name == "query_run").unwrap();
    let schema = serde_json::to_string(&query_tool.input_schema).unwrap();
    assert!(schema.contains("instance_iris"));
    assert!(schema.contains("not_exists"));
    let mut request = CallToolRequestParams::new("query_run");
    request.arguments = Some(
        serde_json::json!({"query": {
            "type_iri": "dbo:Person", "instance_iris": ["dbr:Niklaus_Wirth"],
            "references": [{"predicate": "dbo:designer", "is_outgoing": false, "not_exists": true,
                "table_query": {"type_iri": "dbo:ProgrammingLanguage", "instance_iris": ["dbr:PL360"]}}]
        }})
        .as_object()
        .unwrap()
        .clone(),
    );
    let result = client.call_tool(request).await.unwrap();
    assert_eq!(result.structured_content.unwrap()["row_count"], 0);
    ui_handle.await.unwrap();
    client.cancel().await.unwrap();
    server_handle.await.unwrap();
}

fn loaded_app() -> RdfGlanceApp {
    let data_path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
    let mut app = RdfGlanceApp::new(None, vec![]);
    app.load_ttl(data_path.to_str().unwrap(), true);
    app.join_load(false);
    app.visible_nodes.lock_layout = true;
    app
}

fn working_graph_app() -> RdfGlanceApp {
    let mut app = loaded_app();
    working_graph::add_nodes(
        &mut app,
        NodeListParams {
            nodes: vec!["dbr:Niklaus_Wirth".into()],
        },
    )
    .unwrap();
    working_graph::expand(
        &mut app,
        ExpandParams {
            recursive: false,
            nodes: Vec::new(),
            types: vec!["dbo:ProgrammingLanguage".into()],
            predicates: vec![DirectedPredicate {
                predicate: "dbo:designer".into(),
                direction: Direction::Reverse,
            }],
        },
    )
    .unwrap();
    app
}

#[test]
fn working_graph_lists_nodes_and_edges_with_filters() {
    let mut app = working_graph_app();
    let nodes = working_graph::get_nodes(
        &app,
        &serde_json::from_value(serde_json::json!({"type_iri": "dbo:Person"})).unwrap(),
    )
    .unwrap();
    assert_eq!(nodes.total_rows, 1);
    assert_eq!(nodes.nodes[0].iri, "dbr:Niklaus_Wirth");
    let edges = working_graph::get_edges(
        &app,
        &serde_json::from_value(serde_json::json!({"nodes": ["dbr:Niklaus_Wirth"], "limit": 2})).unwrap(),
    )
    .unwrap();
    assert_eq!(edges.total_rows, 7);
    assert_eq!(edges.edges.len(), 2);
    assert!(
        edges
            .edges
            .iter()
            .all(|edge| edge.predicate == "dbo:designer" && edge.target == "dbr:Niklaus_Wirth")
    );
    working_graph::set_hidden_predicates(
        &mut app,
        serde_json::from_value(serde_json::json!({"hidden_predicates": ["dbo:designer"]})).unwrap(),
    )
    .unwrap();
    let visible = working_graph::get_edges(
        &app,
        &serde_json::from_value(serde_json::json!({"predicates": ["dbo:designer"]})).unwrap(),
    )
    .unwrap();
    assert_eq!(visible.total_rows, 0);
    let hidden = working_graph::get_edges(
        &app,
        &serde_json::from_value(serde_json::json!({"predicates": ["dbo:designer"], "include_hidden": true})).unwrap(),
    )
    .unwrap();
    assert_eq!(hidden.total_rows, 7);
    assert!(hidden.edges.iter().all(|edge| edge.hidden));
}

#[test]
fn working_graph_finds_present_and_missing_nodes() {
    let app = working_graph_app();
    let parameters = serde_json::from_value(serde_json::json!({
        "nodes_list": ["dbr:Niklaus_Wirth", "dbr:Unknown_Node", "dbo:ProgrammingLanguage"]
    }))
    .unwrap();
    let result = working_graph::find_nodes(&app, &parameters).unwrap();

    assert!(!result.all_found);
    assert_eq!(result.found_list, ["dbr:Niklaus_Wirth"]);
    assert_eq!(result.no_found_list, ["dbr:Unknown_Node", "dbo:ProgrammingLanguage"]);

    let all_found = working_graph::find_nodes(
        &app,
        &serde_json::from_value(serde_json::json!({"nodes_list": ["dbr:Niklaus_Wirth"]})).unwrap(),
    )
    .unwrap();
    assert!(all_found.all_found);
    assert!(all_found.no_found_list.is_empty());
}

#[test]
fn shortest_type_paths_follow_observed_reference_metadata() {
    let app = loaded_app();
    let parameters: FindShortestTypePathsParams = serde_json::from_value(serde_json::json!({
        "source_type": "dbo:ProgrammingLanguage",
        "target_type": "dbo:Person",
        "max_paths": 1
    }))
    .unwrap();
    let result = working_graph::find_shortest_type_paths(&app, parameters).unwrap();

    assert!(result.reachable);
    assert_eq!(result.shortest_path_length, Some(1));
    assert!(!result.paths_truncated);
    assert_eq!(result.paths.len(), 1);
    assert_eq!(result.paths[0].types, ["dbo:ProgrammingLanguage", "dbo:Person"]);
    assert_eq!(result.paths[0].steps[0].predicate, "dbo:designer");
}

#[test]
fn shortest_connection_respects_direction_depth_hidden_predicates_and_graph_addition() {
    let mut app = loaded_app();
    let defaults: FindShortestConnectionParams = serde_json::from_value(serde_json::json!({
        "nodes": ["dbr:Active_Oberon", "dbr:Niklaus_Wirth"]
    }))
    .unwrap();
    assert_eq!(defaults.max_path, 50);
    assert_eq!(defaults.max_depth, 10);

    let forward: FindShortestConnectionParams = serde_json::from_value(serde_json::json!({
        "nodes": ["dbr:Active_Oberon", "dbr:Niklaus_Wirth"],
        "direction": "reference",
        "max_depth": 1
    }))
    .unwrap();
    let result = working_graph::find_shortest_connection(&mut app, forward).unwrap();
    assert!(result.reachable);
    assert_eq!(result.shortest_path_length, Some(1));
    assert_eq!(
        result.paths,
        [vec!["dbr:Active_Oberon".to_string(), "dbr:Niklaus_Wirth".to_string()]]
    );
    assert!(!result.paths_truncated);
    assert!(!result.added_to_working_graph);

    let reverse: FindShortestConnectionParams = serde_json::from_value(serde_json::json!({
        "nodes": ["dbr:Niklaus_Wirth", "dbr:Active_Oberon"],
        "direction": "reverse",
        "max_depth": 1,
        "add_to_wg": true
    }))
    .unwrap();
    let result = working_graph::find_shortest_connection(&mut app, reverse).unwrap();
    assert_eq!(
        result.paths,
        [vec!["dbr:Niklaus_Wirth".to_string(), "dbr:Active_Oberon".to_string()]]
    );
    assert!(result.added_to_working_graph);
    assert_eq!(working_graph::info(&app).unwrap().node_count, 2);

    let too_shallow: FindShortestConnectionParams = serde_json::from_value(serde_json::json!({
        "nodes": ["dbr:Active_Oberon", "dbr:Niklaus_Wirth"],
        "direction": "reference",
        "max_depth": 0
    }))
    .unwrap();
    let result = working_graph::find_shortest_connection(&mut app, too_shallow).unwrap();
    assert!(!result.reachable);
    assert!(result.paths.is_empty());

    working_graph::set_hidden_predicates(
        &mut app,
        serde_json::from_value(serde_json::json!({"hidden_predicates": ["dbo:designer"]})).unwrap(),
    )
    .unwrap();
    let hidden: FindShortestConnectionParams = serde_json::from_value(serde_json::json!({
        "nodes": ["dbr:Active_Oberon", "dbr:Niklaus_Wirth"],
        "direction": "reference",
        "max_depth": 1
    }))
    .unwrap();
    let result = working_graph::find_shortest_connection(&mut app, hidden).unwrap();
    assert!(!result.reachable);

    let mut ui_app = loaded_app();
    ui_app.visible_nodes.lock_layout = true;
    let (start, target) = {
        let data = ui_app.rdf_data.read().unwrap();
        let find_index = |target_iri: &str| {
            (0..data.node_data.len()).find_map(|index| {
                let index = index as rdf_glance::IriIndex;
                (data.node_data.get_node_by_index(index)?.0.as_ref() == target_iri).then_some(index)
            })
        };
        (
            find_index("dbr:Active_Oberon").unwrap(),
            find_index("dbr:Niklaus_Wirth").unwrap(),
        )
    };
    ui_app.ui_state.selected_nodes.extend([start, target]);
    ui_app.find_connections();
    let ui_graph = working_graph::info(&ui_app).unwrap();
    assert_eq!(ui_graph.node_count, 2);
    assert_eq!(ui_graph.edge_count, 1);
}

#[test]
fn working_graph_removes_disconnected_components_from_multiple_roots() {
    let mut app = working_graph_app();
    working_graph::add_nodes(
        &mut app,
        NodeListParams {
            nodes: vec!["dbr:AgentSpeak".into(), "dbr:ActiveVFP".into()],
        },
    )
    .unwrap();
    assert_eq!(working_graph::info(&app).unwrap().node_count, 10);

    let removed = working_graph::remove_unconnected(
        &mut app,
        RemoveUnconnectedParams {
            nodes: vec!["dbr:Niklaus_Wirth".into(), "dbr:AgentSpeak".into()],
        },
    )
    .unwrap();
    assert_eq!(removed, 1);
    assert_eq!(working_graph::info(&app).unwrap().node_count, 9);
}

#[test]
fn statistics_export_writes_ui_formatted_csv() {
    let mut app = working_graph_app();
    working_graph::run_algorithm(
        &mut app,
        serde_json::from_value(serde_json::json!({"algorithm": "degree_centrality"})).unwrap(),
    )
    .unwrap();
    let output_path = std::env::temp_dir().join(format!("rdfglance-statistics-{}.csv", std::process::id()));
    let file_name = output_path.to_string_lossy().into_owned();
    let exported = working_graph::export_statistics_data(
        &app,
        serde_json::from_value(serde_json::json!({"file_name": file_name})).unwrap(),
    )
    .unwrap();

    assert_eq!(exported, output_path.to_string_lossy());
    let contents = std::fs::read_to_string(&output_path).unwrap();
    assert!(contents.lines().next().unwrap().starts_with("iri,label,type,"));
    assert!(contents.contains("dbr:Niklaus_Wirth"));
    std::fs::remove_file(output_path).unwrap();
}

#[test]
fn working_graph_removes_nodes_with_one_remove_or_keep_filter() {
    let mut app = working_graph_app();
    let before = working_graph::info(&app).unwrap();
    assert_eq!(before.node_count, 8);

    let empty: RemoveNodesParams = serde_json::from_value(serde_json::json!({})).unwrap();
    assert_eq!(working_graph::remove_nodes(&mut app, empty).unwrap(), 0);
    let multiple: RemoveNodesParams = serde_json::from_value(serde_json::json!({
        "nodes_to_remove": ["dbr:Niklaus_Wirth"],
        "types_to_keep": ["dbo:ProgrammingLanguage"]
    }))
    .unwrap();
    assert!(working_graph::remove_nodes(&mut app, multiple).is_err());
    assert_eq!(working_graph::info(&app).unwrap().node_count, before.node_count);

    let remove_node: RemoveNodesParams = serde_json::from_value(serde_json::json!({
        "nodes_to_remove": ["dbr:Niklaus_Wirth"]
    }))
    .unwrap();
    assert_eq!(working_graph::remove_nodes(&mut app, remove_node).unwrap(), 1);
    let reduced = working_graph::info(&app).unwrap();
    assert_eq!(reduced.node_count, 7);
    assert!(reduced.edge_count < before.edge_count);
    let remaining_edges = working_graph::get_edges(
        &app,
        &serde_json::from_value(serde_json::json!({"include_hidden": true})).unwrap(),
    )
    .unwrap();
    assert!(
        remaining_edges
            .edges
            .iter()
            .all(|edge| { edge.source != "dbr:Niklaus_Wirth" && edge.target != "dbr:Niklaus_Wirth" })
    );
    assert!(working_graph::history(&mut app, true).unwrap().applied);
    assert_eq!(working_graph::info(&app).unwrap().node_count, 8);

    let mut keep_types_app = working_graph_app();
    let keep_type: RemoveNodesParams = serde_json::from_value(serde_json::json!({
        "types_to_keep": ["dbo:ProgrammingLanguage"]
    }))
    .unwrap();
    assert_eq!(working_graph::remove_nodes(&mut keep_types_app, keep_type).unwrap(), 1);
    assert_eq!(working_graph::info(&keep_types_app).unwrap().node_count, 7);

    let mut remove_types_app = working_graph_app();
    let remove_type: RemoveNodesParams = serde_json::from_value(serde_json::json!({
        "types_to_remove": ["dbo:ProgrammingLanguage"]
    }))
    .unwrap();
    assert_eq!(
        working_graph::remove_nodes(&mut remove_types_app, remove_type).unwrap(),
        7
    );
    assert_eq!(working_graph::info(&remove_types_app).unwrap().node_count, 1);
}

#[test]
fn working_graph_removes_nodes_by_current_cluster_ids() {
    let mut app = working_graph_app();
    let clustering = working_graph::run_algorithm(
        &mut app,
        AlgorithmParams {
            algorithm: StatisticKind::ClusteringLouvain,
        },
    )
    .unwrap()
    .clustering
    .unwrap();
    let cluster = clustering.clusters.first().expect("at least one cluster");
    let expected_remaining = cluster.node_count;
    let cluster_id = cluster.cluster_id as u32;
    let parameters: RemoveNodesParams = serde_json::from_value(serde_json::json!({
        "clusters_to_keep": [cluster_id]
    }))
    .unwrap();

    let removed = working_graph::remove_nodes(&mut app, parameters).unwrap();
    assert_eq!(removed, clustering.node_count - expected_remaining);
    assert_eq!(working_graph::info(&app).unwrap().node_count, expected_remaining);
}

#[test]
fn working_graph_layout_and_history_use_graph_operations() {
    let mut app = working_graph_app();
    let before = working_graph::info(&app).unwrap();
    let result = working_graph::layout(
        &mut app,
        serde_json::from_value(serde_json::json!({"algorithm": "linear_horizontal"})).unwrap(),
    )
    .unwrap();
    assert_eq!(result.node_count, before.node_count);
    assert_eq!(result.edge_count, before.edge_count);
    assert_eq!(app.graph_state.pending_fit_selection, Some(false));
    working_graph::layout(
        &mut app,
        serde_json::from_value(serde_json::json!({"algorithm": "force"})).unwrap(),
    )
    .unwrap();
    let undo = working_graph::history(&mut app, true).unwrap();
    assert!(undo.applied && undo.can_redo);
    assert!(undo.graph.node_count < before.node_count);
    assert_eq!(app.visible_nodes.positions.read().unwrap().len(), undo.graph.node_count);
    let redo = working_graph::history(&mut app, false).unwrap();
    assert!(redo.applied && redo.can_undo);
    assert_eq!(redo.graph.node_count, before.node_count);
    assert_eq!(redo.graph.edge_count, before.edge_count);
    assert!(!working_graph::history(&mut app, false).unwrap().applied);
}

#[test]
fn working_graph_exports_svg_nodes_and_visible_edges() {
    let mut app = working_graph_app();
    working_graph::set_hidden_predicates(
        &mut app,
        serde_json::from_value(serde_json::json!({"hidden_predicates": ["dbo:designer"]})).unwrap(),
    )
    .unwrap();
    let base = std::env::temp_dir().join(format!("rdf-glance-export-{}", std::process::id()));
    for (format, extension) in [
        (working_graph::GraphExport::Svg, "svg"),
        (working_graph::GraphExport::Nodes, "nodes.csv"),
        (working_graph::GraphExport::Edges, "edges.csv"),
    ] {
        let path = base.with_extension(extension);
        let file_name = path.to_str().unwrap().to_string();
        assert_eq!(
            working_graph::export(
                &app,
                working_graph::GraphExportParams {
                    file_name: file_name.clone()
                },
                format
            )
            .unwrap(),
            file_name
        );
        let contents = std::fs::read_to_string(&path).unwrap();
        match format {
            working_graph::GraphExport::Svg => assert!(contents.contains("<svg")),
            working_graph::GraphExport::Nodes => assert!(contents.contains("dbr:Niklaus_Wirth")),
            working_graph::GraphExport::Edges => assert!(!contents.contains("designer")),
        }
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn working_graph_set_view_validates_and_updates_state() {
    let mut app = working_graph_app();
    let params = |value| serde_json::from_value(value).unwrap();
    let result = working_graph::set_view(
        &mut app,
        params(serde_json::json!({
            "selected_nodes": ["dbr:Niklaus_Wirth"], "highlight_selected": true, "viewport": "fit_selection"
        })),
    )
    .unwrap();
    assert_eq!(result.selected_nodes, vec!["dbr:Niklaus_Wirth"]);
    assert!(result.highlight_selected);
    assert_eq!(app.graph_state.pending_fit_selection, Some(true));
    assert!(matches!(app.display_type, rdf_glance::uistate::DisplayType::Graph));
    assert!(
        working_graph::set_view(
            &mut app,
            params(serde_json::json!({
                "selected_nodes": ["dbr:Missing"], "highlight_selected": false
            }))
        )
        .is_err()
    );
    assert!(working_graph::info(&app).unwrap().highlight_selected);
    let outside_iri = {
        let data = app.rdf_data.read().unwrap();
        let nodes = app.visible_nodes.nodes.read().unwrap();
        (0..data.node_data.len())
            .map(|index| index as rdf_glance::IriIndex)
            .find(|index| !nodes.iter().any(|node| node.node_index == *index))
            .and_then(|index| data.node_data.get_node_by_index(index))
            .unwrap()
            .0
            .to_string()
    };
    assert!(working_graph::set_view(&mut app, params(serde_json::json!({"selected_nodes": [outside_iri]}))).is_err());
    assert_eq!(
        working_graph::info(&app).unwrap().selected_nodes,
        vec!["dbr:Niklaus_Wirth"]
    );
    working_graph::set_view(
        &mut app,
        params(serde_json::json!({"selected_nodes": null, "highlight_selected": true})),
    )
    .unwrap();
    assert_eq!(app.graph_state.pending_fit_selection, Some(true));
    assert!(working_graph::set_view(&mut app, params(serde_json::json!({"semantic_zoom": 2}))).is_err());
    working_graph::run_algorithm(
        &mut app,
        AlgorithmParams {
            algorithm: StatisticKind::DegreeCentrality,
        },
    )
    .unwrap();
    let result = working_graph::set_view(
        &mut app,
        params(serde_json::json!({
            "selected_nodes": [], "semantic_zoom": 5, "viewport": "fit_all"
        })),
    )
    .unwrap();
    assert!(result.selected_nodes.is_empty());
    assert!(!result.highlight_selected);
    assert_eq!(result.semantic_zoom_level, 5);
    assert_eq!(app.graph_state.pending_fit_selection, Some(false));
    assert!(working_graph::set_view(&mut app, params(serde_json::json!({"semantic_zoom": 11}))).is_err());
    working_graph::set_view(&mut app, params(serde_json::json!({"viewport": "reset"}))).unwrap();
    assert_eq!(app.graph_state.scene_rect, egui::Rect::ZERO);
    assert_eq!(app.graph_state.pending_fit_selection, None);
    working_graph::clean(&mut app).unwrap();
    working_graph::set_view(&mut app, params(serde_json::json!({"viewport": "fit_all"}))).unwrap();
    assert_eq!(app.graph_state.pending_fit_selection, None);
}

#[test]
fn working_graph_info_reports_selection_and_visual_settings() {
    let mut app = working_graph_app();
    let initial = working_graph::info(&app).unwrap();
    assert!(initial.selected_nodes.is_empty());
    assert!(!initial.semantic_zoom_available);
    assert_eq!(initial.semantic_zoom_level, 1);
    assert!(!initial.highlight_selected);

    let (first, second, outside, mut expected) = {
        let nodes = app.visible_nodes.nodes.read().unwrap();
        let data = app.rdf_data.read().unwrap();
        let first = nodes[0].node_index;
        let second = nodes[1].node_index;
        let outside = (0..data.node_data.len())
            .map(|index| index as rdf_glance::IriIndex)
            .find(|index| !nodes.iter().any(|node| node.node_index == *index))
            .unwrap();
        let expected = [first, second]
            .iter()
            .map(|index| data.node_data.get_node_by_index(*index).unwrap().0.to_string())
            .collect::<Vec<_>>();
        (first, second, outside, expected)
    };
    expected.sort();
    app.ui_state.selected_node = Some(first);
    app.ui_state.selected_nodes.extend([first, second, outside]);
    app.ui_state.fade_unselected = true;
    app.ui_state.semantic_zoom_magnitude = 6;
    let before_algorithm = working_graph::info(&app).unwrap();
    assert_eq!(before_algorithm.selected_nodes, expected);
    assert!(!before_algorithm.semantic_zoom_available);
    assert_eq!(before_algorithm.semantic_zoom_level, 6);
    assert!(before_algorithm.highlight_selected);

    working_graph::run_algorithm(
        &mut app,
        AlgorithmParams {
            algorithm: StatisticKind::DegreeCentrality,
        },
    )
    .unwrap();
    let after_algorithm = working_graph::info(&app).unwrap();
    assert!(after_algorithm.semantic_zoom_available);
    assert_eq!(after_algorithm.semantic_zoom_level, 6);
    assert_eq!(after_algorithm.selected_nodes, expected);
    assert!(after_algorithm.highlight_selected);
}

#[test]
fn working_graph_reverse_page_rank_is_available_separately() {
    let mut app = working_graph_app();
    for name in ["page_rank", "reverse_page_rank"] {
        let parameters: AlgorithmParams = serde_json::from_value(serde_json::json!({"algorithm": name})).unwrap();
        let statistic = parameters.algorithm;
        let result = working_graph::run_algorithm(&mut app, parameters).unwrap();
        assert!(result.statistics.contains(&statistic));
        assert!(result.clustering.is_none());
    }
    let info = working_graph::statistics_info(&app).unwrap();
    assert!(info.statistics.contains(&StatisticKind::PageRank));
    assert!(info.statistics.contains(&StatisticKind::ReversePageRank));
    for name in ["page_rank", "reverse_page_rank"] {
        let result = working_graph::get_statistics_data(
            &app,
            serde_json::from_value(serde_json::json!({"statistic": name})).unwrap(),
        )
        .unwrap();
        assert!(!result.values.is_empty());
    }
}

#[test]
fn working_graph_clustering_algorithms_return_summaries_and_suggestions() {
    let mut app = working_graph_app();
    app.persistent_data.config_data.community_randomize = false;
    app.persistent_data.config_data.community_resolution = 100.0;
    assert!(
        working_graph::get_clustering_info(
            &app,
            serde_json::from_value(serde_json::json!({
                "clustering_algorithm": "clustering_louvain"
            }))
            .unwrap()
        )
        .is_err()
    );

    for (algorithm, name) in [
        (StatisticKind::ClusteringLouvain, "clustering_louvain"),
        (StatisticKind::ClusteringSpectral, "clustering_spectral"),
    ] {
        let result = working_graph::run_algorithm(&mut app, AlgorithmParams { algorithm }).unwrap();
        let clustering = result.clustering.unwrap();
        assert_eq!(clustering.node_count, 8);
        assert_eq!(
            clustering
                .clusters
                .iter()
                .map(|cluster| cluster.node_count)
                .sum::<usize>(),
            8
        );
        assert_eq!(clustering.cluster_count, clustering.clusters.len());
        assert!(
            result
                .suggestions
                .iter()
                .any(|text| text.contains("get_clustering_info"))
        );
        assert!(
            result
                .suggestions
                .iter()
                .any(|text| text.contains("get_cluster_members"))
        );
        let members = working_graph::get_cluster_members(
            &app,
            serde_json::from_value(serde_json::json!({
                "clustering_algorithm": name
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(members.returned_rows, 8);
        for cluster in clustering.clusters {
            assert_eq!(
                members
                    .members
                    .iter()
                    .filter(|member| member.cluster_id == cluster.cluster_id)
                    .count(),
                cluster.node_count
            );
        }
    }
    let available = working_graph::statistics_info(&app).unwrap();
    assert!(available.statistics.contains(&StatisticKind::ClusteringLouvain));
    assert!(available.statistics.contains(&StatisticKind::ClusteringSpectral));
    assert!(available.statistics.contains(&StatisticKind::FiedlerVector));
    let result = working_graph::run_algorithm(
        &mut app,
        AlgorithmParams {
            algorithm: StatisticKind::DegreeCentrality,
        },
    )
    .unwrap();
    assert!(result.clustering.is_none());
    assert!(result.suggestions[0].contains("get_statistics_data"));
    assert!(app.visualization_style.use_color_overwrite);
}

#[test]
fn working_graph_cluster_filters_and_rankings_follow_statistics_rows() {
    let mut app = working_graph_app();
    working_graph::run_algorithm(
        &mut app,
        AlgorithmParams {
            algorithm: StatisticKind::DegreeCentrality,
        },
    )
    .unwrap();
    let original_iris = {
        let data = app.rdf_data.read().unwrap();
        app.statistics_data
            .as_ref()
            .unwrap()
            .nodes
            .iter()
            .map(|(index, _)| data.node_data.get_node_by_index(*index).unwrap().0.to_string())
            .collect::<Vec<_>>()
    };
    let statistics = app.statistics_data.as_mut().unwrap();
    statistics.results = vec![
        StatisticsResult::new_for_values(
            vec![8.0, 7.0, 6.0, 5.0, 4.0, 3.0, 2.0, 1.0],
            StatisticValue::DegreeCentrality,
        ),
        StatisticsResult::new_for_values(
            vec![3.0, 0.0, 3.0, 0.0, 8.0, 8.0, 8.0, 0.0],
            StatisticValue::ClusteringLouvain,
        ),
        StatisticsResult::new_for_values(vec![1.0; 8], StatisticValue::ClusteringSpectral),
    ];
    statistics.nodes.swap(0, 7);
    for result in &mut statistics.results {
        result.swap_values(0, 7);
    }

    let info = working_graph::get_clustering_info(
        &app,
        serde_json::from_value(serde_json::json!({
            "clustering_algorithm": "clustering_louvain"
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(info.cluster_count, 3);
    assert_eq!(
        info.clusters
            .iter()
            .map(|cluster| (cluster.cluster_id, cluster.node_count))
            .collect::<Vec<_>>(),
        vec![(0.0, 3), (8.0, 3), (3.0, 2)]
    );
    let page = working_graph::get_clustering_info(
        &app,
        serde_json::from_value(serde_json::json!({
            "clustering_algorithm": "clustering_louvain", "offset": 1, "limit": 1
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!((page.cluster_count, page.returned_clusters), (3, 1));
    assert_eq!(page.clusters[0].cluster_id, 8.0);

    let members = working_graph::get_cluster_members(
        &app,
        serde_json::from_value(serde_json::json!({
            "clustering_algorithm": "clustering_louvain", "cluster_ids": [3.0],
            "nodes": [original_iris[0], original_iris[1], "dbr:missing-node"]
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!((members.total_rows, members.returned_rows), (1, 1));
    assert_eq!(members.members[0].iri, original_iris[0]);
    assert_eq!(members.members[0].cluster_id, 3.0);
    assert_eq!(members.missing_nodes, vec!["dbr:missing-node"]);
    let all_members = working_graph::get_cluster_members(
        &app,
        serde_json::from_value(serde_json::json!({
            "clustering_algorithm": "clustering_louvain"
        }))
        .unwrap(),
    )
    .unwrap();
    let member_page = working_graph::get_cluster_members(
        &app,
        serde_json::from_value(serde_json::json!({
            "clustering_algorithm": "clustering_louvain", "offset": 2, "limit": 2
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(member_page.total_rows, 8);
    assert_eq!(member_page.returned_rows, 2);
    assert_eq!(member_page.members[0].iri, all_members.members[2].iri);
    let spectral = working_graph::get_clustering_info(
        &app,
        serde_json::from_value(serde_json::json!({
            "clustering_algorithm": "clustering_spectral"
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(spectral.cluster_count, 1);
    assert_eq!(spectral.clusters[0].cluster_id, 1.0);

    let grouped = working_graph::get_statistics_data(
        &app,
        serde_json::from_value(serde_json::json!({
            "statistic": "degree_centrality", "clustering_algorithm": "clustering_louvain",
            "group_by": "cluster", "limit_per_cluster": 2
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!((grouped.total_rows, grouped.returned_rows), (8, 6));
    assert!(grouped.values.is_empty());
    assert_eq!(grouped.groups.len(), 3);
    assert_eq!(
        grouped
            .groups
            .iter()
            .map(|group| (group.cluster_id, group.values[0].value))
            .collect::<Vec<_>>(),
        vec![(0.0, 7.0), (3.0, 8.0), (8.0, 4.0)]
    );
    assert_eq!(grouped.groups[1].values[0].iri, original_iris[0]);
    assert_eq!(grouped.groups[1].node_count, 2);
    let limited = working_graph::get_statistics_data(
        &app,
        serde_json::from_value(serde_json::json!({
            "statistic": "degree_centrality", "clustering_algorithm": "clustering_louvain",
            "group_by": "cluster", "limit_per_cluster": 2, "limit": 2
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(limited.returned_rows, 2);
    assert_eq!(limited.groups.iter().map(|group| group.returned_rows).sum::<usize>(), 2);
    let filtered = working_graph::get_statistics_data(
        &app,
        serde_json::from_value(serde_json::json!({
            "statistic": "degree_centrality", "clustering_algorithm": "clustering_louvain",
            "cluster_ids": [3.0], "order": "lowest"
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(filtered.total_rows, 2);
    assert_eq!(
        filtered.values.iter().map(|value| value.value).collect::<Vec<_>>(),
        vec![6.0, 8.0]
    );

    for cluster_id in [-1.0, 0.5, 2.0] {
        assert!(
            working_graph::get_cluster_members(
                &app,
                serde_json::from_value(serde_json::json!({
                    "clustering_algorithm": "clustering_louvain", "cluster_ids": [cluster_id]
                }))
                .unwrap()
            )
            .unwrap_err()
            .contains("cluster ID")
        );
    }
    assert!(
        working_graph::get_statistics_data(
            &app,
            serde_json::from_value(serde_json::json!({
                "statistic": "degree_centrality", "group_by": "cluster"
            }))
            .unwrap()
        )
        .unwrap_err()
        .contains("clustering_algorithm is required")
    );
    assert!(
        working_graph::get_statistics_data(
            &app,
            serde_json::from_value(serde_json::json!({
                "statistic": "page_rank", "clustering_algorithm": "clustering_louvain"
            }))
            .unwrap()
        )
        .unwrap_err()
        .contains("not available")
    );
    app.visible_nodes.data_epoch = app.visible_nodes.data_epoch.wrapping_add(1);
    assert!(
        working_graph::get_clustering_info(
            &app,
            serde_json::from_value(serde_json::json!({
                "clustering_algorithm": "clustering_louvain"
            }))
            .unwrap()
        )
        .unwrap_err()
        .contains("outdated")
    );
}

#[test]
fn working_graph_adds_expands_runs_statistics_and_cleans() {
    let mut app = loaded_app();
    let initial = working_graph::add_nodes(
        &mut app,
        NodeListParams {
            nodes: vec!["http://dbpedia.org/resource/Niklaus_Wirth".into()],
        },
    )
    .unwrap();
    assert_eq!(initial.node_count, 1);
    assert_eq!(initial.edge_count, 0);
    assert!(
        initial
            .types
            .iter()
            .any(|entry| entry.iri == "dbo:Person" && entry.count == 1)
    );

    let expanded = working_graph::expand(
        &mut app,
        ExpandParams {
            recursive: false,
            nodes: vec!["dbr:Niklaus_Wirth".into()],
            types: vec!["dbo:ProgrammingLanguage".into()],
            predicates: vec![DirectedPredicate {
                predicate: "dbo:designer".into(),
                direction: Direction::Reverse,
            }],
        },
    )
    .unwrap();
    assert_eq!(expanded.node_count, 8);
    assert!(expanded.edge_count >= 7);
    assert!(
        expanded
            .predicates
            .iter()
            .any(|entry| entry.iri == "dbo:designer" && entry.count == 7)
    );

    let hidden = working_graph::set_hidden_predicates(
        &mut app,
        SetHiddenPredicatesParams {
            hidden_predicates: vec!["dbo:designer".into()],
        },
    )
    .unwrap();
    assert_eq!(hidden.hidden_edge_count, 7);
    assert_eq!(hidden.visible_edge_count + hidden.hidden_edge_count, hidden.edge_count);
    assert_eq!(hidden.hidden_predicates, vec!["dbo:designer"]);
    assert!(hidden.predicates.iter().any(|predicate| {
        predicate.iri == "dbo:designer"
            && predicate.count == 7
            && predicate.visible_count == 0
            && predicate.hidden_count == 7
            && predicate.hidden
    }));
    let shown = working_graph::set_hidden_predicates(
        &mut app,
        SetHiddenPredicatesParams {
            hidden_predicates: Vec::new(),
        },
    )
    .unwrap();
    assert_eq!(shown.hidden_edge_count, 0);
    assert_eq!(shown.visible_edge_count, shown.edge_count);
    assert!(shown.hidden_predicates.is_empty());

    let result = working_graph::run_algorithm(
        &mut app,
        AlgorithmParams {
            algorithm: StatisticKind::DegreeCentrality,
        },
    )
    .unwrap();
    assert_eq!(result.row_count, 8);
    assert_eq!(result.statistics, vec![StatisticKind::DegreeCentrality]);
    let highest = working_graph::get_statistics_data(
        &app,
        GetStatisticsDataParams {
            statistic: StatisticKind::DegreeCentrality,
            order: StatisticsOrder::Highest,
            limit: 3,
            clustering_algorithm: None,
            cluster_ids: Vec::new(),
            group_by: None,
            limit_per_cluster: 100,
        },
    )
    .unwrap();
    assert_eq!(highest.total_rows, 8);
    assert_eq!(highest.returned_rows, 3);
    assert!(highest.values.iter().any(|entry| entry.iri == "dbr:Niklaus_Wirth"));
    assert!(highest.values.windows(2).all(|pair| pair[0].value >= pair[1].value));
    let lowest = working_graph::get_statistics_data(
        &app,
        GetStatisticsDataParams {
            statistic: StatisticKind::DegreeCentrality,
            order: StatisticsOrder::Lowest,
            limit: 8,
            clustering_algorithm: None,
            cluster_ids: Vec::new(),
            group_by: None,
            limit_per_cluster: 100,
        },
    )
    .unwrap();
    assert!(lowest.values.windows(2).all(|pair| pair[0].value <= pair[1].value));
    assert_eq!(working_graph::statistics_info(&app).unwrap().row_count, 8);
    working_graph::reset_statistics(&mut app).unwrap();
    assert!(app.statistics_data.as_ref().unwrap().results.is_empty());
    assert!(!app.visualization_style.use_size_overwrite);
    assert!(!app.visualization_style.use_color_overwrite);
    let cleaned = working_graph::clean(&mut app).unwrap();
    assert_eq!((cleaned.node_count, cleaned.edge_count), (0, 0));
    assert!(!app.is_empty());
}

#[test]
fn working_graph_recursive_expand_follows_indirect_dependencies() {
    for (direction, recursive, expected) in [
        ("standard", None, vec![0, 1]),
        ("standard", Some(false), vec![0, 1]),
        ("standard", Some(true), vec![0, 1, 2, 3, 6, 7]),
        ("reverse", Some(true), vec![0, 1, 2, 4]),
    ] {
        let mut app = dependency_graph_app();
        let mut request = serde_json::json!({
            "nodes": ["urn:dependency:0"],
            "predicates": [{"predicate": "urn:dependsOn", "direction": direction}]
        });
        if let Some(recursive) = recursive {
            request["recursive"] = serde_json::json!(recursive);
        }
        let parameters: ExpandParams = serde_json::from_value(request).unwrap();
        assert_eq!(parameters.recursive, recursive.unwrap_or(false));
        let result = working_graph::expand(&mut app, parameters).unwrap();
        assert_eq!(result.node_count, expected.len());
        let actual: Vec<_> = app
            .visible_nodes
            .nodes
            .read()
            .unwrap()
            .iter()
            .map(|node| node.node_index)
            .collect();
        assert_eq!(actual, expected);
        assert_eq!(
            app.visible_nodes.undo_stack.len(),
            if recursive == Some(true) { 2 } else { 1 }
        );
    }
}

fn dependency_graph_app() -> RdfGlanceApp {
    let mut app = RdfGlanceApp::new(None, vec![]);
    app.visible_nodes.lock_layout = true;
    {
        let mut data = app.rdf_data.write().unwrap();
        let predicate = data.node_data.indexers.predicate_indexer.get_index("urn:dependsOn");
        let other_predicate = data.node_data.indexers.predicate_indexer.get_index("urn:other");
        let dependency_type = data.node_data.indexers.type_indexer.get_index("urn:Dependency");
        let blocked_type = data.node_data.indexers.type_indexer.get_index("urn:Blocked");
        for index in 0..8 {
            let node_index = data
                .node_data
                .get_node_index_or_insert(&format!("urn:dependency:{index}"), false);
            data.node_data
                .get_node_by_index_mut(node_index)
                .unwrap()
                .1
                .types
                .push(if index == 6 { blocked_type } else { dependency_type });
        }
        for (source, target, predicate) in [
            (0, 1, predicate),
            (1, 2, predicate),
            (2, 0, predicate),
            (2, 3, predicate),
            (4, 0, predicate),
            (1, 5, other_predicate),
            (2, 6, predicate),
            (6, 7, predicate),
        ] {
            data.node_data
                .get_node_by_index_mut(source)
                .unwrap()
                .1
                .references
                .push((predicate, target));
            data.node_data
                .get_node_by_index_mut(target)
                .unwrap()
                .1
                .reverse_references
                .push((predicate, source));
        }
    }
    working_graph::add_nodes(
        &mut app,
        NodeListParams {
            nodes: vec!["urn:dependency:0".into(), "urn:dependency:1".into()],
        },
    )
    .unwrap();
    app
}

#[test]
fn working_graph_recursive_expand_respects_filters_and_limits() {
    for (types, hidden, limit, expected) in [
        (vec!["urn:Dependency"], false, 100, vec![0, 1, 2, 3]),
        (vec![], true, 100, vec![0, 1]),
        (vec![], false, 3, vec![0, 1, 2]),
    ] {
        let mut app = dependency_graph_app();
        app.persistent_data.config_data.max_visible_nodes = limit;
        if hidden {
            working_graph::set_hidden_predicates(
                &mut app,
                SetHiddenPredicatesParams {
                    hidden_predicates: vec!["urn:dependsOn".into()],
                },
            )
            .unwrap();
        }
        let result = working_graph::expand(
            &mut app,
            serde_json::from_value(serde_json::json!({
                "recursive": true,
                "types": types,
                "predicates": [{"predicate": "urn:dependsOn", "direction": "standard"}]
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(result.node_count, expected.len());
        let actual: Vec<_> = app
            .visible_nodes
            .nodes
            .read()
            .unwrap()
            .iter()
            .map(|node| node.node_index)
            .collect();
        assert_eq!(actual, expected);
    }
    let mut app = dependency_graph_app();
    let result = working_graph::expand(
        &mut app,
        serde_json::from_value(serde_json::json!({"recursive": true})).unwrap(),
    )
    .unwrap();
    assert_eq!(result.node_count, 8);
}

#[test]
fn working_graph_multi_add_and_expand_validate_inputs() {
    let mut app = loaded_app();
    let graph = working_graph::add_nodes(
        &mut app,
        NodeListParams {
            nodes: vec!["dbr:Niklaus_Wirth".into(), "dbr:Pascal_(programming_language)".into()],
        },
    )
    .unwrap();
    assert_eq!((graph.node_count, graph.edge_count), (2, 1));
    assert_eq!(app.visible_nodes.undo_stack.len(), 1);
    assert!(
        working_graph::add_nodes(
            &mut app,
            NodeListParams {
                nodes: vec!["dbr:Modula".into(), "urn:missing".into()],
            }
        )
        .is_err()
    );
    assert_eq!(working_graph::info(&app).unwrap().node_count, 2);
    let unchanged = working_graph::expand(
        &mut app,
        ExpandParams {
            recursive: false,
            nodes: vec!["dbr:Niklaus_Wirth".into()],
            types: vec![],
            predicates: vec![DirectedPredicate {
                predicate: "dbo:designer".into(),
                direction: Direction::Standard,
            }],
        },
    )
    .unwrap();
    assert_eq!(unchanged.node_count, 2);
}

#[test]
fn working_graph_adds_filtered_type_instances() {
    let mut app = loaded_app();
    let graph = working_graph::add_type_instances(
        &mut app,
        AddTypeInstancesParams {
            type_name: "dbo:ProgrammingLanguage".into(),
            filters: vec![Filter {
                attribute: "rdfs:label".into(),
                value: "Rust".into(),
                operator: FilterType::Equals,
            }],
        },
    )
    .unwrap();
    assert!(graph.node_count > 0);
    assert!(graph.types.iter().any(|entry| entry.iri == "dbo:ProgrammingLanguage"));
    let data = app.rdf_data.read().unwrap();
    let includes_rust = app.visible_nodes.nodes.read().unwrap().iter().any(|node| {
        data.node_data
            .get_node_by_index(node.node_index)
            .is_some_and(|(iri, _)| iri.contains("Rust"))
    });
    assert!(includes_rust, "Filtered type addition should include Rust");
}

struct DesktopClient {
    process: Child,
    messages: std::sync::mpsc::Receiver<serde_json::Value>,
    next_id: u64,
}

impl DesktopClient {
    fn new() -> Self {
        let mut process = Command::new(env!("CARGO_BIN_EXE_rdf-glance-mcp"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("desktop server should start");
        let stdout = process.stdout.take().unwrap();
        let (sender, messages) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                let line = line.expect("server output should be readable");
                let value = serde_json::from_str(&line).expect("server output should be JSON");
                if sender.send(value).is_err() {
                    break;
                }
            }
        });
        Self {
            process,
            messages,
            next_id: 1,
        }
    }

    fn send(&mut self, message: serde_json::Value) {
        let stdin = self.process.stdin.as_mut().unwrap();
        writeln!(stdin, "{message}").unwrap();
        stdin.flush().unwrap();
    }

    fn response(&mut self, id: u64) -> serde_json::Value {
        loop {
            let message = self
                .messages
                .recv_timeout(Duration::from_secs(30))
                .expect("server response timed out");
            if message["id"] == id {
                return message;
            }
        }
    }

    fn raw_request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let id = self.next_id;
        self.next_id += 1;
        self.send(serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        self.response(id)
    }

    fn request(&mut self, method: &str, params: serde_json::Value) -> serde_json::Value {
        let message = self.raw_request(method, params);
        assert!(message.get("error").is_none(), "MCP error: {message}");
        message["result"].clone()
    }

    fn call(&mut self, name: &str, arguments: serde_json::Value) -> serde_json::Value {
        let result = self.request("tools/call", serde_json::json!({"name": name, "arguments": arguments}));
        assert_ne!(result["isError"], true, "tool failed: {result}");
        result["structuredContent"].clone()
    }
}

impl Drop for DesktopClient {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
#[ignore = "requires a graphical desktop"]
fn desktop_stdio_content_screenshots() {
    let mut client = DesktopClient::new();
    client.request(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2024-11-05", "capabilities": {},
            "clientInfo": {"name": "screenshot-integration-test", "version": "1.0"}
        }),
    );
    client.send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    client.call("reset_data", serde_json::json!({}));
    let dataset = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
    client.call(
        "load_data",
        serde_json::json!({"file": dataset.canonicalize().unwrap()}),
    );
    client.call(
        "show_type_instances",
        serde_json::json!({"type_name": "dbo:ProgrammingLanguage"}),
    );

    let directory = std::env::temp_dir().join(format!("rdfglance-screenshot-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).unwrap();
    let full = directory.join("full.png");
    let content = directory.join("content.png");
    client.call("take_screen_shot", serde_json::json!({"target_file_location": full}));
    client.call(
        "take_screen_shot",
        serde_json::json!({"target_file_location": content, "content_only": true}),
    );
    let full_size = image::image_dimensions(&full).unwrap();
    let table_size = image::image_dimensions(&content).unwrap();
    assert!(table_size.0 <= full_size.0 && table_size.1 < full_size.1);
    assert!(table_size.0 > 0 && table_size.1 > 0);

    client.call("wg_add_nodes", serde_json::json!({"nodes": ["dbr:Niklaus_Wirth"]}));
    client.call("switch_display", serde_json::json!({"display_type": "graph"}));
    client.call(
        "take_screen_shot",
        serde_json::json!({"target_file_location": content, "content_only": true}),
    );
    let graph_size = image::image_dimensions(&content).unwrap();
    assert!(graph_size.0 < full_size.0 && graph_size.1 < full_size.1);

    client.call("switch_display", serde_json::json!({"display_type": "meta_graph"}));
    client.call(
        "take_screen_shot",
        serde_json::json!({"target_file_location": content, "content_only": true}),
    );
    let meta_size = image::image_dimensions(&content).unwrap();
    assert!(meta_size.0 < full_size.0 && meta_size.1 < full_size.1);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
#[ignore = "requires a graphical desktop"]
fn desktop_stdio_clustering_tools() {
    let mut client = DesktopClient::new();
    client.request(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2024-11-05", "capabilities": {},
            "clientInfo": {"name": "clustering-integration-test", "version": "1.0"}
        }),
    );
    client.send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    client.call("reset_data", serde_json::json!({}));
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
    client.call("load_data", serde_json::json!({"file": path.canonicalize().unwrap()}));
    client.call("wg_add_nodes", serde_json::json!({"nodes": ["dbr:Niklaus_Wirth"]}));
    client.call(
        "wg_expand",
        serde_json::json!({
            "types": ["dbo:ProgrammingLanguage"],
            "predicates": [{"predicate": "dbo:designer", "direction": "reverse"}]
        }),
    );
    client.call(
        "wg_run_algorithm",
        serde_json::json!({"algorithm": "degree_centrality"}),
    );
    for algorithm in ["clustering_louvain", "clustering_spectral"] {
        let result = client.call("wg_run_algorithm", serde_json::json!({"algorithm": algorithm}));
        assert_eq!(result["clustering"]["node_count"], 8);
        assert!(result["clustering"]["cluster_count"].as_u64().unwrap() > 0);
        assert_eq!(result["suggestions"].as_array().unwrap().len(), 2);
        let info = client.call(
            "get_clustering_info",
            serde_json::json!({"clustering_algorithm": algorithm}),
        );
        assert_eq!(info, result["clustering"]);
        let cluster_id = info["clusters"][0]["cluster_id"].clone();
        let members = client.call(
            "get_cluster_members",
            serde_json::json!({
                "clustering_algorithm": algorithm, "cluster_ids": [cluster_id]
            }),
        );
        assert_eq!(members["total_rows"], info["clusters"][0]["node_count"]);
        let grouped = client.call(
            "get_statistics_data",
            serde_json::json!({
                "statistic": "degree_centrality", "clustering_algorithm": algorithm,
                "group_by": "cluster", "limit_per_cluster": 2
            }),
        );
        assert_eq!(grouped["total_rows"], 8);
        assert_eq!(
            grouped["groups"].as_array().unwrap().len() as u64,
            info["cluster_count"].as_u64().unwrap()
        );
        assert!(
            grouped["groups"]
                .as_array()
                .unwrap()
                .iter()
                .all(|group| group["returned_rows"].as_u64().unwrap() <= 2)
        );
    }
}

#[test]
#[ignore = "requires a graphical desktop"]
fn desktop_stdio_load_reset_and_working_graph_tools() {
    let mut client = DesktopClient::new();
    client.request(
        "initialize",
        serde_json::json!({
            "protocolVersion": "2024-11-05",
            "capabilities": {},
            "clientInfo": {"name": "integration-test", "version": "1.0"}
        }),
    );
    client.send(serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    let tools = client.request("tools/list", serde_json::json!({}));
    for name in [
        "load_data",
        "reset_data",
        "search",
        "wg_add_nodes",
        "wg_remove_nodes",
        "wg_add_type_instances",
        "wg_set_hidden_predicates",
        "wg_expand",
        "wg_info",
        "wg_clean",
        "wg_run_algorithm",
        "wg_reset_statistics",
        "statistics_info",
        "get_statistics_data",
        "get_clustering_info",
        "get_cluster_members",
        "switch_display",
        "get_view_context",
        "type_instances_export",
        "type_instances_value_statistics",
        "query_run",
        "query_info",
        "query_reset",
        "query_export",
        "query_get_range",
    ] {
        assert!(
            tools["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|tool| tool["name"] == name),
            "missing {name}"
        );
    }
    let empty = client.call("reset_data", serde_json::json!({}));
    assert_eq!(empty["nodes"], 0);
    assert_eq!(
        client.call("switch_display", serde_json::json!({"display_type": "statistics"})),
        "statistics"
    );
    let missing = client.raw_request(
        "tools/call",
        serde_json::json!({
            "name": "load_data", "arguments": {"file": "missing-rdfglance-data.ttl"}
        }),
    );
    assert!(missing.get("error").is_some());
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../sample-rdf-data/programming_languages.ttl");
    let load_id = client.next_id;
    let graph_id = load_id + 1;
    client.next_id += 2;
    client.send(
        serde_json::json!({"jsonrpc": "2.0", "id": load_id, "method": "tools/call",
        "params": {"name": "load_data", "arguments": {"file": path.canonicalize().unwrap()}}}),
    );
    client.send(
        serde_json::json!({"jsonrpc": "2.0", "id": graph_id, "method": "tools/call",
        "params": {"name": "wg_info", "arguments": {}}}),
    );
    let mut loaded = None;
    let mut graph_info = None;
    while loaded.is_none() || graph_info.is_none() {
        let message = client
            .messages
            .recv_timeout(Duration::from_secs(30))
            .expect("queued response timed out");
        assert!(message.get("error").is_none(), "MCP error: {message}");
        if message["id"] == load_id {
            loaded = Some(message["result"]["structuredContent"].clone());
        }
        if message["id"] == graph_id {
            graph_info = Some(message["result"]["structuredContent"].clone());
        }
    }
    let loaded = loaded.unwrap();
    assert!(loaded["nodes"].as_u64().unwrap() > 0);
    assert_eq!(graph_info.unwrap()["node_count"], 0);
    let profile = client.call("get_dataset_profile", serde_json::json!({}));
    assert_eq!(profile["nodes"], loaded["nodes"]);
    let graph = client.call("wg_add_nodes", serde_json::json!({"nodes": ["dbr:Niklaus_Wirth"]}));
    assert_eq!(graph["node_count"], 1);
    let graph = client.call(
        "wg_expand",
        serde_json::json!({
            "types": ["dbo:ProgrammingLanguage"],
            "predicates": [{"predicate": "dbo:designer", "direction": "reverse"}]
        }),
    );
    assert_eq!(graph["node_count"], 8);
    let hidden = client.call(
        "wg_set_hidden_predicates",
        serde_json::json!({"hidden_predicates": ["dbo:designer"]}),
    );
    assert_eq!(hidden["hidden_edge_count"], 7);
    assert_eq!(hidden["visible_edge_count"].as_u64().unwrap() + 7, hidden["edge_count"]);
    assert_eq!(hidden["hidden_predicates"][0], "dbo:designer");
    let shown = client.call("wg_set_hidden_predicates", serde_json::json!({"hidden_predicates": []}));
    assert_eq!(shown["hidden_edge_count"], 0);
    assert_eq!(shown["visible_edge_count"], shown["edge_count"]);
    let result = client.call(
        "wg_run_algorithm",
        serde_json::json!({"algorithm": "degree_centrality"}),
    );
    assert_eq!(result["row_count"], 8);
    assert_eq!(result["statistics"][0], "degree_centrality");
    let available = client.call("statistics_info", serde_json::json!({}));
    assert_eq!(available["row_count"], result["row_count"]);
    assert_eq!(available["statistics"], result["statistics"]);
    assert!(
        result["suggestions"][0]
            .as_str()
            .unwrap()
            .contains("get_statistics_data")
    );
    let data = client.call(
        "get_statistics_data",
        serde_json::json!({"statistic": "degree_centrality", "order": "highest", "limit": 8}),
    );
    assert_eq!(data["total_rows"], 8);
    assert_eq!(data["values"].as_array().unwrap().len(), 8);
    client.call("wg_reset_statistics", serde_json::json!({}));
    assert_eq!(client.call("wg_info", serde_json::json!({}))["node_count"], 8);
    assert_eq!(client.call("wg_clean", serde_json::json!({}))["node_count"], 0);
    let typed = client.call(
        "wg_add_type_instances",
        serde_json::json!({
            "type_name": "dbo:ProgrammingLanguage",
            "filters": [{"attribute": "rdfs:label", "operator": "Equals", "value": "Rust"}]
        }),
    );
    assert!(typed["node_count"].as_u64().unwrap() > 0);
    assert!(
        typed["types"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["iri"] == "dbo:ProgrammingLanguage")
    );
    assert_eq!(client.call("wg_clean", serde_json::json!({}))["node_count"], 0);
    assert_eq!(client.call("reset_data", serde_json::json!({}))["nodes"], 0);
    assert_eq!(client.call("get_dataset_profile", serde_json::json!({}))["nodes"], 0);
}
