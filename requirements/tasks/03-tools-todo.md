# implemented

- `get_dataset_profile`: Liefert Statistiken, Typen und Eigenschaften des Datensatzes.
- `show_type_instances`: Zeigt Instanzen eines Typs, optional nach Daten-Properties gefiltert.
- `get_type_instance_range`: Liest bis zu 100 Zeilen der zuletzt angezeigten Typentabelle.
- `show_node`: Zeigt einen Knoten anhand seiner IRI.
- `get_node_info`: Liefert Typen, Eigenschaften und Referenzen für einen oder mehrere Knoten.

# general idea

- every tool can pass sugestions, limitation for futher actions
- nach dem Laden (wenn sehr viele Elemente)
- zu viele Elemente in working graph (Layout ausblenden)
- brauche ich type_instances wenn ich query habe (type instances is einfacher)
- load_data (content in body)

# tool: get_node_info

state: to be extendend

arguments:

- max_references: default 100
- 

# tool: load_data

state: implemented

arguments:
- `nodes`: exactly two node IRIs, start and target
- `max_path`: maximum number of equally short paths to return (default 50)
- `max_depth`: maximum number of reference edges to traverse (default 10)
- `direction`: `both` (default), `reference`, or `reverse`
- `add_to_wg`: add path nodes to the working graph (default false)
    pub unique_predicates: usize,
Uses the same bounded path-finding implementation as the UI. Hidden predicates
are always excluded. Returns only shortest paths, with the path length and
`paths_truncated` indicating whether more equally short paths were omitted.
    pub references: usize,
result: `reachable`, `shortest_path_length`, `paths` (ordered node IRI lists),
`paths_truncated`, and `added_to_working_graph`.
Return also the suggestions as string vector. The structure should be also used in another types.
There should be only one suggestion now ("use tool get_dataset_profile to get dataset derived schema information")

# tool: get_dataset_profile

state: implemented

parameters:

include_data_properties: boolen (default True)

If false not data property should be returned

# tool: get_type_info

state: implemented

Get the same structure as get_dataset_profile but only for one type.
data properties can be ommited.

parameter: type iri (prefixed not full)
include_data_properties: boolen (default True)

# tool: take_screen_shot()

state: implemented

parameters: target_file_location, content_only (optional, defaults to false)

When content_only is true, capture only the visible main content of the current
view, excluding menus and controls. An unavailable content area returns an error.

# tool: reset_data

state: implemented

call RdfGlanceApp.clean_data() 

# tool: search 

state: implemented

- Search literals and optionally type, predicate, and instance IRIs using a case-sensitive substring.
- `search_text` and `max_result` are required. `search_literals` defaults to true;
  `search_type_iris`, `search_predicate_iris`, and `search_instance_iris` default to false.
- Results include their kind, IRI, and label, as well as labels for returned type and property IRIs.
- Only literal results are shown in the unchanged Browse UI; IRI-only searches do not change the UI.

# WorkingGraph Tool

Working graph correspond to app RdfGlanceApp.visible_nodes So it is the visual grap cache that is used also to run graph algorithms
on it.

## tool: switch_display

state: implemented

parameter: display_type enum according to DisplayType

It should switch app diaplay to the types defined by DisplayType enum
So set RdfGlanceApp.display_type to according enum value


## tool: wg_add_nodes

state: implemented

Add node to working graph bei iri (shorten iri) list
There is NodeAction::AddNode, add new AddNodes so many iri-indexes can be handled

## tool: wg_add_type_instances

state: implemented

Add all instances of a type to the working graph, optionally filtered by data properties.

## tool: wg_expand

state: implemented

expand nodes.
parameter:
  - nodes (iris) - in empty all iris
  - types (iris) - expand by type
  - predicates (list or iris and direction tuples) - of empty all predicates. For example {predicate: "influencedBy" direction: standard|reverse}

It correspond already to existing functionality in system

## tool: wg_remove_nodes

state: implemented

arguments:

- `nodes_to_remove`: list of node IRIs to remove
- `nodes_to_keep`: list of node IRIs to keep
- `types_to_remove`: remove nodes matching any listed type
- `types_to_keep`: keep nodes matching any listed type
- `clusters_to_remove`: remove nodes in any listed cluster
- `clusters_to_keep`: keep nodes in any listed cluster

Keep lists retain only nodes matching one of the entries in the selected list
and remove all other nodes. Only one of the six lists may be non-empty per call;
reject calls that populate more than one list. If a `*_to_remove` list is
populated, remove the matching nodes. Cluster IDs refer to the current cluster
assignments in the working graph. If all lists are empty, remove nothing.

result:
- number of removed nodes


## tool: wg_info

state: implemented

give info about existing nodes in visual graph
result:
  - node_count: int
  - edge_count: int
  - types: list of all types with count of instances
  - predicates: list of all existing edge predictes with count of edges
  - visible_edge_count and hidden_edge_count
  - per predicate: total, visible, and hidden edge counts
  - hidden_predicates: currently hidden predicate IRIs
  - (open) selected nodes, direct selected node
  - (open) semantic zoom factor (also information if semantic zoom is avaiable)
  - (open) highligh_selected boolean - are selected nodes highlighted

## tool: wg_set_view

state: implemented

It can set the view of working grap (in ui visual graph)

Parameter

- selected_nodes: list of iris (only with prefixes) or null 
- highligh_selected: bool (default false)
- semantic_zoom: optional(int) - set semantic zoom
- viewport: keep|fit_all|fit_selection|reset

If auto_zoom  is true. The view need to be moved and zommed so that all nodes are visible
If reset_view is true the view shold be resetet (middle) and no zoom.
Always set the view to visual graph (if not set)

Result
- return count of nodes and edges

## tool: wg_analyze

state: not implemented

Make some statistical information about visual graph

- avg grad
- max grad
- count of connected subgraphs
- is cyclic (count of cyclic subgraphs)
- count of most root nodes
- count of unconnected
- count of types
- count of predicated (map of predicate->int)

## tool: wg_set_hidden_predicates

state: implemented

Replace the hidden predicate list used by the app. An empty list makes all predicates visible.

## tool: wg_clean

state: implemented

remove all data from graph

## tool: wg_find_nodes

state: implemented

arguments:

nodes_list: string[] short prefixed iri

result
all_found: boolean
found_list: string[]
no_found_list: string[]

test if the list of nodes are currently in working graph

## tool: find_shortest_type_paths

state: implemented

Find shortest directed paths between two type IRIs through reference links
derived from observed instance data. It does not use RDFS/OWL domain or range.

parameters:
- `source_type`: source type IRI
- `target_type`: target type IRI
- `max_paths`: maximum paths to return (default 100, maximum 1000)

Returns `reachable`, shortest length in type-reference edges, and `paths` with
ordered type IRIs and predicate-labelled steps. Only shortest paths are
returned. `paths_truncated` is true if more equally short paths exist than
`max_paths` allows.

## tool: wg_find_shortest_connection

state: implemented

argument: list of 2 nodes
max_path: maximaler anzahl der zurückgegeben paths (default 50)
max_depth: maximale such tiefe (default 10)
direction: both,reference,reverse
add_to_wg: boolean (if true found path are added to visual graph)


it is related to existing ui funciton see menu "Find Shortest Connection".
It should use the same functionality/algorithm as the ui and additionaly return the shortest path
the hidden predicates should be always respected.

result: list of node's iri list

So for graph
A->B
B->C
A->D
D->C

For find shortes_connection A, C
Following path should be returned
A-B-C
A-D-C

## tool: wg_layout

state: implemented

argument: layout algorithm

Apply layout algorithm on the working graph

## tool: wg_run_algorithm

state: implemented

Run the selected statistic algorithm on the working graph. The `algorithm`
parameter uses the same enum as the `statistic` parameter of
`get_statistics_data`. Return row count, available statistic kinds, and a
`suggestions` string vector. Clustering also returns cluster counts and sizes
and suggests `get_clustering_info` and `get_cluster_members`; other algorithms
suggest `get_statistics_data`.

## tool: wg_remove_unconnected

state: implemented

Arguments: non-empty list of working graph node IRIs. Keep each listed node
and every node reachable from any listed node through visible edges; hidden
predicates are excluded.

Result: number of removed nodes.

Remove all nodes from working graph that are not connected to list of nodes.
See existing ui function "Hide Unconnected"

## tool: get_clustering_info

state: implemented

Return the cluster count and per-cluster node counts for `clustering_algorithm`
(`clustering_louvain` or `clustering_spectral`). Cluster IDs are floats matching
the statistics matrix. Cluster sizes are sorted descending, with `offset`/`limit`
pagination (defaults 0/100).

## tool: get_cluster_members

state: implemented

Return node IRIs and float cluster IDs for `clustering_algorithm`. Optional
`cluster_ids` and `nodes` filters intersect; empty lists mean all. Results are
sorted by IRI with `offset`/`limit` pagination (defaults 0/100). `missing_nodes`
reports requested nodes absent from the working graph. Compare two memberships
from the same algorithm result to check whether they share a cluster.


## tool: wg_reset_statistics

state: implemented

# tool: wg_get_nodes

state: implemented

Listet Arbeitsgraphknoten paginiert mit IRI, Label und Typen; optional nach Typ und Auswahl gefiltert. Ermöglicht die vollständige Inspektion eines expandierten Graphen.

# tool: wg_get_edges

state: implemented

Listet Arbeitsgraphkanten paginiert als Quell-IRI, Prädikat und Ziel-IRI. Unterstützt Knoten-/Prädikatfilter und optional versteckte Kanten mit Sichtbarkeitskennzeichen.

# tool: wg_undo

state: implemented

Macht die letzte unterstützte Arbeitsgraphänderung rückgängig beziehungsweise stellt sie wieder her. Liefert Graphgröße und Verfügbarkeit weiterer Undo-/Redo-Schritte; kein allgemeines Dataset-Undo versprechen.

# tool: wg_redo

state: implemented

Macht die letzte unterstützte Arbeitsgraphänderung rückgängig beziehungsweise stellt sie wieder her. Liefert Graphgröße und Verfügbarkeit weiterer Undo-/Redo-Schritte; kein allgemeines Dataset-Undo versprechen.

# tool: wg_export_svg

state: implemented

# tool: wg_export_nodes

state: implemented

# tool: wg_export_edges

state: implemented


## tool: statistics_info

state: implemented

Show the available row count and statistic kinds. Does not return concrete
values; use `get_statistics_data` for those.

## tool: get_statistics_data

state: implemented

Return concrete per-node statistic values, sorted by value.

parameters:
  - statistic: shared enum also used by `wg_run_algorithm`
  - order: highest|lowest (highest is default)
  - limit: maximum number of values (100 is default)
  - clustering_algorithm: optional clustering_louvain|clustering_spectral
  - cluster_ids: optional float IDs restricting the result (empty means all)
  - group_by: optional cluster; requires clustering_algorithm
  - limit_per_cluster: maximum values per group (100 is default); limit remains
    the overall value budget, allocated by ascending cluster ID

Grouped results contain per-cluster node counts and ranked values of existing
whole-working-graph statistics, not statistics recomputed inside each cluster.


## tool: export_statistics_data

state: implemented

argument: `file_name`

Exports the current working graph statistics as CSV using the UI's columns and
display settings; requires a current result from `wg_run_algorithm` and returns
the saved file path.

# Referenzen Auflösen

Wird später gemacht

suggest_reference_rules, resolve_references

Schlägt Verknüpfungsregeln anhand von Eigenschaftswerten vor beziehungsweise erzeugt nach expliziten Regeln RDF-Referenzen. Vorschau und Mutation klar trennen; erzeugte Referenzen und nicht zuordenbare Werte melden.

# App Zustand abfragen

## tool: save_project

state: implemented

Arguments: `file_name`, `overwrite` (default false). Saves the dataset and
project state supported by the native `.rdfglance` format. Existing files are
rejected unless `overwrite` is true; returns the saved file path.

# tool: load_project

state: implemented

Arguments: `file_name`, `replace_current` (default false). Replaces a loaded
dataset only when explicitly enabled; returns the loaded project path.

# tool: load_data_from_url

state: implemented

Arguments: `url`, `format` (`turtle` by default; `rdf_xml` or `n_triples` also
supported). Loads HTTP(S) RDF asynchronously and returns dataset summary;
credentials, localhost domains, and local/private literal IP addresses are
rejected.

# tool: load_data_directory

state: implemented

Argument: `directory`. Recursively loads supported local RDF files asynchronously
and returns dataset summary statistics.

## tool: get_view_context

state: implemented

result

- anzeige sprache
- was wird angezeigt (Also Browse, VisualGraph, MetaGraph)
- was wurde selektiert (iri liste) abhängig von kontext
- wenn browser info dann iri der node das angezeigt wurde
- 

# Visual Query

Run a Visual Query from an agent by passing a JSON query structure corresponding
to `TableQuery`. Use prefixed IRIs only. The tools also expose the result range,
selected columns, and CSV export.

## tool: find_shortest_type_paths

state: implemented

argument: types (list of 2 type iris)

It should traversal meta relation graph (so TypeIndex, TypeData)
and find relations between 2 types so it can be used to build visual query
in next step

So if we have Types. Person, FilmRole, Film
An Relations
FilmRole-[person]->Person
FilmRole-[film]->Film

It should return the path for Person, Filem

Person<-[person]-FilmRole-[film]->Film

The path contain n-nodes with object property and direction
If there are n possible connections all should be returned (but do not visit same type twice)
Only shortes connection should be returned (Probably too limited?)

## tool: query_run

state: implemented

parameter: JSON with a (cleaned from UI) TableQuery structure. Use prefixed IRIs only for types and predicates.
The app should build visual query, run it and switch to visual query tab.
The TableQuery need to be checked if all types and predicates (for the type so use type_index) exists
If errors are found the error message should describe the exact reason

returns `row_count` and `columns` (tuples of type and predicate).

Each query node accepts optional `instance_iris` with prefixed IRIs to match any
listed node. Omitted or null means no IRI filter; an empty list matches nothing.
The list is AND-combined with other filters and applied before aggregation.
Unknown prefixes and full IRIs are rejected.

Each reference accepts `not_exists` (default false). When true, the parent is
retained only if the entire nested query has no match. Negated subtrees do not
produce columns and cannot contain sorting or aggregations. Missing relations
are evaluated against the loaded dataset.

Each query node accepts the same `degree_filters` as `show_type_instances`,
AND-combined with its data-property filters and evaluated before aggregation.
Each node's `sorting` accepts legacy `[predicate, is_asc]` pairs as well as
`{"kind":"property","predicate":"rdfs:label","order":"asc"}` and
`{"kind":"degree","direction":"total","order":"desc"}` objects. A degree
sort may optionally specify an object predicate. Keys are ordered by priority,
with parent keys before child keys. Degree sorting requires an instance column;
it is invalid for aggregation-only nodes.

## tool: query_info

state: implemented

returns `row_count`, `query` with
the same structure as the input parameter.


## tool: query_reset

state: implemented

reset the query and drop all result

## tool: query_export

state: implemented

argument: file_name (output file path)

It should use same csv export funcitonality as in ui.
Write the query result table as CSV to the requested file and return the saved
file path.
If not query exists return error that query_run must be used first

## tool: query_get_range

state: implemented

Return the half-open row range from the query result, limited to 100 rows
(see also `get_type_instance_range`). Omitted columns use the query's selected
columns; an empty list returns all query columns.




# Type Instances

# tool: show_type_instances

state: implemented

scope: dataset|working_graph

Keep the existing optional `filters` for data properties. Add optional
`degree_filters`, AND-combined with each other and the data-property filters.
Each degree filter has `direction` (`in`, `out`, or `total`), optional object
`predicate` IRI (omitted means all object predicates), numeric `operator`
(`eq`, `lt`, `lte`, `gt`, `gte`), and nonnegative integer `value`.

Degrees count references in the entire dataset, not just the filtered instances
or working graph. `total` is `in + out`; self-references count twice, duplicate
stored references count individually, and `rdf:type` is excluded. Unknown or
non-object predicates return an error. A known object predicate with no matching
references has degree zero.

Apply optional `sort_by` after filtering, with a single sort key. Use `kind` to
select property or degree sorting; `order` is `asc` or `desc`. Property sorting
uses the existing UI semantics and display language. Ties are ordered by IRI.
Omitting `sort_by` preserves the existing unsorted behavior.

```json
{
  "type_name": "dbo:Person",
  "filters": [{"attribute": "rdfs:label", "operator": "Contains", "value": "a"}],
  "degree_filters": [
    {"direction": "in", "predicate": "dbo:designer", "operator": "gte", "value": 2}
  ],
  "sort_by": {"kind": "degree", "direction": "in", "predicate": "dbo:designer", "order": "desc"}
}
```

Property sorting uses `{"kind": "property", "predicate": "rdfs:label",
"order": "asc"}`. For degree sorting, omit `predicate` to count all object
predicates. The displayed table, range reads and CSV export use the resulting
filtered and sorted rows. `wg_add_type_instances` keeps its existing
data-property filters.

## tool: type_instance_info

state: implemented

Show the state of type instances (what type is selected, what columns, how many rows)
What is currently selected row (get node iri)

  - what are current data
  - in tables (columns, rows, type-iri)

## tool: type_instances_export

state: implemented

Export the selected type table to the CSV file specified by `file_name`, using the same filtered rows, visible columns, and display settings as the UI export.

## tool: type_instances_value_statistics

state: implemented

input parameter: data_property IRI

Create value statistics for the selected property's filtered type-instance rows.
Return occurrence and missing counts, the most frequent literal values, and a
numeric summary when applicable. If the property does not exist for the selected
type, return an error.


# RDFGlance Skill

Allgemeine hinweise
- Wie such mach nach begriffen. Wie viele Character sind mänlich. (Es ist objekt oder property) auch Programmieren sprachen.
- Erkennen ist es eine Instanz, Type, Objektproperty, Dataproperty. Auch iri tragen informationen (meist hinter #). Authomatisch Label extrahieren
- Wie kann ich über beziehungen navigieren. Agent weiß nicht dass es in typen sind. 
- Wie kann ich Datenset beschreiben

Operationen, die fehlen

- Verbindungen zwischen nodes Suchen
  - Strategie 1. Extrahieren
  - Über graph
  - Über visual query
- Visual query mit fehlenden Properties (z.B FilmRolen die keinen Character haben)

Suggestions
- Es kann mehrere Suggestions geben
- load_data gibt nur die gesamtanzahl der noden und suggestions

  