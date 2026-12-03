pub mod circular;
pub mod force;
pub mod hierarchical;
pub mod linear;
pub mod multipartite;
pub mod ortho;
pub mod overlap;
pub mod spectral;

use std::{
    collections::BTreeSet,
    sync::{Arc, RwLock},
};

use strum_macros::{Display, EnumIter};

use crate::{
    IriIndex,
    domain::{RdfData, graph_styles::GVisualizationStyle},
    support::SortedVec,
    uistate::layout::SortedNodeLayout,
};

#[derive(Debug, Clone, Copy, EnumIter, Display, PartialEq)]
pub enum LayoutAlgorithm {
    #[strum(to_string = "Cicular")]
    Circular,
    #[strum(to_string = "Hierarchical Horizontal")]
    HierarchicalHorizontal,
    #[strum(to_string = "Hierarchical Vertical")]
    HierarchicalVertical,
    #[strum(to_string = "Linear Horizontal")]
    LinearHorizontal,
    #[strum(to_string = "Linear Vertical")]
    LinearVertical,
    #[strum(to_string = "Multipartite")]
    Multipartite,
    #[strum(to_string = "Spectral")]
    Spectral,
    #[strum(to_string = "Node Overlap Removal")]
    NodeOverlapRemoval,
    #[strum(to_string = "Orthogonal Edge Routing")]
    Orthogonal,
}

pub fn run_layout_algorithm(
    algorithm: LayoutAlgorithm,
    visible_nodes: &mut SortedNodeLayout,
    selected_nodes: &BTreeSet<IriIndex>,
    hidden_predicates: &SortedVec,
    visualization_style: &GVisualizationStyle,
    rdf_data: Arc<RwLock<RdfData>>,
) {
    visible_nodes.reset_edge_curves(hidden_predicates);
    let mut remove_orth = true;
    match algorithm {
        LayoutAlgorithm::Circular => {
            circular::circular_layout(visible_nodes, selected_nodes, hidden_predicates);
        }
        LayoutAlgorithm::HierarchicalHorizontal => {
            hierarchical::hierarchical_layout(
                visible_nodes,
                selected_nodes,
                hidden_predicates,
                LayoutOrientation::Horizontal,
            );
        }
        LayoutAlgorithm::HierarchicalVertical => {
            hierarchical::hierarchical_layout(
                visible_nodes,
                selected_nodes,
                hidden_predicates,
                LayoutOrientation::Vertical,
            );
        }
        LayoutAlgorithm::LinearHorizontal => {
            linear::linear_layout(
                visible_nodes,
                selected_nodes,
                hidden_predicates,
                LayoutOrientation::Horizontal,
            );
        }
        LayoutAlgorithm::LinearVertical => {
            linear::linear_layout(
                visible_nodes,
                selected_nodes,
                hidden_predicates,
                LayoutOrientation::Vertical,
            );
        }
        LayoutAlgorithm::Multipartite => {
            multipartite::multipartite_layout(
                visible_nodes,
                selected_nodes,
                hidden_predicates,
                visualization_style,
                rdf_data,
            );
        }
        LayoutAlgorithm::Spectral => {
            spectral::spectral_layout(visible_nodes, selected_nodes, hidden_predicates);
        }
        LayoutAlgorithm::NodeOverlapRemoval => {
            overlap::nachmanson_layout(visible_nodes, selected_nodes);
        }
        LayoutAlgorithm::Orthogonal => {
            ortho::orthogonal_edge_routing(visible_nodes, selected_nodes, hidden_predicates);
            remove_orth = false;
        }
    }
    if remove_orth {
        visible_nodes.show_orthogonal = false;
        visible_nodes.orth_edges = None;
    }
}

pub enum LayoutOrientation {
    Horizontal,
    Vertical,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::uistate::{
        app::RdfGlanceApp,
        layout::{Edge, NodeLayout},
    };

    #[test]
    fn test_layout_starts_reset_linear_edge_curves() {
        let mut app = RdfGlanceApp::new(None, Vec::new());
        for index in 0..3 {
            app.visible_nodes.add(NodeLayout::new(index));
        }
        *app.visible_nodes.edges.write().unwrap() = vec![
            Edge {
                from: 0,
                to: 1,
                predicate: 1,
                bezier_distance: 0.0,
            },
            Edge {
                from: 1,
                to: 2,
                predicate: 1,
                bezier_distance: 0.0,
            },
            Edge {
                from: 0,
                to: 2,
                predicate: 1,
                bezier_distance: 0.0,
            },
        ];
        let selected_nodes = BTreeSet::new();
        let hidden_predicates = SortedVec::new();

        for next_layout in [None, Some(LayoutAlgorithm::Circular)] {
            run_layout_algorithm(
                LayoutAlgorithm::LinearHorizontal,
                &mut app.visible_nodes,
                &selected_nodes,
                &hidden_predicates,
                &app.visualization_style,
                app.rdf_data.clone(),
            );
            assert!(
                app.visible_nodes
                    .edges
                    .read()
                    .unwrap()
                    .iter()
                    .any(|edge| edge.bezier_distance != 0.0)
            );

            if let Some(algorithm) = next_layout {
                run_layout_algorithm(
                    algorithm,
                    &mut app.visible_nodes,
                    &selected_nodes,
                    &hidden_predicates,
                    &app.visualization_style,
                    app.rdf_data.clone(),
                );
            } else {
                app.visible_nodes
                    .start_layout_force(&app.persistent_data.config_data, &hidden_predicates);
                #[cfg(not(target_arch = "wasm32"))]
                {
                    app.visible_nodes.stop_layout();
                    app.visible_nodes
                        .layout_handle
                        .take()
                        .unwrap()
                        .join_handle
                        .join()
                        .unwrap();
                }
            }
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
}
