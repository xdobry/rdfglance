use nalgebra::DMatrix;
// use lanczos::{Hermitian, Order};

use crate::{
    ClusteringConfig, Edge, graph_algorithms::ClusterResult, laplacian_from_adjacency, progress::AlgorithmProgress,
};
use rdf_core::SortedVec;

pub fn cluster_spectral(
    nodes_len: u32,
    edges: &[Edge],
    config: &ClusteringConfig,
    hidden_predicates: &SortedVec,
) -> ClusterResult {
    cluster_with_progress(
        nodes_len,
        edges,
        config,
        hidden_predicates,
        AlgorithmProgress::default(),
    )
    .unwrap()
}

pub(super) fn cluster_with_progress(
    nodes_len: u32,
    edges: &[Edge],
    config: &ClusteringConfig,
    hidden_predicates: &SortedVec,
    progress: AlgorithmProgress<'_>,
) -> Option<ClusterResult> {
    if nodes_len < 2 {
        return Some(ClusterResult {
            cluster_size: nodes_len,
            node_cluster: vec![0; nodes_len as usize],
            parameters: Some(vec![0.0; nodes_len as usize]),
        });
    }
    let mut adj = DMatrix::<f64>::zeros(nodes_len as usize, nodes_len as usize);
    for (index, edge) in edges.iter().enumerate() {
        if !progress.count("Building adjacency matrix", index, edges.len()) {
            return None;
        }
        if hidden_predicates.contains(edge.predicate) {
            continue;
        }
        adj[(edge.from, edge.to)] = 1.0;
        adj[(edge.to, edge.from)] = 1.0; // undirected graph
    }
    if !progress.stage("Building graph Laplacian") {
        return None;
    }
    let laplacian = laplacian_from_adjacency(&adj);
    // after updating to nalgebra 0.34.1, the lanczos crate does not compile
    // let eigen = laplacian.eingsh(50, Order::Smallest);
    if !progress.stage("Solving eigenvectors") {
        return None;
    }
    let eigen = laplacian.symmetric_eigen();
    if !progress.stage("Grouping nodes by eigenvector") {
        return None;
    }

    let fiedler_vector = eigen.eigenvectors.column(1);
    let fiedler_vector: Vec<f32> = fiedler_vector.iter().map(|x| *x as f32).collect();

    let mean = fiedler_vector.iter().sum::<f32>() / fiedler_vector.len() as f32;
    let variance = fiedler_vector.iter().map(|&v| (v - mean).powi(2)).sum::<f32>() / fiedler_vector.len() as f32;
    let sigma = variance.sqrt();
    let threshold = config.resolution * sigma;

    let clusters = cluster_fiedler(&fiedler_vector, threshold, (nodes_len / 3) as usize, progress)?;
    let mut node_cluster: Vec<u32> = vec![0; nodes_len as usize];
    for (i, cluster) in clusters.iter().enumerate() {
        for &node in cluster {
            node_cluster[node] = i as u32;
        }
    }
    Some(ClusterResult {
        cluster_size: clusters.iter().filter(|cluster| !cluster.is_empty()).count() as u32,
        node_cluster,
        parameters: Some(fiedler_vector),
    })
}

fn cluster_fiedler(
    fiedler_vector: &[f32],
    threshold: f32,
    max_iterations: usize,
    progress: AlgorithmProgress<'_>,
) -> Option<Vec<Vec<usize>>> {
    let mut clusters: Vec<Vec<usize>> = vec![(0..fiedler_vector.len()).collect()];

    for iteration in 0..max_iterations {
        if !progress.count("Grouping nodes by eigenvector", iteration, max_iterations) {
            return None;
        }
        let mut new_clusters = Vec::new();

        for cluster in clusters {
            if progress.cancelled() {
                return None;
            }
            let values: Vec<f32> = cluster.iter().map(|&i| fiedler_vector[i]).collect();
            let min_val = values.iter().copied().fold(f32::INFINITY, f32::min);
            let max_val = values.iter().copied().fold(f32::NEG_INFINITY, f32::max);

            if max_val - min_val <= threshold || cluster.len() <= 1 {
                new_clusters.push(cluster);
            } else {
                // Split cluster into two using 1D k-means (like your previous code)
                let mut center1 = values[0];
                let mut center2 = values[1 % values.len()];
                let mut subcluster1 = Vec::new();
                let mut subcluster2 = Vec::new();

                for _ in 0..10 {
                    subcluster1.clear();
                    subcluster2.clear();
                    for &i in &cluster {
                        let v = fiedler_vector[i];
                        if (v - center1).abs() < (v - center2).abs() {
                            subcluster1.push(i);
                        } else {
                            subcluster2.push(i);
                        }
                    }
                    if !subcluster1.is_empty() {
                        center1 =
                            subcluster1.iter().map(|&i| fiedler_vector[i]).sum::<f32>() / subcluster1.len() as f32;
                    }
                    if !subcluster2.is_empty() {
                        center2 =
                            subcluster2.iter().map(|&i| fiedler_vector[i]).sum::<f32>() / subcluster2.len() as f32;
                    }
                }

                new_clusters.push(subcluster1);
                new_clusters.push(subcluster2);
            }
        }

        clusters = new_clusters;
    }

    Some(clusters)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn test_cluster_spectral_size_matches_nonempty_clusters() {
        let nodes_len = 6;
        let edges = (0..nodes_len - 1)
            .map(|from| Edge {
                from,
                to: from + 1,
                predicate: 0,
            })
            .collect::<Vec<_>>();
        let hidden_predicates = SortedVec::new();

        for resolution in [0.0, 100.0] {
            let config = ClusteringConfig {
                resolution,
                randomize: false,
            };
            let result = cluster_spectral(nodes_len as u32, &edges, &config, &hidden_predicates);
            let distinct_clusters = result.node_cluster.iter().copied().collect::<BTreeSet<_>>();

            assert_eq!(result.cluster_size as usize, distinct_clusters.len());
            if resolution == 100.0 {
                assert_eq!(result.cluster_size, 1);
            } else {
                assert!(result.cluster_size > 1);
            }
        }
    }
}
