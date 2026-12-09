# Dataset and table examples

All JSON blocks are arguments to the named MCP tool, not tool responses. The
examples use `programming_languages.ttl`; replace IRIs with identifiers returned
by the current dataset. Check the connected server's schema before calling.

## Example schema

On the bundled sample, `get_dataset_profile` with `{}` returned 1,286 nodes,
1,414 literal properties, 3,295 references and six types. Counts depend on the
loaded data and can change. Representative type counts and relationships:

| Type | Instances | Relevant properties and outgoing references |
| --- | ---: | --- |
| `dbo:ProgrammingLanguage` | 840 | `rdfs:label`, `dbo:latestReleaseDate`; `dbo:designer` to `dbo:Person`, `dbo:influencedBy` to languages, `dbp:typing` to `dbo:Typing`, `dbp:paradigm` to paradigms |
| `dbo:Person` | 278 | `rdfs:label`; `dbp:nationality` to `dbo:Nationality`; incoming `dbo:designer` from languages |
| `dbo:Typing` | 36 | `rdfs:label`; incoming `dbp:typing` from languages |
| `yago:Paradigm113804375` | 104 | `rdfs:label`; incoming `dbp:paradigm` from languages |
| `dbo:Nationality` | 10 | incoming `dbp:nationality` from people |
| `_untyped` | 19 | `dbo:latestReleaseDate` |

`dbp:paradigm`, `dbp:typing`, and `dbp:nationality` also occur as literal
properties on some nodes. An IRI's presence as a data property does not imply
that it is an object reference, or vice versa. A label property can be absent;
check `label_property` in the profile rather than assuming `rdfs:label`.

## Profile, search and nodes

Call `get_dataset_profile` with `{}`; use `{"include_data_properties":false}`
when only types and references are needed. Then inspect a type:

`get_type_info`:
```json
{"type_iri":"dbo:ProgrammingLanguage"}
```

`search` (case-sensitive substring; a combined result limit):
```json
{"search_text":"Wirth","max_result":10,"search_literals":true,"search_instance_iris":true}
```

Only literal search results are displayed in Browse; an IRI-only search does
not change the UI. Search labels are not unique identifiers. Inspect a returned
node and its outgoing and incoming references:

`get_node_info`:
```json
{"node_iris":["dbr:Niklaus_Wirth"]}
```

`show_node` opens Browse, subject to the tool confirming success:
```json
{"iri":"dbr:Niklaus_Wirth"}
```

## Filter and sort a table

`show_type_instances`, filter data properties and reference degrees with AND:
```json
{
  "type_name":"dbo:Person",
  "degree_filters":[{"direction":"in","predicate":"dbo:designer","operator":"gte","value":2}],
  "sort_by":{"kind":"degree","direction":"in","predicate":"dbo:designer","order":"desc"}
}
```

On the sample this returned 37 matches. Incoming degree counts the whole
dataset, including nodes outside a table or working graph; `rdf:type` is
excluded and a self-reference counts twice in `total`. Omitting the predicate
counts all object predicates. `scope` defaults to `dataset`; use
`"working_graph"` to restrict the rows, not the degree calculation.

`get_type_instance_range` reads the most recently shown table:
```json
{"from":0,"to":10,"columns":["rdfs:label"]}
```

Ranges are half-open and at most 100 rows. The IRI is always included; omit
`columns` for all properties or pass `[]` for IRIs only. `type_instance_info`
with `{}` reports the selected type, filtered and total row counts, selection
and enabled columns without switching view.

`show_type_instances` with a literal value count:
```json
{
  "type_name":"dbo:Person",
  "filters":[{"attribute":"rdfs:label","operator":"ValueCountGraterThen","value":"1"}]
}
```

The operator matches strictly more literal values than the nonnegative integer
encoded as a string. Missing properties have zero values; invalid thresholds
match nothing. It does not count object references. The same operator works in
Visual Query predicate filters and `wg_add_type_instances`.

`type_instances_value_statistics`, after selecting a table containing the
property, computes occurrences, missing values, up to 10 common literals and
numeric summary where applicable, over filtered rows:
```json
{"data_property":"rdfs:label"}
```

For CSV export, `type_instances_export` takes `{"file_name":"/path/to/table.csv"}`
and exports all filtered rows and visible property columns. Export overwrites
existing files; obtain authorization for the destination first.