use rayon::prelude::*;
use std::sync::atomic::AtomicUsize;

use crate::{Edge, progress::AlgorithmProgress};
use rdf_core::SortedVec;

pub fn compute_closeness_centrality(nodes_len: usize, edges: &[Edge], hidden_predicates: &SortedVec) -> Vec<f32> {
    compute_with_progress(nodes_len, edges, hidden_predicates, AlgorithmProgress::default()).unwrap()
}

pub(super) fn compute_with_progress(
    nodes_len: usize,
    edges: &[Edge],
    hidden_predicates: &SortedVec,
    progress: AlgorithmProgress<'_>,
) -> Option<Vec<f32>> {
    // Precompute adjacency list
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); nodes_len];
    for (index, e) in edges.iter().enumerate() {
        if !progress.count("Building adjacency lists", index, edges.len()) {
            return None;
        }
        if !hidden_predicates.contains(e.predicate) {
            adj[e.from].push(e.to as u32);
            adj[e.to].push(e.from as u32);
        }
    }

    const PHASE: &str = "Computing closeness by source node";
    if !progress.count(PHASE, 0, nodes_len) {
        return None;
    }
    let completed = AtomicUsize::new(0);
    (0..nodes_len)
        .into_par_iter()
        .map(|i| {
            if progress.cancelled() {
                return None;
            }
            let mut distances = vec![-1i32; nodes_len];
            let mut queue = std::collections::VecDeque::with_capacity(nodes_len);

            distances[i] = 0;
            queue.push_back(i as u32);

            // BFS for shortest paths
            while let Some(v) = queue.pop_front() {
                if progress.cancelled() {
                    return None;
                }
                for &w in &adj[v as usize] {
                    if distances[w as usize] < 0 {
                        distances[w as usize] = distances[v as usize] + 1;
                        queue.push_back(w);
                    }
                }
            }

            // Compute closeness: (N-1) / sum of distances
            let mut sum_distances = 0i32;
            let mut reachable = 0;
            for (j, &d) in distances.iter().enumerate() {
                if j != i && d > 0 {
                    sum_distances += d;
                    reachable += 1;
                }
            }

            let score = if sum_distances > 0 {
                // normalized closeness
                (reachable as f32) / (sum_distances as f32)
            } else {
                0.0
            };
            progress.finish_unit(PHASE, &completed, nodes_len).then_some(score)
        })
        .collect()
}
