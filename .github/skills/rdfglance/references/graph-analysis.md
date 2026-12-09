# Working graph and algorithm examples

JSON blocks are arguments to the named MCP tool. They use the
programming-languages sample, not a generic schema. Inspect the active dataset,
working graph and hidden predicates first. Operations add to the existing graph;
do not clear it or change hidden predicates without user authorization.
Statistics describe the working graph, not necessarily the whole dataset.

## Build a graph around Pascal

Before recommending a graph visualization, call `show_type_instances`:
```json
{"type_name":"dbo:ProgrammingLanguage","filters":[{"attribute":"rdfs:label","operator":"Equals","value":"Pascal"}]}
```

Use `get_type_instance_range` to resolve the actual node IRI, then `wg_info`
with `{}` to check current contents. On an empty graph, `wg_add_nodes`:
```json
{"nodes":["dbr:Pascal_(programming_language)"]}
```

`wg_expand`, one step toward languages influenced by Pascal:
```json
{
  "nodes":["dbr:Pascal_(programming_language)"],
  "types":["dbo:ProgrammingLanguage"],
  "predicates":[{"predicate":"dbo:influencedBy","direction":"reverse"}]
}
```

Here edges point from the influenced language to its influence, so reverse
expansion finds languages that reference Pascal. In one live run this yielded
42 nodes and 63 edges, including edges between added nodes. Set `recursive` to
`true` for transitive traversal. Empty node, type or predicate lists mean all;
hidden predicates and target types apply at each step, nonmatching intermediate
nodes stop traversal, cycles terminate, and the visible node limit still applies.
Thus absence from a limited or filtered graph is not proof of no dataset path.

Use `wg_get_nodes` with `{"offset":0,"limit":100}` and `wg_get_edges` to
inspect contents. `wg_find_nodes` checks membership, for example:
```json
{"nodes_list":["dbr:Modula-2"]}
```

`wg_set_view` switches to the graph and can fit all visible nodes:
```json
{"viewport":"fit_all"}
```

Omitting `selected_nodes` preserves selection; `[]` clears it. Semantic zoom
requires availability reported by `wg_info`. Layouts can be applied with
`wg_layout`, for example `{"algorithm":"circular"}`; `force` runs in the
background. Check success before claiming the view or layout changed.

## Shortest connections

`wg_find_shortest_connection` searches dataset relationships, excluding hidden
predicates, without adding paths to the graph by default:
```json
{
  "nodes":["dbr:Pascal_(programming_language)","dbr:Niklaus_Wirth"],
  "direction":"both",
  "max_depth":3,
  "max_path":50,
  "add_to_wg":false
}
```

This sample returned a one-edge path. The result gives node paths, not their
predicate labels; use `get_node_info` to verify the relation. Check
`paths_truncated`, depth, direction and hidden predicates before conclusions.
Set `add_to_wg` to true only when adding the paths is desired.

`find_shortest_type_paths` finds directed paths in the observed type graph:
```json
{"source_type":"dbo:ProgrammingLanguage","target_type":"dbo:Typing"}
```

The sample returns `dbp:typing`; direction matters. This reflects observed
instance references, not declared RDFS/OWL domain or range, and does not prove
two particular instances are connected.

## Rank and cluster

With the graph constructed above, `wg_run_algorithm`:
```json
{"algorithm":"page_rank"}
```

`get_statistics_data`:
```json
{"statistic":"page_rank","order":"highest","limit":3}
```

The sample graph returned 42 total rows and ranked Pascal first. PageRank follows
edge direction. For edges from an influencer to an influenced node,
`reverse_page_rank` ranks influence sources; for this sample's
`dbo:influencedBy` direction, normal PageRank follows edges toward influences.
Hidden predicates affect graph algorithms. Values are not dataset-wide unless
the working graph actually contains the relevant dataset.

`wg_run_algorithm`:
```json
{"algorithm":"clustering_louvain"}
```

`get_clustering_info` reads cluster sizes:
```json
{"clustering_algorithm":"clustering_louvain","offset":0,"limit":100}
```

`get_cluster_members` compares the membership of two nodes:
```json
{"clustering_algorithm":"clustering_louvain","nodes":["dbr:Pascal_(programming_language)","dbr:Modula-2"]}
```

Check `missing_nodes` and pagination. Run the needed algorithms before reading.
To get up to three PageRank values per cluster, retaining whole-graph PageRank
values:

`get_statistics_data`:
```json
{
  "statistic":"page_rank",
  "clustering_algorithm":"clustering_louvain",
  "group_by":"cluster",
  "order":"highest",
  "limit_per_cluster":3,
  "limit":100
}
```

The overall limit is allocated in ascending cluster ID order; later groups can
have no returned values. Cluster IDs are categorical, may change on recompute,
and cannot be compared across algorithms. Shared membership neither proves a
direct edge nor semantic equivalence. Grouped PageRank is not recomputed within
each cluster. In one live run Louvain returned five clusters for 42 nodes.