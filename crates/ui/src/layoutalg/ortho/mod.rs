use std::collections::BTreeSet;

use egui::Rect;

use super::LayoutProgress;
use crate::{
    IriIndex,
    layoutalg::ortho::{
        routing::{
            create_routing_graph_with_progress, map_routes_to_segments_with_progress, route_edges_with_progress,
        },
        routing_slots::{calculate_edge_routes_with_progress, create_channel_connectors_with_progress},
        sizelayout::resize_channels_with_progress,
    },
    support::SortedVec,
    uistate::layout::{Edge, OrthEdge, OrthEdges, SortedNodeLayout},
};

pub mod channels;
pub mod route_sorting;
pub mod routing;
pub mod routing_slots;
pub mod sizelayout;

#[cfg(feature = "debug-orth")]
#[macro_export]
macro_rules! dbgorth {
    ($($arg:tt)*) => { tracing::trace!($($arg)*); }
}

#[cfg(not(feature = "debug-orth"))]
#[macro_export]
macro_rules! dbgorth {
    ($($arg:tt)*) => {};
}

pub(super) fn orthogonal_edge_routing(
    visible_nodes: &mut SortedNodeLayout,
    _selected_nodes: &BTreeSet<IriIndex>,
    hidden_predicates: &SortedVec,
    progress: LayoutProgress<'_>,
) {
    if let Ok(edges) = visible_nodes.edges.read()
        && let Ok(mut positions) = visible_nodes.positions.write()
        && let Ok(node_shapes) = visible_nodes.node_shapes.read()
    {
        /*
        let boxes: Vec<Rect> = nodes.iter().zip(positions.iter().zip(node_shapes.iter()))
            .filter(|(node,_c)| selected_nodes.contains(&node.node_index))
            .map(|(_node,(pos, shape))|
                Rect::from_center_size(pos.pos, shape.size)
            ).collect();
            */
        // We just take all nodes not only the selected ones for now
        let mut boxes: Vec<Rect> = positions
            .iter()
            .zip(node_shapes.iter())
            .map(|(pos, shape)| Rect::from_center_size(pos.pos, shape.size))
            .collect();
        let g_edges: Vec<Edge> = edges
            .iter()
            .filter(|e| !hidden_predicates.contains(e.predicate) && e.from != e.to)
            .map(|e| Edge {
                from: e.from,
                to: e.to,
                predicate: e.predicate,
                bezier_distance: 0.0,
            })
            .collect();

        if !progress.stage("Building routing channels") {
            return;
        }
        let Some(mut routing_graph) = create_routing_graph_with_progress(&boxes, progress) else {
            return;
        };
        if !progress.stage("Creating channel connectors") {
            return;
        }
        let Some(mut channel_connectors) = create_channel_connectors_with_progress(&routing_graph, &boxes, progress)
        else {
            return;
        };
        let Some(routes) = route_edges_with_progress(&routing_graph, &g_edges, &boxes, progress) else {
            return;
        };
        if !progress.stage("Assigning edge legs") {
            return;
        }
        let Some(graph_edge_routes) = calculate_edge_routes_with_progress(
            &routing_graph,
            &mut channel_connectors,
            &g_edges,
            &routes,
            &boxes,
            progress,
        ) else {
            return;
        };
        if progress.cancelled() {
            return;
        }

        let min_channel_sizes_vertical: Vec<f32> = graph_edge_routes
            .channel_slots
            .iter()
            .take(routing_graph.vchannels.len())
            .map(|c| 20.0 + (*c as f32) * 8.0)
            .collect();
        let min_channel_sizes_horizontal: Vec<f32> = graph_edge_routes
            .channel_slots
            .iter()
            .skip(routing_graph.vchannels.len())
            .map(|c| 20.0 + (*c as f32) * 8.0)
            .collect();
        if !resize_channels_with_progress(
            &mut routing_graph,
            &mut boxes,
            &min_channel_sizes_vertical,
            &min_channel_sizes_horizontal,
            progress,
        ) {
            return;
        }

        if !progress.stage("Building edge geometry") {
            return;
        }
        let Some(route_segments) =
            map_routes_to_segments_with_progress(&routing_graph, &boxes, &routes, &graph_edge_routes, progress)
        else {
            return;
        };
        for (pos, rect) in positions.iter_mut().zip(boxes.iter()) {
            pos.pos = rect.center();
        }
        let orth_edges = OrthEdges {
            edges: route_segments
                .into_iter()
                .enumerate()
                .map(|(i, segs)| OrthEdge {
                    from_node: g_edges[i].from,
                    to_node: g_edges[i].to,
                    predicate: g_edges[i].predicate,
                    control_points: segs,
                })
                .collect(),
        };
        visible_nodes.orth_edges = Some(orth_edges);
        visible_nodes.show_orthogonal = true;
    }
}
