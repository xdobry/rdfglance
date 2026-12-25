use crate::{Edge, progress::AlgorithmProgress};
use rdf_core::SortedVec;

pub fn compute_page_rank(nodes_len: usize, edges: &[Edge], hidden_predicates: &SortedVec, reverse: bool) -> Vec<f32> {
    compute_with_progress(
        nodes_len,
        edges,
        hidden_predicates,
        reverse,
        AlgorithmProgress::default(),
    )
    .unwrap()
}

pub(super) fn compute_with_progress(
    nodes_len: usize,
    edges: &[Edge],
    hidden_predicates: &SortedVec,
    reverse: bool,
    progress: AlgorithmProgress<'_>,
) -> Option<Vec<f32>> {
    // Build adjacency list
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); nodes_len];
    for (index, e) in edges.iter().enumerate() {
        if !progress.count("Building adjacency lists", index, edges.len()) {
            return None;
        }
        if !hidden_predicates.contains(e.predicate) {
            if reverse {
                adj[e.to].push(e.from);
            } else {
                adj[e.from].push(e.to);
            }
        }
    }

    // Parameters
    let damping: f32 = 0.85;
    let max_iter = 100;
    let tol = 1e-6;

    // Initialize ranks uniformly
    let mut rank = vec![1.0 / nodes_len as f32; nodes_len];
    let mut new_rank = vec![0.0; nodes_len];

    for iteration in 0..max_iter {
        if !progress.count("Ranking nodes (iteration budget)", iteration, max_iter) {
            return None;
        }
        // Reset new rank with teleportation factor
        for r in new_rank.iter_mut() {
            *r = (1.0 - damping) / nodes_len as f32;
        }

        // Distribute rank over outgoing edges
        for i in 0..nodes_len {
            if progress.cancelled() {
                return None;
            }
            if adj[i].is_empty() {
                // Handle dangling nodes (distribute evenly)
                let share = damping * rank[i] / nodes_len as f32;
                for r in new_rank.iter_mut() {
                    *r += share;
                }
            } else {
                let share = damping * rank[i] / adj[i].len() as f32;
                for &nbr in &adj[i] {
                    new_rank[nbr] += share;
                }
            }
        }

        // Check convergence
        let diff: f32 = rank.iter().zip(new_rank.iter()).map(|(a, b)| (a - b).abs()).sum();

        rank.clone_from_slice(&new_rank);

        if diff < tol {
            break;
        }
    }

    Some(rank)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::graph_algorithms::{GraphAlgorithm, StatisticValue, run_algorithm};

    #[test]
    fn reverse_page_rank_matches_reversed_edges() {
        let edges = [
            Edge {
                from: 0,
                to: 1,
                predicate: 0,
            },
            Edge {
                from: 0,
                to: 2,
                predicate: 0,
            },
            Edge {
                from: 1,
                to: 2,
                predicate: 0,
            },
            Edge {
                from: 2,
                to: 3,
                predicate: 1,
            },
        ];
        let reversed_edges: Vec<Edge> = edges
            .iter()
            .map(|edge| Edge {
                from: edge.to,
                to: edge.from,
                predicate: edge.predicate,
            })
            .collect();
        let mut hidden_predicates = SortedVec::new();
        hidden_predicates.add(1);
        let normal = compute_page_rank(4, &edges, &hidden_predicates, false);
        let reverse = compute_page_rank(4, &edges, &hidden_predicates, true);
        assert_eq!(
            reverse,
            compute_page_rank(4, &reversed_edges, &hidden_predicates, false)
        );
        assert_eq!(reverse, compute_page_rank(4, &edges[..3], &SortedVec::new(), true));
        assert!(normal[2] > normal[0]);
        assert!(reverse[0] > reverse[2]);
        assert!((reverse.iter().sum::<f32>() - 1.0).abs() < 1e-5);
        let normal_result = run_algorithm(GraphAlgorithm::PageRank, 4, &edges, &hidden_predicates);
        let reverse_result = run_algorithm(GraphAlgorithm::ReversePageRank, 4, &edges, &hidden_predicates);
        assert!(normal_result[2] > normal_result[0]);
        assert!(reverse_result[0] > reverse_result[2]);
        assert_eq!(
            GraphAlgorithm::ReversePageRank.get_statistics_values(),
            vec![StatisticValue::ReversePageRank]
        );
    }

    #[test]
    fn reverse_page_rank_handles_empty_and_dangling_graphs() {
        let hidden_predicates = SortedVec::new();
        for reverse in [false, true] {
            assert!(compute_page_rank(0, &[], &hidden_predicates, reverse).is_empty());
            assert_eq!(compute_page_rank(4, &[], &hidden_predicates, reverse), vec![0.25; 4]);
        }
    }
}
