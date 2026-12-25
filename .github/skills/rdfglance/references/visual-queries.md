# Visual Query examples

JSON blocks are arguments to the named MCP tool, not results. The schema and
IRIs are from the programming-languages sample; inspect the actual dataset and
connected tool schema first. Visual Query identifiers must use known prefixes,
not full IRIs. Each `query_run` replaces the current query/result and opens the
Visual Query view; do not claim a view change unless confirmed.

## Languages designed by a person

`query_run`:
```json
{
  "query":{
    "type_iri":"dbo:Person",
    "instance_iris":["dbr:Niklaus_Wirth"],
    "visible_predicates":["rdfs:label"],
    "references":[{
      "predicate":"dbo:designer",
      "is_outgoing":false,
      "table_query":{
        "type_iri":"dbo:ProgrammingLanguage",
        "visible_predicates":["rdfs:label"]
      }
    }]
  }
}
```

The stored edge points from a language to a person, hence the reverse traversal
from the person. The sample returned seven rows, including Pascal and Modula-2.
`instance_iris` matches any listed IRI; omitted or null means no instance
filter, `[]` matches nothing. It is AND-combined with other filters.

Alternatively, replace `instance_iris` with this literal filter when the user
provided a name rather than an IRI; labels need not uniquely identify a node:
```json
{"predicate_filters":[{"predicate_iri":"rdfs:label","filter_type":"Equals","filter_value":"Niklaus Wirth"}]}
```

`query_get_range` reads the result:
```json
{"from":0,"to":10}
```

Ranges are half-open and limited to 100. Omit `columns` for visible columns;
`[]` returns all. `query_info` with `{}` reports result columns and row count.
Column selection uses the returned objects, including `predicate`, `type`,
`aggregation`, and `table_idx`. This differs from type-table column selection.
Use the count and paginate before claiming the result is complete.

## Aggregate: labels by typing category

`query_run`:
```json
{
  "query":{
    "type_iri":"dbo:Typing",
    "visible_predicates":["rdfs:label"],
    "references":[{
      "predicate":"dbp:typing",
      "is_outgoing":false,
      "table_query":{
        "type_iri":"dbo:ProgrammingLanguage",
        "visible_predicates":["rdfs:label"],
        "aggregations":[{"predicate_iri":"rdfs:label","aggregation_type":"Count"}],
        "sorting":[["rdfs:label",false]]
      }
    }]
  }
}
```

The sample returned 36 categories, led by Dynamic typing (103). This counts
`rdfs:label` values, not necessarily every language: missing or multiple values
can make the distinction important. Other supported aggregation types include
`Sum`, `Avg`, `Min`, and `Max`; verify their applicability to the property.

## No matching relationship

`query_run`, people for whom the loaded dataset has no matching design of PL360:
```json
{
  "query":{
    "type_iri":"dbo:Person",
    "visible_predicates":["rdfs:label"],
    "references":[{
      "predicate":"dbo:designer",
      "is_outgoing":false,
      "not_exists":true,
      "table_query":{"type_iri":"dbo:ProgrammingLanguage","instance_iris":["dbr:PL360"]}
    }]
  }
}
```

The sample returned 277 people. Absence is limited to loaded data, not proof
about the world. The whole nested query is tested; a negated subtree has no
output columns and cannot contain sorting or aggregation.

## Degree filter and ordered sorting

`query_run`:
```json
{
  "query":{
    "type_iri":"dbo:Person",
    "visible_predicates":["rdfs:label"],
    "degree_filters":[{"direction":"in","predicate":"dbo:designer","operator":"gte","value":2}],
    "sorting":[
      {"kind":"degree","direction":"in","predicate":"dbo:designer","order":"desc"},
      ["rdfs:label",true]
    ]
  }
}
```

The sample returned 37 people. Degree filters are dataset-wide and combined
with literal filters. Sort keys are prioritized in order, parent before child;
degree sorting requires an instance column and cannot sort an aggregation-only
table. Degree values are not automatically included in the output.

## Show and sort instance IRIs

Set `"show_iri": true` on a query table to include the instance IRI before its
data properties. This defaults to true for types without data properties.
Use `"sorting": [["@id", true]]` for ascending IRI order or `false` for
descending. MCP result metadata identifies this column with `"predicate":
"@id"`; CSV labels it `IRI`.

`query_export` takes `{"file_name":"/path/to/query.csv"}` and writes the
complete result, overwriting an existing file. Obtain authorization first.