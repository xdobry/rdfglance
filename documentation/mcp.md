# RDFGlance and MCP

## What is MCP, and what does it add to RDFGlance?

The [Model Context Protocol (MCP)](https://modelcontextprotocol.io/) is an open
standard that lets AI clients connect to external tools and data sources. With
RDFGlance's MCP server, a compatible chat assistant can inspect the dataset
currently open in RDFGlance and use its tables and node browser in response to
natural-language requests.

This is useful when you want to ask questions about a dataset without first
writing queries or manually searching through tables. The assistant can read
the dataset profile, find types and properties, filter instances, and inspect
nodes. RDFGlance remains responsible for displaying the data; MCP connects the
assistant to selected RDFGlance features.

## What the server provides

- `load_data` adds a local file and returns dataset counts and suggestions;
  `reset_data` clears the dataset.
- `get_dataset_profile` and the `dataset://current/profile` resource provide
  dataset counts, types, properties, and reference information. The tool's
  `include_data_properties` parameter defaults to true; false omits each type's
  data properties.
- `get_type_info` returns the same type information for one stored prefixed
  `type_iri`, with the same optional `include_data_properties` parameter.
- `show_type_instances` opens a type's instances in the table view, filters by
  data properties and reference degrees, and optionally sorts the filtered rows.
- `get_type_instance_range` reads rows from the most recently shown table
  (at most 100 per call).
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
- `query_run`, `query_info`, `query_get_range`, `query_export`, and
  `query_reset` run and manage Visual Queries. Visual Query type, predicate,
  and column identifiers must use known prefixes (for example
  `dbo:ProgrammingLanguage` and `rdfs:label`), not full IRIs. Result ranges are
  half-open and limited to 100 rows. `query_export` writes the complete result
  to the requested `file_name` and returns the saved path. Set
  `visible_predicates` on each query node to choose the predicate columns shown
  for that table; omitting it or using an empty list shows all predicates.
  Each node can also set `degree_filters` and `sorting` using property or degree
  keys. Existing `[predicate, is_asc]` sorting pairs remain supported. Keys are
  applied by priority, with parent node keys before child node keys. A property
  sort predicate can match either an instance or aggregation column on that node.
  Returned column objects include `predicate`, `type`, `aggregation` (null for
  non-aggregated columns), and `table_idx` (the zero-based table order).
  Pass the same object shape to `query_get_range.columns` to select columns.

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

### Working graph information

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

### Working graph PageRank

Use `wg_run_algorithm` with `{"algorithm": "page_rank"}` for normal PageRank,
or `{"algorithm": "reverse_page_rank"}` to reverse edge direction internally
without changing the working graph. Both respect hidden predicates and are
available as separate statistics through `get_statistics_data` using the same
names. For relations pointing from an influencer to an influenced node,
reverse PageRank ranks influence sources instead of influence recipients.

### Working graph clustering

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
  Request two nodes and compare their memberships to check whether they share
  a cluster. Neither read tool changes the UI.
- `get_statistics_data` still returns sorted `values` for a selected `statistic`.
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
`visible_predicates`, `sorting`, filters, references, or aggregations.

Each node's optional `degree_filters` uses the same fields and dataset-wide
reference counts as `show_type_instances`, and is AND-combined with that node's
`predicate_filters`. Filters on an aggregated node apply before aggregation.
In `sorting`, a degree key has the shape below; omit `predicate` to count all
object predicates. A property key can alternatively use `{"kind":"property",
"predicate":"rdfs:label","order":"asc"}`. Keys can be mixed with legacy
`[predicate, is_asc]` pairs. Keys within a node are prioritized in list order;
parent-node keys take precedence over child-node keys. Sorts are stable for
equal values. Degree sorting requires a node represented by an instance column;
sorting an aggregated-only node by degree is an error. Degree values are not
automatically included in the output columns.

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

This example groups programming languages by typing category, counts the
language labels for each category, and sorts by that count descending.
The legacy `sorting` pair below sorts by the aggregate value because its
predicate matches an aggregation on the same node.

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
          "visible_predicates": ["rdfs:label"],
          "aggregations": [
            {
              "predicate_iri": "rdfs:label",
              "aggregation_type": "Count"
            }
          ],
          "sorting": [["rdfs:label", false]]
        }
      }
    ]
  }
}
```

The aggregate query returns column metadata in table order, including both the
typing-category label and the aggregation:

```json
[
  {
    "predicate": "rdfs:label",
    "type": "dbo:Typing",
    "aggregation": null,
    "table_idx": 0
  },
  {
    "predicate": "rdfs:label",
    "type": "dbo:ProgrammingLanguage",
    "aggregation": "Count",
    "table_idx": 1
  }
]
```

The server operates on the dataset open in the RDFGlance desktop app. It is
not a general-purpose SPARQL endpoint.

## Build and configure with Claude Code

Build the MCP executable from the repository root:

```powershell
cargo build --package rdf-glance-desktop-mcp --release
```

Create a project-level `.mcp.json` in the folder where you run Claude Code.
Replace the example paths with the actual locations on your computer:

```json
{
  "mcpServers": {
    "rdfglance": {
      "type": "stdio",
      "command": "C:\\path\\to\\rdfglance\\target\\release\\rdf-glance-mcp.exe",
      "args": [
        "C:\\path\\to\\rdfglance\\sample-rdf-data\\programming_languages.ttl"
      ]
    }
  }
}
```

The file argument is optional. When provided, RDFGlance opens that dataset
when the client starts the server; otherwise, use the dataset already open in
RDFGlance. Claude Code may ask you to approve a project-level MCP server
before connecting. See the [Claude Code MCP guide](https://docs.anthropic.com/en/docs/claude-code/mcp)
for details.

## Configure in VS Code

VS Code uses `.vscode/mcp.json` and a `servers` property rather than the
`.mcp.json` / `mcpServers` format above. Use this equivalent configuration,
again replacing the example paths:

```json
{
  "servers": {
    "rdfglance": {
      "type": "stdio",
      "command": "C:\\path\\to\\rdfglance\\target\\release\\rdf-glance-mcp.exe",
      "args": [
        "C:\\path\\to\\rdfglance\\sample-rdf-data\\programming_languages.ttl"
      ]
    }
  }
}
```

See the [VS Code MCP documentation](https://code.visualstudio.com/docs/copilot/chat/mcp-servers)
for connecting to MCP servers and configuring other clients.

## Example conversation

For example, with a dataset loaded, a user could ask:

> **User:** What kinds of things are in this dataset?
>
> **Assistant:** I’ll check the dataset profile.
> *(Calls `get_dataset_profile` and summarizes the types and counts it returns.)*
>
> **User:** Show me the first ten instances of the programming-language type.
>
> **Assistant:** I found the type in the profile and will open its instances.
> *(Calls `show_type_instances` with the type IRI from the profile, then calls
> `get_type_instance_range` for rows 0–10.)*
>
> **Assistant:** The table is open in RDFGlance. Here are the first ten rows
> and the properties available in the results.

The assistant should use the type IRI from the profile, not guess an identifier
from its display label. It can also use filters or inspect a particular node
when asked.

## Other launch options

The MCP server uses stdio by default. You can also run it directly:

```powershell
.\target\release\rdf-glance-mcp.exe
```

To use Streamable HTTP instead:

```powershell
.\target\release\rdf-glance-mcp.exe --transport streamable-http --host 127.0.0.1 --port 8080
```

The HTTP endpoint is `/mcp` and has no authentication. Bind to `127.0.0.1`
unless other machines are meant to access it; binding to `0.0.0.0` exposes it
on all network interfaces.

To test the stdio transport with the MCP Inspector (with a debug build):

```powershell
npx @modelcontextprotocol/inspector .\target\debug\rdf-glance-mcp.exe
```
