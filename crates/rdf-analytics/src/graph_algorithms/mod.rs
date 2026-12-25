pub mod betweenness_centrality;
pub mod closeness_centrality;
pub mod degree;
pub mod eigenvector;
pub mod k_core;
pub mod louvain;
pub mod page_rank;
pub mod spectral_clustering;
pub mod utils;

use crate::{ClusteringConfig, Edge, graph_algorithms::utils::normalize, progress::AlgorithmProgress};
use rdf_core::SortedVec;
use strum_macros::{Display, EnumIter};

#[derive(Debug, Clone, Copy, EnumIter, Display, PartialEq)]
pub enum GraphAlgorithm {
    #[strum(to_string = "Degree Centrality")]
    DegreeCentrality,
    #[strum(to_string = "Betweenness Centrality")]
    BetweennessCentrality,
    #[strum(to_string = "Closeness Centrality")]
    ClosenessCentrality,
    #[strum(to_string = "K-Core Centrality")]
    KCoreCentrality,
    #[strum(to_string = "Eigenvector Centrality")]
    EigenvectorCentrality,
    #[strum(to_string = "Page rank")]
    PageRank,
    #[strum(to_string = "Reverse page rank")]
    ReversePageRank,
    #[strum(to_string = "Clustering (Louvain)")]
    ClusteringLouvain,
    #[strum(to_string = "Clustering (Spectral)")]
    ClusteringSpectral,
}

#[derive(Debug, Clone, Copy, Display, PartialEq)]
pub enum StatisticValue {
    #[strum(to_string = "Degree Centrality")]
    DegreeCentrality,
    #[strum(to_string = "Betweenness Centrality")]
    BetweennessCentrality,
    #[strum(to_string = "Closeness Centrality")]
    ClosenessCentrality,
    #[strum(to_string = "K-Core Centrality")]
    KCoreCentrality,
    #[strum(to_string = "Eigenvector Centrality")]
    EigenvectorCentrality,
    #[strum(to_string = "Page rank")]
    PageRank,
    #[strum(to_string = "Reverse page rank")]
    ReversePageRank,
    #[strum(to_string = "Clustering (Louvain)")]
    ClusteringLouvain,
    #[strum(to_string = "Clustering (Spectral)")]
    ClusteringSpectral,
    #[strum(to_string = "Fiedler Vector")]
    FiedlerVector,
}

impl GraphAlgorithm {
    pub fn is_clustering(&self) -> bool {
        matches!(self, GraphAlgorithm::ClusteringLouvain) || matches!(self, GraphAlgorithm::ClusteringSpectral)
    }
    pub fn get_statistics_values(&self) -> Vec<StatisticValue> {
        match self {
            GraphAlgorithm::DegreeCentrality => vec![StatisticValue::DegreeCentrality],
            GraphAlgorithm::BetweennessCentrality => vec![StatisticValue::BetweennessCentrality],
            GraphAlgorithm::ClosenessCentrality => vec![StatisticValue::ClosenessCentrality],
            GraphAlgorithm::KCoreCentrality => vec![StatisticValue::KCoreCentrality],
            GraphAlgorithm::EigenvectorCentrality => vec![StatisticValue::EigenvectorCentrality],
            GraphAlgorithm::PageRank => vec![StatisticValue::PageRank],
            GraphAlgorithm::ReversePageRank => vec![StatisticValue::ReversePageRank],
            GraphAlgorithm::ClusteringLouvain => vec![StatisticValue::ClusteringLouvain],
            GraphAlgorithm::ClusteringSpectral => {
                vec![StatisticValue::ClusteringSpectral, StatisticValue::FiedlerVector]
            }
        }
    }
}

pub struct ClusterResult {
    pub cluster_size: u32,
    pub node_cluster: Vec<u32>,
    pub parameters: Option<Vec<f32>>,
}

pub fn run_algorithm(
    algorithm: GraphAlgorithm,
    nodes_len: usize,
    edges: &[Edge],
    hidden_predicates: &SortedVec,
) -> Vec<f32> {
    run_algorithm_with_progress(
        algorithm,
        nodes_len,
        edges,
        hidden_predicates,
        AlgorithmProgress::default(),
    )
    .unwrap()
}

pub fn run_algorithm_with_progress(
    algorithm: GraphAlgorithm,
    nodes_len: usize,
    edges: &[Edge],
    hidden_predicates: &SortedVec,
    progress: AlgorithmProgress<'_>,
) -> Option<Vec<f32>> {
    if !progress.stage("Preparing statistics") {
        return None;
    }
    let values = match algorithm {
        GraphAlgorithm::BetweennessCentrality => {
            betweenness_centrality::compute_with_progress(nodes_len, edges, hidden_predicates, progress)?
                .into_iter()
                .map(|result| result.node_betweenness)
                .collect()
        }
        GraphAlgorithm::DegreeCentrality => {
            degree::compute_with_progress(nodes_len, edges, hidden_predicates, progress)?
        }
        GraphAlgorithm::ClosenessCentrality => {
            closeness_centrality::compute_with_progress(nodes_len, edges, hidden_predicates, progress)?
        }
        GraphAlgorithm::KCoreCentrality => {
            k_core::compute_with_progress(nodes_len, edges, hidden_predicates, progress)?
        }
        GraphAlgorithm::EigenvectorCentrality => {
            eigenvector::compute_with_progress(nodes_len, edges, hidden_predicates, progress)?
        }
        GraphAlgorithm::PageRank | GraphAlgorithm::ReversePageRank => page_rank::compute_with_progress(
            nodes_len,
            edges,
            hidden_predicates,
            algorithm == GraphAlgorithm::ReversePageRank,
            progress,
        )?,
        GraphAlgorithm::ClusteringLouvain | GraphAlgorithm::ClusteringSpectral => return Some(vec![0.0; nodes_len]),
    };
    if !progress.stage("Normalizing scores") {
        return None;
    }
    Some(normalize(values))
}

pub fn run_clustering_algorithm(
    algorithm: GraphAlgorithm,
    nodes_len: usize,
    edges: &[Edge],
    config: &ClusteringConfig,
    hidden_predicates: &SortedVec,
) -> ClusterResult {
    run_clustering_with_progress(
        algorithm,
        nodes_len,
        edges,
        config,
        hidden_predicates,
        AlgorithmProgress::default(),
    )
    .unwrap()
}

pub fn run_clustering_with_progress(
    algorithm: GraphAlgorithm,
    nodes_len: usize,
    edges: &[Edge],
    config: &ClusteringConfig,
    hidden_predicates: &SortedVec,
    progress: AlgorithmProgress<'_>,
) -> Option<ClusterResult> {
    if !progress.stage("Preparing clustering") {
        return None;
    }
    match algorithm {
        GraphAlgorithm::ClusteringLouvain => {
            louvain::Modularity::louvain_with_progress(nodes_len as u32, edges, config, hidden_predicates, progress)
        }
        GraphAlgorithm::ClusteringSpectral => {
            spectral_clustering::cluster_with_progress(nodes_len as u32, edges, config, hidden_predicates, progress)
        }
        _ => {
            panic!("Not a clustering algorithm");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::progress::AlgorithmControl;

    #[test]
    fn parallel_centrality_reports_completed_sources_without_changing_scores() {
        let edges = [
            Edge {
                from: 0,
                to: 1,
                predicate: 0,
            },
            Edge {
                from: 1,
                to: 2,
                predicate: 0,
            },
        ];
        let hidden = SortedVec::new();
        let control = AlgorithmControl::new("Preparing statistics");
        let progress = AlgorithmProgress(Some(&control));

        let betweenness = betweenness_centrality::compute_with_progress(3, &edges, &hidden, progress).unwrap();
        assert_eq!(
            betweenness,
            betweenness_centrality::compute_betweenness_centrality(3, &edges, &hidden)
        );
        assert_eq!(control.step().name, "Computing betweenness by source node");
        assert_eq!(control.step().percent, Some(99));

        let closeness = closeness_centrality::compute_with_progress(3, &edges, &hidden, progress).unwrap();
        assert_eq!(
            closeness,
            closeness_centrality::compute_closeness_centrality(3, &edges, &hidden)
        );
        assert_eq!(control.step().name, "Computing closeness by source node");
        assert_eq!(control.step().percent, Some(99));
    }

    #[test]
    fn cancelled_statistics_does_not_return_partial_scores_or_clusters() {
        let edges = [Edge {
            from: 0,
            to: 1,
            predicate: 0,
        }];
        let hidden = SortedVec::new();
        let config = ClusteringConfig {
            resolution: 1.0,
            randomize: false,
        };
        let control = AlgorithmControl::new("Preparing statistics");
        control.cancel();
        let progress = AlgorithmProgress(Some(&control));

        assert!(
            run_algorithm_with_progress(GraphAlgorithm::ClosenessCentrality, 2, &edges, &hidden, progress).is_none()
        );
        assert!(
            run_clustering_with_progress(GraphAlgorithm::ClusteringLouvain, 2, &edges, &config, &hidden, progress)
                .is_none()
        );
    }
}
