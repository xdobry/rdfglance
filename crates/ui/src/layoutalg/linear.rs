use std::collections::{BTreeSet, HashMap};

use egui::{Pos2, Rect};

use crate::{
    IriIndex,
    layoutalg::{
        LayoutOrientation, LayoutProgress,
        circular::{GEdge, find_components, gen_adj_start_node, random_dfs},
    },
    support::SortedVec,
    uistate::layout::SortedNodeLayout,
};

pub(super) fn linear_layout(
    visible_nodes: &mut SortedNodeLayout,
    selected_nodes: &BTreeSet<IriIndex>,
    hidden_predicates: &SortedVec,
    layout_orientation: LayoutOrientation,
    progress: LayoutProgress<'_>,
) {
    let node_indexes: Vec<usize> = if let Ok(nodes) = visible_nodes.nodes.read() {
        if selected_nodes.len() < 3 {
            (0..nodes.len()).collect()
        } else {
            selected_nodes
                .iter()
                .filter_map(|selected_node| nodes.binary_search_by(|e| e.node_index.cmp(selected_node)).ok())
                .collect()
        }
    } else {
        return;
    };
    if node_indexes.len() < 2 {
        return;
    }
    let mut edge_indexes: HashMap<(usize, usize), Vec<usize>> = HashMap::new();
    let edges: Vec<GEdge> = if let Ok(edges) = visible_nodes.edges.read() {
        let mut layout_edges = Vec::new();
        for (e_index, e) in edges.iter().enumerate() {
            if !progress.count("Filtering layout edges", e_index, edges.len()) {
                return;
            }
            if !hidden_predicates.contains(e.predicate)
                && (node_indexes.contains(&e.from) || node_indexes.contains(&e.to))
            {
                edge_indexes.entry((e.from, e.to)).or_default().push(e_index);
                layout_edges.push(GEdge { from: e.from, to: e.to });
            }
        }
        layout_edges
    } else {
        return;
    };
    let mut rect = Rect::NOTHING;
    if let Ok(positions) = visible_nodes.positions.read() {
        for node_idx in node_indexes.iter() {
            let pos = positions[*node_idx];
            rect.extend_with(pos.pos);
        }
    } else {
        return;
    }
    let center = rect.center();
    let spacing = 50.0;
    let mut start_pos = match layout_orientation {
        LayoutOrientation::Horizontal => rect.left(),
        LayoutOrientation::Vertical => rect.top(),
    };
    let mut order: Vec<usize> = Vec::with_capacity(node_indexes.len());
    if !progress.stage("Finding connected components") {
        return;
    }
    let Some(components) = find_components(&edges, &node_indexes, progress) else {
        return;
    };
    for (index, component) in components.iter().enumerate() {
        if !progress.count("Ordering components", index, components.len()) {
            return;
        }
        if component.len() > 2 {
            if let Ok(mut edges) = visible_nodes.edges.write() {
                let mut comp_edges = Vec::new();
                for e in edges.iter() {
                    if progress.cancelled() {
                        return;
                    }
                    if component.contains(&e.from) || component.contains(&e.to) {
                        comp_edges.push(GEdge { from: e.from, to: e.to });
                    }
                }
                let (adj_map, start_node) = gen_adj_start_node(&comp_edges);
                let Some(best_order) = random_dfs(&adj_map, start_node, &mut rand::rng(), progress) else {
                    return;
                };
                for comp_edge in comp_edges.iter() {
                    if progress.cancelled() {
                        return;
                    }
                    if comp_edge.from == comp_edge.to {
                        continue;
                    }
                    if let Some(e_indexes) = edge_indexes.get(&(comp_edge.from, comp_edge.to)) {
                        let index_from = best_order.iter().position(|x| *x == comp_edge.from).unwrap();
                        let index_to = best_order.iter().position(|x| *x == comp_edge.to).unwrap();
                        let mut add: f32 = 0.0;
                        for e_index in e_indexes.iter() {
                            edges[*e_index].bezier_distance =
                                spacing * ((index_to as f32 - index_from as f32).abs() - 1.0) + add;
                            add += 5.0;
                        }
                    }
                }
                order.extend(best_order);
            } else {
                return;
            }
        } else {
            order.extend(component);
        }
    }
    if let Ok(node_shapes) = visible_nodes.node_shapes.read()
        && let Ok(mut positions) = visible_nodes.positions.write()
    {
        for (index, node_idx) in order.iter().enumerate() {
            if !progress.count("Placing nodes", index, order.len()) {
                return;
            }
            if let Some(pos) = positions.get_mut(*node_idx) {
                match layout_orientation {
                    LayoutOrientation::Horizontal => {
                        let node_size = node_shapes[*node_idx].size.x;
                        pos.pos = Pos2::new(start_pos + node_size * 0.5, center.y);
                        start_pos += node_size + spacing;
                    }
                    LayoutOrientation::Vertical => {
                        let node_size = node_shapes[*node_idx].size.y;
                        pos.pos = Pos2::new(center.x, start_pos + node_size * 0.5);
                        start_pos += node_size + spacing;
                    }
                }
            }
        }
    }
}
