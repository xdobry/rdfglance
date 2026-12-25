use std::collections::BTreeSet;

use egui::Pos2;

use super::{LayoutOrientation, LayoutProgress};
use crate::{IriIndex, support::SortedVec, uistate::layout::SortedNodeLayout};
use rust_sugiyama::{configure::Config, from_vertices_and_edges};

pub(super) fn hierarchical_layout(
    visible_nodes: &mut SortedNodeLayout,
    selected_nodes: &BTreeSet<IriIndex>,
    hidden_predicates: &SortedVec,
    layout_orientation: LayoutOrientation,
    progress: LayoutProgress<'_>,
) {
    let node_indexes: Vec<(u32, (f64, f64))> = if let Ok(nodes) = visible_nodes.nodes.read() {
        if selected_nodes.len() < 2 {
            if let Ok(node_shapes) = visible_nodes.node_shapes.read() {
                node_shapes
                    .iter()
                    .enumerate()
                    .map(|(idx, node_shape)| {
                        let size = match layout_orientation {
                            LayoutOrientation::Horizontal => (node_shape.size.x as f64, node_shape.size.y as f64),
                            LayoutOrientation::Vertical => (node_shape.size.y as f64, node_shape.size.x as f64),
                        };
                        (idx as u32, size)
                    })
                    .collect()
            } else {
                return;
            }
        } else {
            if let Ok(node_shapes) = visible_nodes.node_shapes.read() {
                selected_nodes
                    .iter()
                    .filter_map(
                        |selected_node| match nodes.binary_search_by(|e| e.node_index.cmp(selected_node)) {
                            Ok(idx) => {
                                let size = match layout_orientation {
                                    LayoutOrientation::Horizontal => {
                                        (node_shapes[idx].size.x as f64, node_shapes[idx].size.y as f64)
                                    }
                                    LayoutOrientation::Vertical => {
                                        (node_shapes[idx].size.y as f64, node_shapes[idx].size.x as f64)
                                    }
                                };
                                Some((idx as u32, size))
                            }
                            Err(_) => None,
                        },
                    )
                    .collect()
            } else {
                return;
            }
        }
    } else {
        return;
    };
    let edges: Vec<(u32, u32)> = if let Ok(edges) = visible_nodes.edges.read() {
        let mut layout_edges = Vec::new();
        for (index, e) in edges.iter().enumerate() {
            if !progress.count("Filtering layout edges", index, edges.len()) {
                return;
            }
            if e.from != e.to
                && !hidden_predicates.contains(e.predicate)
                && node_indexes
                    .iter()
                    .any(|(idx, _)| *idx as usize == e.from || *idx as usize == e.to)
            {
                layout_edges.push((e.from as u32, e.to as u32));
            }
        }
        layout_edges
    } else {
        return;
    };
    if !progress.stage("Computing layers (Sugiyama)") {
        return;
    }
    let layouts = from_vertices_and_edges(
        &node_indexes,
        &edges,
        &Config {
            vertex_spacing: 30.0,
            ..Default::default()
        },
    );
    let total = layouts.iter().map(|(layout, _, _)| layout.len()).sum();
    if let Ok(mut positions) = visible_nodes.positions.write() {
        for (index, (node_index, (x, y))) in layouts.into_iter().flat_map(|(layout, _, _)| layout).enumerate() {
            if !progress.count("Placing nodes", index, total) {
                return;
            }
            let position = match layout_orientation {
                LayoutOrientation::Horizontal => Pos2::new(x as f32, -y as f32),
                LayoutOrientation::Vertical => Pos2::new(-y as f32, x as f32),
            };
            positions[node_index].pos = position;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uistate::layout::{Edge, NodeLayout};
    use rust_sugiyama::{configure::Config, from_edges};

    #[test]
    fn hierarchical_layout_handles_self_reference() {
        for orientation in [LayoutOrientation::Horizontal, LayoutOrientation::Vertical] {
            let mut graph = SortedNodeLayout::new();
            graph.add(NodeLayout::new(0));
            graph.positions.write().unwrap()[0].pos = Pos2::new(1000.0, 1000.0);
            graph.edges.write().unwrap().push(Edge {
                from: 0,
                to: 0,
                predicate: 1,
                bezier_distance: 0.0,
            });

            hierarchical_layout(
                &mut graph,
                &BTreeSet::new(),
                &SortedVec::new(),
                orientation,
                LayoutProgress::default(),
            );

            let position = graph.positions.read().unwrap()[0].pos;
            assert!(position.x.is_finite() && position.y.is_finite());
            assert_ne!(position, Pos2::new(1000.0, 1000.0));
            let edges = graph.edges.read().unwrap();
            assert_eq!(edges.len(), 1);
            assert_eq!((edges[0].from, edges[0].to), (0, 0));
        }
    }

    #[test]
    fn hierarchical_layout_handles_self_reference_with_other_cycles() {
        let mut graph = SortedNodeLayout::new();
        graph.add(NodeLayout::new(0));
        graph.add(NodeLayout::new(1));
        *graph.edges.write().unwrap() = [(0, 0), (0, 1), (1, 0)]
            .into_iter()
            .map(|(from, to)| Edge {
                from,
                to,
                predicate: 1,
                bezier_distance: 0.0,
            })
            .collect();

        hierarchical_layout(
            &mut graph,
            &BTreeSet::new(),
            &SortedVec::new(),
            LayoutOrientation::Horizontal,
            LayoutProgress::default(),
        );

        let positions = graph.positions.read().unwrap();
        assert!(
            positions
                .iter()
                .all(|position| position.pos.x.is_finite() && position.pos.y.is_finite())
        );
        assert_ne!(positions[0].pos, positions[1].pos);
        assert_eq!(graph.edges.read().unwrap().len(), 3);
    }

    #[test]
    fn test_sugiyama_lib() {
        let edges = [
            (0, 1),
            //
            (1, 2),
            (1, 3),
            (1, 4),
            (1, 5),
            (1, 6),
            //
            (3, 7),
            (3, 8),
            //
            (4, 7),
            (4, 8),
            //
            (5, 7),
            (5, 8),
            //
            (6, 7),
            (6, 8),
            //
            (7, 9),
            //
            (8, 9),
        ];

        let layouts = from_edges(
            &edges,
            &Config {
                vertex_spacing: 20.0,
                ..Default::default()
            },
        );

        for (layout, width, height) in layouts {
            println!("Coordinates: {:?}", layout);
            println!("width: {width}, height: {height}");
        }
    }
}
