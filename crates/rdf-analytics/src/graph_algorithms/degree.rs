use crate::{Edge, progress::AlgorithmProgress};
use rdf_core::SortedVec;

pub fn compute_degree_centrality(nodes_len: usize, edges: &[Edge], hidden_predicates: &SortedVec) -> Vec<f32> {
    compute_with_progress(nodes_len, edges, hidden_predicates, AlgorithmProgress::default()).unwrap()
}

pub(super) fn compute_with_progress(
    nodes_len: usize,
    edges: &[Edge],
    hidden_predicates: &SortedVec,
    progress: AlgorithmProgress<'_>,
) -> Option<Vec<f32>> {
    let mut result: Vec<f32> = vec![0.0; nodes_len];
    for (index, e) in edges.iter().enumerate() {
        if !progress.count("Counting edges", index, edges.len()) {
            return None;
        }
        if !hidden_predicates.contains(e.predicate) {
            result[e.from] += 1.0;
            result[e.to] += 1.0;
        }
    }
    Some(result)
}
