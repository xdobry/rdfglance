use crate::{
    IriIndex, RdfData, RdfGlanceApp,
    support::SortedVec,
    ui::graph_view::{NeighborPos, update_layout_edges},
};
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

pub const DEFAULT_MAX_PATHS: usize = 50;
pub const DEFAULT_MAX_DEPTH: usize = 10;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectionDirection {
    #[default]
    Both,
    Reference,
    Reverse,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct ShortestPaths {
    pub shortest_depth: Option<usize>,
    pub paths: Vec<Vec<IriIndex>>,
    pub paths_truncated: bool,
}

pub fn find_shortest_paths(
    rdf_data: &RdfData,
    start: IriIndex,
    goal: IriIndex,
    hidden_predicates: &SortedVec,
    direction: ConnectionDirection,
    max_depth: usize,
    max_paths: usize,
) -> ShortestPaths {
    if start == goal {
        return ShortestPaths {
            shortest_depth: Some(0),
            paths: vec![vec![start]],
            paths_truncated: false,
        };
    }
    let mut distances = HashMap::new();
    let mut predecessors = BTreeMap::<IriIndex, Vec<IriIndex>>::new();
    let mut queue = VecDeque::new();
    let mut shortest_depth = None;
    distances.insert(start, 0usize);
    queue.push_back(start);

    while let Some(current) = queue.pop_front() {
        let depth = distances[&current];
        if depth >= max_depth || shortest_depth.is_some_and(|shortest| depth >= shortest) {
            continue;
        }
        let Some((_, node)) = rdf_data.node_data.get_node_by_index(current) else {
            continue;
        };
        let mut neighbors = BTreeSet::new();
        if matches!(direction, ConnectionDirection::Both | ConnectionDirection::Reference) {
            neighbors.extend(
                node.references
                    .iter()
                    .filter(|(predicate, _)| !hidden_predicates.contains(*predicate))
                    .map(|(_, node_index)| *node_index),
            );
        }
        if matches!(direction, ConnectionDirection::Both | ConnectionDirection::Reverse) {
            neighbors.extend(
                node.reverse_references
                    .iter()
                    .filter(|(predicate, _)| !hidden_predicates.contains(*predicate))
                    .map(|(_, node_index)| *node_index),
            );
        }

        for neighbor in neighbors {
            let next_depth = depth + 1;
            match distances.get(&neighbor).copied() {
                None => {
                    distances.insert(neighbor, next_depth);
                    predecessors.insert(neighbor, vec![current]);
                    if neighbor == goal {
                        shortest_depth = Some(next_depth);
                    } else {
                        queue.push_back(neighbor);
                    }
                }
                Some(known_depth) if known_depth == next_depth => {
                    predecessors.entry(neighbor).or_default().push(current);
                }
                _ => {}
            }
        }
    }

    let Some(shortest_depth) = shortest_depth else {
        return ShortestPaths::default();
    };
    let mut paths = Vec::new();
    let mut reverse_path = vec![goal];
    let mut stack = vec![(goal, 0usize)];
    let mut paths_truncated = false;
    while let Some((current, predecessor_index)) = stack.last_mut() {
        if *current == start {
            paths.push(reverse_path.iter().rev().copied().collect());
            stack.pop();
            reverse_path.pop();
            if paths.len() > max_paths {
                paths.pop();
                paths_truncated = true;
                break;
            }
            continue;
        }
        let Some(node_predecessors) = predecessors.get(current) else {
            stack.pop();
            reverse_path.pop();
            continue;
        };
        if *predecessor_index >= node_predecessors.len() {
            stack.pop();
            reverse_path.pop();
            continue;
        }
        let predecessor = node_predecessors[*predecessor_index];
        *predecessor_index += 1;
        reverse_path.push(predecessor);
        stack.push((predecessor, 0));
    }

    ShortestPaths {
        shortest_depth: Some(shortest_depth),
        paths,
        paths_truncated,
    }
}

pub fn add_paths_to_working_graph(app: &mut RdfGlanceApp, paths: &[Vec<IriIndex>]) -> Result<bool, String> {
    let Some(start) = paths.first().and_then(|path| path.first()).copied() else {
        return Ok(false);
    };
    let data = app.rdf_data.read().map_err(|_| "dataset lock is poisoned")?;
    let nodes_to_add: Vec<_> = paths
        .iter()
        .flat_map(|path| path.iter().map(|node_index| (start, *node_index)))
        .collect();
    let mut neighbors = NeighborPos::new();
    let added = neighbors.add_many(&mut app.visible_nodes, &nodes_to_add, &app.persistent_data.config_data);
    if added {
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
    Ok(added)
}

impl RdfGlanceApp {
    pub fn find_connections(&mut self) {
        let mut selected = self.ui_state.selected_nodes.iter();
        let (Some(start), Some(goal)) = (selected.next().copied(), selected.next().copied()) else {
            return;
        };
        let Ok(rdf_data) = self.rdf_data.read() else {
            return;
        };
        let paths = find_shortest_paths(
            &rdf_data,
            start,
            goal,
            &self.ui_state.hidden_predicates,
            ConnectionDirection::Both,
            DEFAULT_MAX_DEPTH,
            DEFAULT_MAX_PATHS,
        );
        drop(rdf_data);
        let _ = add_paths_to_working_graph(self, &paths.paths);
    }
}
