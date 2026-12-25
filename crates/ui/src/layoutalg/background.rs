use std::{
    collections::BTreeSet,
    sync::{Arc, RwLock, Weak},
    thread::{self, JoinHandle, ThreadId},
    time::{Duration, Instant},
};

use rdf_analytics::progress::AlgorithmControl;

use super::{LayoutAlgorithm, LayoutProgress, multipartite, run_prepared_layout};
use crate::{
    IriIndex, RdfGlanceApp, SystemMessage,
    domain::statistics::{ComputedStatistics, StatisticsInput},
    graph_algorithms::GraphAlgorithm,
    support::SortedVec,
    uistate::layout::{Edge, NodeLayout, NodePosition, NodeShapeData, OrthEdges, SortedNodeLayout},
};

const GRAPH_UNAVAILABLE: &str = "Could not access the working graph for layout";

pub(crate) struct AlgorithmNotice {
    text: &'static str,
    until: Instant,
}

pub(crate) enum BackgroundJob {
    Layout(LayoutJob),
    Statistics(StatisticsJob),
}

pub(crate) struct LayoutJob {
    algorithm: LayoutAlgorithm,
    graph: Weak<RwLock<Vec<NodeLayout>>>,
    data_epoch: u32,
    selected_nodes: BTreeSet<IriIndex>,
    hidden_predicates: SortedVec,
    force_thread: Option<ThreadId>,
    control: Arc<AlgorithmControl>,
    worker: Option<JoinHandle<Option<CompletedLayout>>>,
}

pub(crate) struct StatisticsJob {
    algorithm: GraphAlgorithm,
    graph: Weak<RwLock<Vec<NodeLayout>>>,
    input: Option<StatisticsInput>,
    control: Arc<AlgorithmControl>,
    worker: Option<JoinHandle<Option<(StatisticsInput, ComputedStatistics)>>>,
}

struct LayoutSnapshot {
    nodes: Vec<NodeLayout>,
    edges: Vec<Edge>,
    positions: Vec<NodePosition>,
    shapes: Vec<NodeShapeData>,
    resolved_types: Vec<(usize, IriIndex)>,
}

struct CompletedLayout {
    snapshot: LayoutSnapshot,
    positions: Vec<NodePosition>,
    edges: Vec<Edge>,
    orth_edges: Option<OrthEdges>,
    show_orthogonal: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum LayoutStatus {
    Pending,
    Applied,
    Stale,
    Empty,
    Cancelled,
}

impl LayoutJob {
    fn new(algorithm: LayoutAlgorithm, app: &RdfGlanceApp) -> Self {
        let force_thread = app
            .visible_nodes
            .layout_handle
            .as_ref()
            .map(|handle| handle.join_handle.thread().id());
        Self {
            algorithm,
            graph: Arc::downgrade(&app.visible_nodes.nodes),
            data_epoch: app.visible_nodes.data_epoch,
            selected_nodes: app.ui_state.selected_nodes.clone(),
            hidden_predicates: app.ui_state.hidden_predicates.clone(),
            force_thread,
            control: Arc::new(AlgorithmControl::new(if force_thread.is_some() {
                "Waiting for force layout"
            } else {
                "Preparing layout"
            })),
            worker: None,
        }
    }

    fn progress(&self) -> LayoutProgress<'_> {
        LayoutProgress(Some(&self.control))
    }

    fn matches_request(&self, app: &RdfGlanceApp) -> bool {
        self.graph.ptr_eq(&Arc::downgrade(&app.visible_nodes.nodes))
            && self.data_epoch == app.visible_nodes.data_epoch
            && self.selected_nodes == app.ui_state.selected_nodes
            && self.hidden_predicates.data == app.ui_state.hidden_predicates.data
    }

    fn resolve_types(&self, app: &RdfGlanceApp, nodes: &[NodeLayout]) -> Result<Vec<(usize, IriIndex)>, &'static str> {
        if self.algorithm != LayoutAlgorithm::Multipartite {
            return Ok(Vec::new());
        }
        let rdf_data = app.rdf_data.read().map_err(|_| GRAPH_UNAVAILABLE)?;
        Ok(multipartite::resolve_node_types(
            nodes,
            &self.selected_nodes,
            &app.visualization_style,
            &rdf_data,
        ))
    }

    fn advance(&mut self, app: &mut RdfGlanceApp) -> Result<LayoutStatus, &'static str> {
        if let Some(worker) = &self.worker {
            if !worker.is_finished() {
                return Ok(LayoutStatus::Pending);
            }
            let completed = self
                .worker
                .take()
                .unwrap()
                .join()
                .map_err(|_| "Layout algorithm failed")?;
            let Some(completed) = completed.filter(|_| !self.progress().cancelled()) else {
                return Ok(LayoutStatus::Cancelled);
            };
            if !self.matches_request(app)
                || app.visible_nodes.layout_handle.is_some()
                || (app.display_type == crate::DisplayType::Graph && app.ui_state.node_to_drag.is_some())
                || completed.snapshot.resolved_types != self.resolve_types(app, &completed.snapshot.nodes)?
            {
                return Ok(LayoutStatus::Stale);
            }
            return completed.apply(&mut app.visible_nodes);
        }
        self.start_worker(app)
    }
}

impl StatisticsJob {
    fn new(algorithm: GraphAlgorithm, app: &RdfGlanceApp) -> Result<Option<Self>, &'static str> {
        let input = StatisticsInput::capture(
            &app.visible_nodes,
            &app.persistent_data.config_data,
            &app.ui_state.hidden_predicates,
        )?;
        Ok(input.map(|input| Self {
            algorithm,
            graph: Arc::downgrade(&app.visible_nodes.nodes),
            input: Some(input),
            control: Arc::new(AlgorithmControl::new(if app.visible_nodes.layout_handle.is_some() {
                "Waiting for force layout"
            } else {
                "Preparing statistics"
            })),
            worker: None,
        }))
    }

    fn advance(&mut self, app: &mut RdfGlanceApp) -> Result<LayoutStatus, &'static str> {
        let progress = LayoutProgress(Some(&self.control));
        if let Some(handle) = &self.worker {
            if !handle.is_finished() {
                return Ok(LayoutStatus::Pending);
            }
            let completed = self
                .worker
                .take()
                .unwrap()
                .join()
                .map_err(|_| "Statistics algorithm failed")?;
            let Some((input, output)) = completed.filter(|_| !progress.cancelled()) else {
                return Ok(LayoutStatus::Cancelled);
            };
            if !self.graph.ptr_eq(&Arc::downgrade(&app.visible_nodes.nodes))
                || !input.matches_graph(
                    &app.visible_nodes,
                    &app.persistent_data.config_data,
                    &app.ui_state.hidden_predicates,
                )?
            {
                return Ok(LayoutStatus::Stale);
            }
            app.statistics_data.get_or_insert_with(Default::default).apply(
                &mut app.visible_nodes,
                &app.visualization_style,
                self.algorithm,
                input,
                output,
            )?;
            app.visualization_style.use_size_overwrite = true;
            app.visualization_style.use_color_overwrite = true;
            return Ok(LayoutStatus::Applied);
        }
        if progress.cancelled() {
            return Ok(LayoutStatus::Cancelled);
        }
        if !self.graph.ptr_eq(&Arc::downgrade(&app.visible_nodes.nodes)) {
            return Ok(LayoutStatus::Stale);
        }
        app.visible_nodes
            .reap_finished_force_layout()
            .map_err(|_| "Force layout failed")?;
        if app.visible_nodes.layout_handle.is_some() {
            return Ok(LayoutStatus::Pending);
        }
        let input = self.input.take().unwrap();
        let cached = app
            .statistics_data
            .as_ref()
            .and_then(|stats| stats.cached_values(&input, self.algorithm));
        let algorithm = self.algorithm;
        let control = Arc::clone(&self.control);
        self.worker = Some(
            thread::Builder::new()
                .name("graph-statistics".into())
                .spawn(move || {
                    let progress = LayoutProgress(Some(&control));
                    if !progress.stage("Preparing statistics") {
                        return None;
                    }
                    let output = input.compute(algorithm, cached, progress)?;
                    progress.stage("Applying statistics").then_some((input, output))
                })
                .map_err(|_| "Could not start statistics algorithm")?,
        );
        Ok(LayoutStatus::Pending)
    }
}

impl BackgroundJob {
    fn control(&self) -> &AlgorithmControl {
        match self {
            Self::Layout(job) => &job.control,
            Self::Statistics(job) => &job.control,
        }
    }

    fn show_status(&self, ui: &mut egui::Ui) {
        let control = self.control();
        let progress = LayoutProgress(Some(control));
        if ui
            .add_enabled(!progress.cancelled(), egui::Button::new("Stop").small())
            .on_hover_text("Stop the algorithm and discard its result")
            .clicked()
        {
            control.cancel();
        }
        if progress.cancelled() {
            ui.label(match self {
                Self::Layout(_) => "Stopping layout...",
                Self::Statistics(_) => "Stopping statistics...",
            });
            ui.add(egui::Spinner::new().size(12.0));
            return;
        }
        let step = control.step();
        if let Some(percent) = step.percent {
            ui.label(format!("{} ({percent}%)", step.name))
                .on_hover_text("Progress for the current step");
        } else {
            ui.label(step.name);
            ui.add(egui::Spinner::new().size(12.0));
        }
    }

    fn advance(&mut self, app: &mut RdfGlanceApp) -> Result<LayoutStatus, &'static str> {
        match self {
            Self::Layout(job) => job.advance(app),
            Self::Statistics(job) => job.advance(app),
        }
    }
}

impl LayoutJob {
    fn start_worker(&mut self, app: &mut RdfGlanceApp) -> Result<LayoutStatus, &'static str> {
        if self.progress().cancelled() {
            return Ok(LayoutStatus::Cancelled);
        }
        if !self.matches_request(app)
            || app
                .visible_nodes
                .layout_handle
                .as_ref()
                .is_some_and(|handle| Some(handle.join_handle.thread().id()) != self.force_thread)
        {
            return Ok(LayoutStatus::Stale);
        }
        app.visible_nodes
            .reap_finished_force_layout()
            .map_err(|_| "Force layout failed")?;
        if app.visible_nodes.layout_handle.is_some() {
            return Ok(LayoutStatus::Pending);
        }

        self.progress().stage("Preparing layout");
        let graph = &app.visible_nodes;
        let nodes = graph.nodes.read().map_err(|_| GRAPH_UNAVAILABLE)?.clone();
        if nodes.is_empty() {
            return Ok(LayoutStatus::Empty);
        }
        let snapshot = LayoutSnapshot {
            resolved_types: self.resolve_types(app, &nodes)?,
            nodes,
            edges: graph.edges.read().map_err(|_| GRAPH_UNAVAILABLE)?.clone(),
            positions: graph.positions.read().map_err(|_| GRAPH_UNAVAILABLE)?.clone(),
            shapes: graph.node_shapes.read().map_err(|_| GRAPH_UNAVAILABLE)?.clone(),
        };
        let algorithm = self.algorithm;
        let selected = self.selected_nodes.clone();
        let hidden = self.hidden_predicates.clone();
        let control = Arc::clone(&self.control);
        self.worker = Some(
            thread::Builder::new()
                .name("graph-layout".into())
                .spawn(move || snapshot.compute(algorithm, &selected, &hidden, LayoutProgress(Some(&control))))
                .map_err(|_| "Could not start layout algorithm")?,
        );
        Ok(LayoutStatus::Pending)
    }
}

impl LayoutSnapshot {
    fn compute(
        mut self,
        algorithm: LayoutAlgorithm,
        selected: &BTreeSet<IriIndex>,
        hidden: &SortedVec,
        progress: LayoutProgress<'_>,
    ) -> Option<CompletedLayout> {
        if progress.cancelled() {
            return None;
        }
        // Reuse the synchronous algorithms without sharing any of the live graph's locks.
        let mut graph = SortedNodeLayout {
            nodes: Arc::new(RwLock::new(std::mem::take(&mut self.nodes))),
            edges: Arc::new(RwLock::new(self.edges.clone())),
            positions: Arc::new(RwLock::new(self.positions.clone())),
            node_shapes: Arc::new(RwLock::new(std::mem::take(&mut self.shapes))),
            ..SortedNodeLayout::default()
        };
        run_prepared_layout(algorithm, &mut graph, selected, hidden, &self.resolved_types, progress);
        if !progress.stage("Applying layout") {
            return None;
        }
        self.nodes = Arc::into_inner(graph.nodes).unwrap().into_inner().unwrap();
        self.shapes = Arc::into_inner(graph.node_shapes).unwrap().into_inner().unwrap();
        Some(CompletedLayout {
            snapshot: self,
            positions: Arc::into_inner(graph.positions).unwrap().into_inner().unwrap(),
            edges: Arc::into_inner(graph.edges).unwrap().into_inner().unwrap(),
            orth_edges: graph.orth_edges,
            show_orthogonal: graph.show_orthogonal,
        })
    }
}

impl CompletedLayout {
    fn apply(self, graph: &mut SortedNodeLayout) -> Result<LayoutStatus, &'static str> {
        let nodes = graph.nodes.read().map_err(|_| GRAPH_UNAVAILABLE)?;
        let shapes = graph.node_shapes.read().map_err(|_| GRAPH_UNAVAILABLE)?;
        let mut positions = graph.positions.write().map_err(|_| GRAPH_UNAVAILABLE)?;
        let mut edges = graph.edges.write().map_err(|_| GRAPH_UNAVAILABLE)?;
        if *nodes != self.snapshot.nodes
            || *shapes != self.snapshot.shapes
            || *edges != self.snapshot.edges
            || positions.len() != self.snapshot.positions.len()
            || positions
                .iter()
                .zip(&self.snapshot.positions)
                .any(|(live, original)| live.pos != original.pos || live.locked != original.locked)
        {
            return Ok(LayoutStatus::Stale);
        }

        for (live, layout) in positions.iter_mut().zip(self.positions) {
            live.pos = layout.pos;
        }
        *edges = self.edges;
        graph.orth_edges = self.orth_edges;
        graph.show_orthogonal = self.show_orthogonal;
        Ok(LayoutStatus::Applied)
    }
}

impl RdfGlanceApp {
    pub fn background_algorithm_running(&self) -> bool {
        self.background_job.is_some()
    }

    pub(crate) fn start_layout_job(&mut self, algorithm: LayoutAlgorithm) {
        if !self.background_algorithm_running() {
            self.queue_background_job(BackgroundJob::Layout(LayoutJob::new(algorithm, self)));
        }
    }

    pub(crate) fn start_statistics_job(&mut self, algorithm: GraphAlgorithm) {
        if self.background_algorithm_running() {
            return;
        }
        match StatisticsJob::new(algorithm, self) {
            Ok(Some(job)) => self.queue_background_job(BackgroundJob::Statistics(job)),
            Ok(None) => {
                self.system_message =
                    SystemMessage::Info("No data to compute statistics. Add nodes to visual graph".into())
            }
            Err(message) => self.system_message = SystemMessage::Error(message.into()),
        }
    }

    fn queue_background_job(&mut self, job: BackgroundJob) {
        self.algorithm_notice = None;
        self.visible_nodes.algorithm_job_active = true;
        self.visible_nodes.stop_layout();
        self.background_job = Some(job);
    }

    pub(crate) fn show_algorithm_status(&self, ui: &mut egui::Ui) {
        if let Some(job) = &self.background_job {
            job.show_status(ui);
        } else if let Some(notice) = &self.algorithm_notice {
            ui.label(notice.text);
            ui.ctx()
                .request_repaint_after(notice.until.saturating_duration_since(Instant::now()));
        }
    }

    fn set_algorithm_notice(&mut self, text: &'static str, ctx: &egui::Context) {
        self.algorithm_notice = Some(AlgorithmNotice {
            text,
            until: Instant::now() + Duration::from_secs(3),
        });
        ctx.request_repaint();
    }

    pub(crate) fn poll_background_job(&mut self, ctx: &egui::Context) {
        if self
            .algorithm_notice
            .as_ref()
            .is_some_and(|notice| Instant::now() >= notice.until)
        {
            self.algorithm_notice = None;
            ctx.request_repaint();
        }
        if self.data_loading.is_some() {
            return;
        }
        let Some(mut job) = self.background_job.take() else {
            return;
        };
        let is_layout = matches!(&job, BackgroundJob::Layout(_));
        let status = job.advance(self);
        if status != Ok(LayoutStatus::Pending) {
            self.visible_nodes.algorithm_job_active = false;
        }
        match status {
            Ok(LayoutStatus::Pending) => {
                self.background_job = Some(job);
                ctx.request_repaint_after(Duration::from_millis(50));
            }
            Ok(LayoutStatus::Applied) => {
                if is_layout {
                    self.graph_state.pending_fit_selection = Some(false);
                }
                self.set_algorithm_notice(
                    if is_layout {
                        "Layout complete (100%)"
                    } else {
                        "Statistics complete (100%)"
                    },
                    ctx,
                );
            }
            Ok(LayoutStatus::Empty) => ctx.request_repaint(),
            Ok(LayoutStatus::Cancelled) => {
                self.set_algorithm_notice(
                    if is_layout {
                        "Layout stopped"
                    } else {
                        "Statistics stopped"
                    },
                    ctx,
                );
            }
            Ok(LayoutStatus::Stale) => {
                self.set_algorithm_notice(
                    if is_layout {
                        "Layout result discarded because the graph changed"
                    } else {
                        "Statistics result discarded because the graph changed"
                    },
                    ctx,
                );
            }
            Err(message) => {
                self.system_message = SystemMessage::Error(message.into());
                ctx.request_repaint();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::graph_styles::NodeStyle, uistate::layout::LayoutHandle};
    use egui::Pos2;
    use std::sync::{atomic::Ordering, mpsc};

    fn example_graph() -> RdfGlanceApp {
        let mut app = RdfGlanceApp::new(None, Vec::new());
        for index in 0..3 {
            app.visible_nodes.add_by_index(index);
            app.visible_nodes.positions.write().unwrap()[index as usize].pos =
                Pos2::new(100.0 * index as f32, 100.0 * index as f32);
        }
        *app.visible_nodes.edges.write().unwrap() = [(0, 1), (1, 2), (0, 2)]
            .into_iter()
            .map(|(from, to)| Edge {
                from,
                to,
                predicate: 1,
                bezier_distance: 0.0,
            })
            .collect();
        app
    }

    fn launch(app: &mut RdfGlanceApp, algorithm: LayoutAlgorithm) -> LayoutJob {
        app.start_layout_job(algorithm);
        let BackgroundJob::Layout(mut job) = app.background_job.take().unwrap() else {
            panic!("expected layout job");
        };
        assert_eq!(job.advance(app), Ok(LayoutStatus::Pending));
        assert!(job.worker.is_some());
        job
    }

    fn wait_for_thread<T>(handle: &JoinHandle<T>) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !handle.is_finished() {
            assert!(Instant::now() < deadline, "worker did not finish");
            thread::sleep(Duration::from_millis(1));
        }
    }

    fn finish(job: &mut LayoutJob, app: &mut RdfGlanceApp) -> LayoutStatus {
        wait_for_thread(job.worker.as_ref().unwrap());
        job.advance(app).unwrap()
    }

    fn wait_for_statistics(app: &RdfGlanceApp) {
        let Some(BackgroundJob::Statistics(job)) = &app.background_job else {
            panic!("expected statistics job");
        };
        wait_for_thread(job.worker.as_ref().unwrap());
    }

    #[test]
    fn statistics_blocks_layout_and_applies_to_current_table_order() {
        let mut app = example_graph();
        app.visible_nodes.edges.write().unwrap().truncate(2);
        let ctx = egui::Context::default();
        app.start_statistics_job(GraphAlgorithm::DegreeCentrality);
        app.poll_background_job(&ctx);
        app.start_layout_job(LayoutAlgorithm::LinearHorizontal);
        app.visible_nodes
            .start_layout_force(&app.persistent_data.config_data, &app.ui_state.hidden_predicates);
        assert!(app.visible_nodes.layout_handle.is_none());
        wait_for_statistics(&app);
        assert!(app.statistics_data.is_none());
        assert!(!app.visualization_style.use_size_overwrite);
        app.poll_background_job(&ctx);
        assert!(!app.background_algorithm_running());
        assert!(!app.visible_nodes.algorithm_job_active);
        assert_eq!(
            app.algorithm_notice.as_ref().unwrap().text,
            "Statistics complete (100%)"
        );

        app.start_statistics_job(GraphAlgorithm::ClosenessCentrality);
        app.poll_background_job(&ctx);
        let stats = app.statistics_data.as_mut().unwrap();
        stats.nodes.swap(0, 1);
        stats.results[0].swap_values(0, 1);
        app.visible_nodes.positions.write().unwrap()[0].pos.x += 50.0;
        wait_for_statistics(&app);
        app.poll_background_job(&ctx);

        let stats = app.statistics_data.as_ref().unwrap();
        assert_eq!(stats.nodes[0], (1, 1));
        assert_eq!(stats.results[0].get_data_vec(), &[1.0, 0.0, 0.0]);
        assert_eq!(stats.results[1].get_data_vec(), &[1.0, 0.0, 0.0]);
        assert!(app.visualization_style.use_size_overwrite);
        assert_eq!(app.graph_state.pending_fit_selection, None);
        app.start_layout_job(LayoutAlgorithm::LinearHorizontal);
        assert!(matches!(app.background_job, Some(BackgroundJob::Layout(_))));
    }

    #[test]
    fn statistics_discards_cancelled_or_stale_results() {
        let edits: [fn(&mut RdfGlanceApp); 5] = [
            |app| app.background_job.as_ref().unwrap().control().cancel(),
            |app| app.ui_state.hidden_predicates.add(1),
            |app| app.visible_nodes.edges.write().unwrap()[0].predicate = 2,
            |app| app.persistent_data.config_data.community_resolution += 0.5,
            |app| app.visible_nodes = example_graph().visible_nodes,
        ];
        for (index, edit) in edits.into_iter().enumerate() {
            let mut app = example_graph();
            let ctx = egui::Context::default();
            app.start_statistics_job(GraphAlgorithm::ClusteringLouvain);
            app.poll_background_job(&ctx);
            wait_for_statistics(&app);
            edit(&mut app);
            app.poll_background_job(&ctx);
            assert!(!app.background_algorithm_running());
            assert!(app.statistics_data.is_none());
            assert!(!app.visualization_style.use_color_overwrite);
            assert_eq!(
                app.algorithm_notice.as_ref().unwrap().text,
                if index == 0 {
                    "Statistics stopped"
                } else {
                    "Statistics result discarded because the graph changed"
                }
            );
        }
    }

    #[test]
    fn statistics_recomputes_cached_scores_after_filter_changes() {
        let mut app = example_graph();
        {
            let mut edges = app.visible_nodes.edges.write().unwrap();
            edges.truncate(2);
            edges[0].predicate = 42;
        }
        let ctx = egui::Context::default();
        for (hide, expected) in [(false, [0.0, 1.0, 0.0]), (true, [1.0, 1.0, 0.0])] {
            if hide {
                app.ui_state.hidden_predicates.add(1);
            }
            app.start_statistics_job(GraphAlgorithm::DegreeCentrality);
            app.poll_background_job(&ctx);
            wait_for_statistics(&app);
            app.poll_background_job(&ctx);
            let stats = app.statistics_data.as_ref().unwrap();
            assert_eq!(stats.results.len(), 1);
            assert_eq!(stats.results[0].get_data_vec(), &expected);
        }
    }

    #[test]
    fn applies_positions_and_edge_curves_only_after_polling() {
        let mut app = example_graph();
        let job = launch(&mut app, LayoutAlgorithm::LinearHorizontal);
        wait_for_thread(job.worker.as_ref().unwrap());
        assert_eq!(app.graph_state.pending_fit_selection, None);
        assert_eq!(app.visible_nodes.positions.read().unwrap()[0].pos, Pos2::ZERO);
        assert!(
            app.visible_nodes
                .edges
                .read()
                .unwrap()
                .iter()
                .all(|edge| edge.bezier_distance == 0.0)
        );

        app.background_job = Some(BackgroundJob::Layout(job));
        app.poll_background_job(&egui::Context::default());
        assert!(!app.background_algorithm_running());
        assert_eq!(app.graph_state.pending_fit_selection, Some(false));
        assert_eq!(app.algorithm_notice.as_ref().unwrap().text, "Layout complete (100%)");
        assert!(
            app.visible_nodes
                .positions
                .read()
                .unwrap()
                .iter()
                .all(|position| position.pos.y == 100.0)
        );
        assert!(
            app.visible_nodes
                .edges
                .read()
                .unwrap()
                .iter()
                .any(|edge| edge.bezier_distance > 0.0)
        );
    }

    #[test]
    fn stopping_waits_for_worker_checkpoint_and_does_not_allow_a_second_job() {
        let mut app = example_graph();
        app.start_layout_job(LayoutAlgorithm::Orthogonal);
        let Some(BackgroundJob::Layout(job)) = &mut app.background_job else {
            panic!("expected layout job");
        };
        let control = Arc::clone(&job.control);
        let (ready_tx, ready_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        job.worker = Some(thread::spawn(move || {
            let progress = LayoutProgress(Some(&control));
            assert!(progress.stage("Building routing channels"));
            assert!(progress.count("Routing edges", 3, 8));
            ready_tx.send(()).unwrap();
            release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert!(!progress.count("Routing edges", 4, 8));
            None
        }));
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        let step = job.control.step();
        assert_eq!(step.name, "Routing edges");
        assert_eq!(step.percent, Some(37));
        job.control.cancel();

        let ctx = egui::Context::default();
        app.poll_background_job(&ctx);
        app.start_layout_job(LayoutAlgorithm::Circular);
        app.start_statistics_job(GraphAlgorithm::DegreeCentrality);
        let Some(BackgroundJob::Layout(job)) = &app.background_job else {
            panic!("a stopping layout must keep the slot");
        };
        assert_eq!(job.algorithm, LayoutAlgorithm::Orthogonal);
        assert!(job.progress().cancelled());
        release_tx.send(()).unwrap();
        wait_for_thread(job.worker.as_ref().unwrap());
        app.poll_background_job(&ctx);
        assert!(!app.background_algorithm_running());
        assert_eq!(app.algorithm_notice.as_ref().unwrap().text, "Layout stopped");
        assert_eq!(app.graph_state.pending_fit_selection, None);
    }

    #[test]
    fn stopping_after_computation_but_before_polling_discards_the_result() {
        let mut app = example_graph();
        let job = launch(&mut app, LayoutAlgorithm::LinearHorizontal);
        wait_for_thread(job.worker.as_ref().unwrap());
        assert_eq!(job.control.step().name, "Applying layout");
        assert_eq!(job.control.step().percent, None);
        job.control.cancel();
        app.background_job = Some(BackgroundJob::Layout(job));

        app.poll_background_job(&egui::Context::default());

        assert!(!app.background_algorithm_running());
        assert_eq!(app.algorithm_notice.as_ref().unwrap().text, "Layout stopped");
        assert_eq!(app.graph_state.pending_fit_selection, None);
        assert_eq!(app.visible_nodes.positions.read().unwrap()[0].pos, Pos2::ZERO);
        assert!(
            app.visible_nodes
                .edges
                .read()
                .unwrap()
                .iter()
                .all(|edge| edge.bezier_distance == 0.0)
        );
    }

    #[test]
    fn leaves_edited_graph_untouched_when_result_is_stale() {
        let edits: [fn(&mut RdfGlanceApp); 5] = [
            |app| {
                app.visible_nodes.add_by_index(3);
            },
            |app| app.visible_nodes.positions.write().unwrap()[0].pos.x += 32.0,
            |app| app.visible_nodes.edges.write().unwrap()[0].predicate = 2,
            |app| app.visible_nodes.node_shapes.write().unwrap()[0].size.x += 5.0,
            |app| app.ui_state.hidden_predicates.add(1),
        ];
        for edit in edits {
            let mut app = example_graph();
            let job = launch(&mut app, LayoutAlgorithm::LinearHorizontal);
            edit(&mut app);
            let edited_position = app.visible_nodes.positions.read().unwrap()[0].pos;

            wait_for_thread(job.worker.as_ref().unwrap());
            app.background_job = Some(BackgroundJob::Layout(job));
            app.poll_background_job(&egui::Context::default());
            assert!(!app.background_algorithm_running());
            assert_eq!(app.graph_state.pending_fit_selection, None);
            assert_eq!(app.visible_nodes.positions.read().unwrap()[0].pos, edited_position);
            assert!(
                app.visible_nodes
                    .edges
                    .read()
                    .unwrap()
                    .iter()
                    .all(|edge| edge.bezier_distance == 0.0)
            );
        }
    }

    #[test]
    fn waits_for_force_layout_before_taking_snapshot() {
        let mut app = example_graph();
        let (release_tx, release_rx) = mpsc::channel();
        let positions = Arc::clone(&app.visible_nodes.positions);
        app.visible_nodes.stop_background_layout.store(false, Ordering::Relaxed);
        app.visible_nodes.layout_handle = Some(LayoutHandle {
            join_handle: thread::spawn(move || {
                release_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                positions.write().unwrap()[0].pos.y = -40.0;
            }),
            update_sender: mpsc::channel().0,
        });

        app.start_layout_job(LayoutAlgorithm::LinearHorizontal);
        assert!(app.visible_nodes.stop_background_layout.load(Ordering::Relaxed));
        let BackgroundJob::Layout(mut job) = app.background_job.take().unwrap() else {
            panic!("expected layout job");
        };
        assert_eq!(job.advance(&mut app), Ok(LayoutStatus::Pending));
        assert!(job.worker.is_none());

        release_tx.send(()).unwrap();
        wait_for_thread(&app.visible_nodes.layout_handle.as_ref().unwrap().join_handle);
        assert_eq!(job.advance(&mut app), Ok(LayoutStatus::Pending));
        assert!(app.visible_nodes.layout_handle.is_none());
        assert_eq!(finish(&mut job, &mut app), LayoutStatus::Applied);
        assert!(
            app.visible_nodes
                .positions
                .read()
                .unwrap()
                .iter()
                .all(|position| position.pos.y == 80.0)
        );
    }

    #[test]
    fn applies_orthogonal_routes_and_clears_them_on_relayout() {
        let mut app = example_graph();
        let mut job = launch(&mut app, LayoutAlgorithm::Orthogonal);
        assert_eq!(finish(&mut job, &mut app), LayoutStatus::Applied);
        assert!(app.visible_nodes.show_orthogonal);
        let routes = &app.visible_nodes.orth_edges.as_ref().unwrap().edges;
        assert_eq!(routes.len(), 3);
        assert!(routes.iter().all(|edge| edge.control_points.len() >= 2));

        let mut job = launch(&mut app, LayoutAlgorithm::LinearHorizontal);
        assert_eq!(finish(&mut job, &mut app), LayoutStatus::Applied);
        assert!(!app.visible_nodes.show_orthogonal);
        assert!(app.visible_nodes.orth_edges.is_none());
    }

    #[test]
    fn multipartite_uses_resolved_type_priorities_and_rejects_changed_priorities() {
        let mut app = example_graph();
        {
            let mut rdf = app.rdf_data.write().unwrap();
            let a = rdf.node_data.indexers.get_type_index("ex:A");
            let b = rdf.node_data.indexers.get_type_index("ex:B");
            for (iri, types) in [("ex:First", vec![a, b]), ("ex:Second", vec![a]), ("ex:Third", vec![b])] {
                let index = rdf.node_data.get_node_index_or_insert(iri, false);
                rdf.node_data.get_node_by_index_mut(index).unwrap().1.types = types;
            }
            app.visualization_style.node_styles.insert(
                a,
                NodeStyle {
                    priority: 2,
                    ..NodeStyle::default()
                },
            );
            app.visualization_style.node_styles.insert(
                b,
                NodeStyle {
                    priority: 1,
                    ..NodeStyle::default()
                },
            );
        }

        let mut job = launch(&mut app, LayoutAlgorithm::Multipartite);
        assert_eq!(finish(&mut job, &mut app), LayoutStatus::Applied);
        {
            let positions = app.visible_nodes.positions.read().unwrap();
            assert_eq!(positions[0].pos.x, positions[1].pos.x);
            assert_ne!(positions[0].pos.x, positions[2].pos.x);
        }

        let mut job = launch(&mut app, LayoutAlgorithm::Multipartite);
        let style = app
            .visualization_style
            .node_styles
            .values_mut()
            .find(|style| style.priority == 1)
            .unwrap();
        style.priority = 3;
        assert_eq!(finish(&mut job, &mut app), LayoutStatus::Stale);
    }
}
