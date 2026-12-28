# RDFGlance MCP API reference

This page documents the MCP tools and their parameters. For an end-user overview
and setup instructions, see the [MCP guide](mcp.md).

## Available tools

- `get_view_context` reads the active view, selected RDF data language (or null
  if unavailable), and selection relevant to that view without changing the UI.
  Browse reports `current_node`; Graph reports `focused_node` and sorted
  `selected_nodes`, including the focused node; Table, Meta Graph and Visual
  Query report `selected_type`. Missing selection fields mean no selection or
  not applicable; `selected_nodes` is empty when nothing is selected. Graph
  selection is limited to working-graph nodes, not to the current viewport.
  Other views return an empty `context`. IRIs use their stored prefixes.
  With multiple selected nodes, do not assume which one the user means.
- `load_data` adds a local file and returns dataset counts and suggestions;
  `reset_data` clears the dataset.
- `get_dataset_profile` and the `dataset://current/profile` resource provide
  dataset counts, types, properties, and reference information. The tool's
  `include_data_properties` parameter defaults to true; false omits each type's
  data properties.
- `get_type_info` returns the same type information for one stored prefixed
  `type_iri`, with the same optional `include_data_properties` parameter.
- `take_screen_shot` saves a PNG to `target_file_location`. The optional
  `content_only` flag defaults to false. When true, it captures the visible
  browser content, graph canvas, type-instance table, or visual-query result
  table, excluding their controls. Prefixes, Configuration, Reference Resolver,
  and Statistics capture the main view without the menu. Scrolled-out content
  is not included; an unavailable content area returns an error.
- `show_type_instances` opens a type's instances in the table view, filters by
  data properties and reference degrees, and optionally sorts the filtered rows.
- `get_type_instance_range` reads rows from the most recently shown table
  (at most 100 per call).
- `type_instance_info` reads the selected type table without switching views.
  It returns `type_iri`, filtered `row_count`, unfiltered `total_row_count`,
  `selected_node` (null if no filtered row is selected), and enabled `columns`
  in table order. Columns include `iri` and `out/in`; property columns have a
  stored predicate IRI and a short local name, not necessarily the UI label.
  Enabled columns are included even when horizontally scrolled out of view.
  It errors when no type is selected. Use `get_type_instance_range` for values.
- `show_node` opens a node in the browse view; `get_node_info` returns its
  types, properties, and references.
- `search` matches case-sensitive substrings in literals and optionally stored
  type, predicate, and instance IRIs. `search_literals` defaults to true;
  `search_type_iris`, `search_predicate_iris`, and `search_instance_iris` default
  to false. At least one must be enabled. `max_result` limits the combined list,
  ordered by kind (literal, type, predicate, instance), IRI, property, and value.
  Results include a `kind`, `iri`, and `label`; related type and property IRIs
  also have labels. Labels use the configured node label or an RDF label, falling
  back to the shortened IRI. Instance results include named nodes, including
  untyped and unresolved nodes, but not blank nodes. Only literal matches appear
  in Browse; searches without literals leave the UI unchanged.
- `query_run`, `query_run_aggregate`, `query_info`, `query_get_range`, `query_export`, and
  `query_reset` run and manage Visual Queries. Visual Query type, predicate, and
  column identifiers accept known prefixes (for example `dbo:ProgrammingLanguage`
  and `rdfs:label`) or full IRIs. Result ranges are half-open and limited to
  100 rows. `query_export` writes the complete result to the requested
  `file_name` and returns the saved path. Set `visible_predicates` on each query
  node to choose the predicate columns shown for that table; omitting it or
  using an empty list shows all predicates. Each node can also set
  `degree_filters` and `sorting` using property or degree keys. Existing
  `[predicate, is_asc]` sorting pairs remain supported. Keys are applied by
  priority, with parent node keys before child node keys.
  Returned column objects include `predicate`, `type`, `aggregation` (null for
  non-aggregated columns), and `table_idx` (the zero-based table order). Pass the
  same object shape to `query_get_range.columns` to select columns.

### Type instance filtering and sorting

`show_type_instances` uses `scope: "dataset"` by default. Set `scope` to
`"working_graph"` to select only nodes of the requested type in the current
working graph. Filters and sorting apply to either scope.

Existing `filters` apply to data properties. Optional `degree_filters` are
combined with them using AND. Each degree filter has `direction` (`in`, `out`,
or `total`), an optional object `predicate` IRI, an `operator` (`eq`, `lt`,
`lte`, `gt`, or `gte`), and a nonnegative integer `value`. Omit `predicate` to
count all object predicates. Counts cover the entire dataset, including nodes
outside the result or working graph. `total` adds incoming and outgoing counts,
so a self-reference counts twice. Repeated stored references count separately;
`rdf:type` is excluded. Unknown or non-object predicates are errors; a known
object predicate with no references in the chosen direction has degree zero.

The data-property operator `ValueCountGraterThen` matches nodes having strictly
more literal values for the selected property than the nonnegative integer
threshold supplied as a string. Missing properties have zero values; invalid
thresholds match no nodes. This operator also works in Visual Query
`predicate_filters` and `wg_add_type_instances`. It does not count object
references; use degree filters for those.

```json
{
  "type_name": "dbo:Person",
  "filters": [
    {"attribute": "rdfs:label", "operator": "ValueCountGraterThen", "value": "1"}
  ]
}
```

An optional `sort_by` is applied after filtering. Set `kind` to `property` and
give a data-property `predicate`, or set `kind` to `degree` and give a
`direction` and optional object `predicate`. Both take `order` (`asc` or `desc`).
Equal values are ordered by IRI. Property sorting uses the UI's display language
and existing rules for missing values. If omitted, no explicit sort is applied.

```json
{
  "type_name": "dbo:Person",
  "degree_filters": [
    {"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 2}
  ],
  "sort_by": {"kind": "degree", "direction": "in", "predicate": "dbo:designer", "order": "desc"}
}
```

Read the ordered rows using `get_type_instance_range`, or export the displayed
table using `type_instances_export`. `wg_add_type_instances` continues to use
only the existing data-property filters.

### Working graph information and views

`wg_info` returns counts and predicate visibility as well as `selected_nodes`
(sorted IRIs of selected or focused nodes in the working graph) and
`highlight_selected` (the graph's highlight toggle). `semantic_zoom_available`
mirrors whether the graph UI offers semantic zoom, typically after a graph
algorithm runs. `semantic_zoom_level` is the stored UI level from 1 to 10; it is
applied only when semantic zoom is available. Level 1 shows the most nodes.
These fields are also included in other tools returning working graph information.

`wg_set_view` switches to the graph view and returns the same graph information.
`selected_nodes` replaces the selection with stored prefixed node IRIs already in
the working graph; omit it or use null to keep the selection, or `[]` to clear it.
`highlight_selected` defaults to false. `semantic_zoom` is optional and must be
between 1 and 10; setting it requires semantic zoom to be available. `viewport`
defaults to `keep` and also accepts `fit_all`, `fit_selection`, and `reset`.
Fit uses the graph's visible area and semantic zoom, and fitting an empty
selection uses all visible nodes. Reset centers the graph and resets viewport zoom.
Invalid node IRIs, nodes outside the working graph, and invalid zoom settings fail
without changing the view.

### Working graph tools

`wg_get_nodes` returns nodes sorted by IRI with labels, types, and selection
state. Optional `type_iri` and `selected_only` filters combine. `wg_get_edges`
returns source, predicate, target, and hidden state, sorted by source, predicate,
and target. Its optional `nodes` filter matches either endpoint, `predicates`
restricts predicates, and `include_hidden` defaults to false. Empty lists mean
no restriction. Both tools accept `offset` (default 0) and `limit` (default 100,
maximum 1000), and return `total_rows`, `returned_rows`, and the requested offset.
IRIs use their stored prefixed form.

`wg_layout` accepts `algorithm`: `force`, `circular`,
`hierarchical_horizontal`, `hierarchical_vertical`, `linear_horizontal`,
`linear_vertical`, `multipartite`, `spectral`, `node_overlap_removal`, or
`orthogonal`. The existing UI layout and selection rules apply. `force` starts
the background layout and returns without waiting for it to converge.

`wg_undo` and `wg_redo` use the working graph's existing history, not dataset
undo. They return graph information and `applied`, `can_undo`, and `can_redo`.
An empty history is a successful no-op with `applied: false`.

`wg_export_svg`, `wg_export_nodes`, and `wg_export_edges` take `file_name` and
return the saved path, overwriting an existing file. They use the UI exporters;
the graph must not be empty. Node and edge CSVs use the UI's matching node IDs,
and edge CSV excludes hidden predicates. SVG follows the UI's graph display and
semantic zoom settings.

### Working graph expansion

`wg_expand` expands one level by default. Set `recursive` to `true` to follow
relations transitively, for example to find indirect dependencies:

```json
{
  "nodes": ["ex:component"],
  "predicates": [{"predicate": "ex:dependsOn", "direction": "standard"}],
  "recursive": true
}
```

Use `reverse` to find nodes depending on the selected node instead. Empty
`nodes` starts from all currently visible nodes; empty `predicates` follows
all predicates in both directions. Target `types` filters and hidden predicates
apply at every step, so nonmatching intermediate nodes are not traversed.
Already visible intermediate nodes are traversed, cycles terminate, and the
configured visible node limit still applies. The operation uses the usual
graph insertion, edge update, layout, and undo logic.

### Graph algorithms and statistics

Use `wg_run_algorithm` with `{"algorithm": "page_rank"}` for normal PageRank,
or `{"algorithm": "reverse_page_rank"}` to reverse edge direction internally
without changing the working graph. Both respect hidden predicates and are
available as separate statistics through `get_statistics_data` using the same
names. For relations pointing from an influencer to an influenced node,
reverse PageRank ranks influence sources instead of influence recipients.

`wg_run_algorithm` runs algorithms on the current working graph and returns
`row_count`, available `statistics`, and a `suggestions` string list. For
`clustering_louvain` and `clustering_spectral`, it also returns `clustering`:
the algorithm, total `node_count`, total `cluster_count`, and the first 100
`clusters`, each with a float `cluster_id` and `node_count`. Running clustering
also applies the existing cluster colors in the graph UI.

`clustering_algorithm` selects one of these two algorithm results, not a run ID.
Cluster IDs are categorical float values matching the statistics matrix; they
have no rank meaning and are not stable across recomputations. Memberships from
different algorithms must not be compared by ID. Results concern the working
graph, not necessarily the complete dataset. Reads require existing, current
statistics; run missing algorithms with `wg_run_algorithm` first.

- `get_clustering_info` accepts `clustering_algorithm`, `offset` (default 0),
  and `limit` (default 100). It returns total counts and paginated cluster sizes,
  sorted largest first and then by ID. `returned_clusters` identifies the page size.
- `get_cluster_members` accepts `clustering_algorithm`, optional `cluster_ids`
  and `nodes` lists, and the same pagination parameters. Empty lists mean all;
  both filters together intersect. It returns `members` containing `iri` and
  `cluster_id`, ordered by IRI, plus `total_rows`, `returned_rows`, `offset`,
  and `missing_nodes` for requested IRIs absent from the working graph.
  Neither read tool changes the UI.
- `get_statistics_data` returns sorted `values` for a selected `statistic`.
  Add `clustering_algorithm` and optional `cluster_ids` to filter by membership.
  Add `group_by: "cluster"` to receive `groups`, each with `cluster_id`,
  `node_count`, `returned_rows`, and ranked `values`; the top-level `values`
  list is then empty. `limit_per_cluster` defaults to 100. `limit` (default 100)
  caps the total number of returned values, allocated by ascending cluster ID;
  later groups can have empty values when that budget is exhausted. `total_rows`
  counts all matching nodes before limits, and `returned_rows` counts all values
  actually returned. Grouping/filtering requires `clustering_algorithm`.

For example, after running Louvain and PageRank, request the three highest
PageRank values per cluster, with an overall budget of 100 nodes:

```json
{
  "statistic": "page_rank",
  "clustering_algorithm": "clustering_louvain",
  "group_by": "cluster",
  "order": "highest",
  "limit_per_cluster": 3,
  "limit": 100
}
```

These are whole-working-graph PageRank values grouped by cluster, not PageRank
recomputed on each cluster's induced subgraph. Membership does not imply a
direct connection or semantic equivalence.

### Visual Query examples

Pass the following object as the `query_run` tool arguments to find the
programming languages designed by Niklaus Wirth. The reference is incoming
from the person to the language, so `is_outgoing` is `false`.

```json
{
  "query": {
    "type_iri": "dbo:Person",
    "visible_predicates": ["rdfs:label"],
    "predicate_filters": [
      {
        "predicate_iri": "rdfs:label",
        "filter_type": "Equals",
        "filter_value": "Niklaus Wirth"
      }
    ],
    "references": [
      {
        "predicate": "dbo:designer",
        "is_outgoing": false,
        "table_query": {
          "type_iri": "dbo:ProgrammingLanguage",
          "visible_predicates": ["rdfs:label"]
        }
      }
    ]
  }
}
```

Each nested `table_query` is another query node and can set its own
`visible_predicates`, `sorting`, filters, or references.

Each query node can optionally set `instance_iris` to select any of the listed
prefixed instance IRIs. The list is AND-combined with the node's other filters
and applied before aggregation. An omitted or null list does not filter; an
empty list matches no instances. Absent IRIs and instances of other types do
not match; full IRIs are accepted.

```json
{
  "query": {
    "type_iri": "dbo:Person",
    "instance_iris": ["dbr:Niklaus_Wirth", "dbr:Dennis_Ritchie"],
    "visible_predicates": ["rdfs:label"]
  }
}
```

Set `not_exists` on a reference to retain the parent only when no related node
matches its complete nested query, including all filters and nested references.
It defaults to false and works in either reference direction. A negated subtree
produces no columns and is evaluated before aggregation; sorting inside it is
rejected. This tests absence from the loaded dataset,
not whether the relationship is absent in reality.

For example, find people in the dataset who did not design PL360:

```json
{
  "query": {
    "type_iri": "dbo:Person",
    "visible_predicates": ["rdfs:label"],
    "references": [{
      "predicate": "dbo:designer",
      "is_outgoing": false,
      "not_exists": true,
      "table_query": {
        "type_iri": "dbo:ProgrammingLanguage",
        "instance_iris": ["dbr:PL360"]
      }
    }]
  }
}
```

Each node's optional `degree_filters` uses the same fields and dataset-wide
reference counts as `show_type_instances`, and is AND-combined with that node's
`predicate_filters`. Filters apply before aggregation.
In `sorting`, a degree key has the shape below; omit `predicate` to count all
object predicates. A property key can alternatively use
`{"kind":"property","predicate":"rdfs:label","order":"asc"}`. Keys can
be mixed with legacy `[predicate, is_asc]` pairs. Keys within a node are
prioritized in list order; parent-node keys take precedence over child-node keys.
Sorts are stable for equal values. Degree sorting requires a node represented
by an instance column.
Degree values are not automatically included in the output columns.

```json
{
  "query": {
    "type_iri": "dbo:Person",
    "degree_filters": [
      {"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 2}
    ],
    "sorting": [
      {"kind": "degree", "direction": "in", "predicate": "dbo:designer", "order": "desc"},
      ["rdfs:label", true]
    ]
  }
}
```

This example groups the joined rows by typing category IRI, counts the rows and
distinct language IRIs, and sorts by row count descending. Pass the object as
`query_run` arguments:

```json
{
  "query": {
    "type_iri": "dbo:Typing",
    "visible_predicates": ["rdfs:label"],
    "references": [
      {
        "predicate": "dbp:typing",
        "is_outgoing": false,
        "table_query": {
          "type_iri": "dbo:ProgrammingLanguage",
          "visible_predicates": ["rdfs:label"]
        }
      }
    ]
  },
  "aggregation": {
    "group_by": [{"table_idx": 0, "predicate": "@id"}],
    "aggregates": [
      {"operation": "count_rows"},
      {"operation": "count_distinct", "column": {"table_idx": 1, "predicate": "@id"}}
    ],
    "having": [{"aggregate_index": 0, "operator": "gte", "value": "2"}],
    "sorting": [{"column": 1, "order": "desc"}]
  }
}
```

Alternatively call `query_run` without `aggregation`, then call
`query_run_aggregate` with the aggregation object itself. It replaces the
previous grouped result without recomputing the joined rows. The old
per-table `aggregations` field is not supported.

Each input column uses the zero-based joined `table_idx` and a property IRI or
`@id`. Hidden properties can be used. `group_by` may be empty; at least one
aggregate is required. Operations are `count_rows`, `count`, `count_distinct`,
`sum`, `avg`, `min`, and `max`; all except `count_rows` require `column`.
IRI columns support only `count` and `count_distinct`. Property values use the
same selected value and display language as the UI. HAVING references the
zero-based `aggregate_index` and uses `eq`, `ne`, `lt`, `lte`, `gt`, or `gte`
with a string `value`. Result sorting uses zero-based column indexes, group keys
first and aggregates second; the first sort key has highest priority.

`query_run` and `query_info` return `aggregation_result` with `row_count` and
ordered `columns`, or null if unavailable. `query_run_aggregate` returns this
layout directly. Set `use_aggregation_result: true` on `query_get_range` or
`query_export` to read or export grouped rows; otherwise they use joined rows.
Grouped ranges return their layout in `aggregation_columns` and an empty
`columns` array. Selecting individual grouped columns is not supported; omit
`columns` or pass `[]`. Requesting grouped rows without a result is an error.

The server operates on the dataset open in the RDFGlance desktop app. It is
not a general-purpose SPARQL endpoint.