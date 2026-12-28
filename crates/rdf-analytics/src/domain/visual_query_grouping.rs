use std::{cmp::Ordering, collections::HashSet};

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use indexmap::IndexMap;
use rdf_core::{DataTypeIndex, Indexers, IriIndex, LangIndex, Literal, NodeData, PrefixManager};

const XSD: &str = "http://www.w3.org/2001/XMLSchema#";

use super::{
    type_index::TypeInstanceIndex,
    visual_query::{
        GroupedQueryResult, GroupedResultColumn, GroupedResultValue, HavingOperator, QueryAggregation, ResultAggregate,
        ResultColumn, VisualQuery,
    },
};

#[derive(Clone, Copy)]
enum Cell<'a> {
    Missing,
    Iri(IriIndex),
    Literal(&'a Literal),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum TermKey<'a> {
    Missing,
    Iri(IriIndex),
    Text(&'a str, Option<LangIndex>),
    Typed(&'a str, DataTypeIndex),
}

impl<'a> Cell<'a> {
    fn key(self, indexers: &'a Indexers) -> TermKey<'a> {
        match self {
            Self::Missing | Self::Literal(Literal::NoValue()) => TermKey::Missing,
            Self::Iri(id) => TermKey::Iri(id),
            Self::Literal(literal) => {
                let text = literal.as_str_ref(indexers);
                match literal {
                    Literal::LangString(lang, _) | Literal::LangShortString(lang, _) => {
                        TermKey::Text(text, Some(*lang))
                    }
                    Literal::TypedString(datatype, _) => TermKey::Typed(text, *datatype),
                    _ => TermKey::Text(text, None),
                }
            }
        }
    }

    fn output(self) -> GroupedResultValue {
        match self {
            Self::Missing | Self::Literal(Literal::NoValue()) => GroupedResultValue::Missing,
            Self::Iri(id) => GroupedResultValue::Iri(id),
            Self::Literal(literal) => GroupedResultValue::Literal(literal.clone()),
        }
    }
}

#[derive(Clone, Copy)]
struct InputColumn {
    slot: usize,
    predicate: Option<IriIndex>,
}

impl InputColumn {
    fn read<'a>(self, row: &[IriIndex], data: &'a NodeData, language: LangIndex) -> Cell<'a> {
        let Some(&id) = row.get(self.slot) else {
            return Cell::Missing;
        };
        let Some((_, node)) = data.get_node_by_index(id) else {
            return Cell::Missing;
        };
        match self.predicate {
            None => Cell::Iri(id),
            Some(predicate) => node
                .get_property_count(predicate, language)
                .map_or(Cell::Missing, |(literal, _)| Cell::Literal(literal)),
        }
    }
}

struct GroupingPlan<'a> {
    definition: &'a QueryAggregation,
    keys: Vec<InputColumn>,
    aggregates: Vec<Option<InputColumn>>,
}

impl VisualQuery {
    pub fn validate_grouping(&self, type_index: &TypeInstanceIndex) -> Result<(), String> {
        self.grouping_plan(type_index).map(|_| ())
    }

    fn grouping_plan(&self, type_index: &TypeInstanceIndex) -> Result<GroupingPlan<'_>, String> {
        if !self.joined_rows_ready {
            return Err("Run the base query first.".into());
        }
        let definition = self.grouping.as_ref().ok_or("Add a grouping definition.")?;
        if definition.aggregates.is_empty() {
            return Err("Add at least one aggregate.".into());
        }
        let root = self.root_table.as_ref().ok_or("Add a query table first.")?;
        let lookup = |column: ResultColumn| {
            let (id, predicate) = match column {
                ResultColumn::Iri(id) => (id, None),
                ResultColumn::Property { table, predicate } => (table, Some(predicate)),
            };
            let (slot, table) = root
                .iter_tables()
                .take(self.tables_pro_row)
                .enumerate()
                .find(|(_, table)| table.id == id)
                .ok_or("A grouping column refers to an unavailable query table.")?;
            if let Some(predicate) = predicate
                && !type_index
                    .types
                    .get(&table.type_iri)
                    .is_some_and(|data| data.properties.contains_key(&predicate))
            {
                return Err("A grouping column refers to an unavailable property.");
            }
            Ok(InputColumn { slot, predicate })
        };
        let keys = definition
            .group_by
            .iter()
            .copied()
            .map(lookup)
            .collect::<Result<_, _>>()?;
        let aggregates = definition
            .aggregates
            .iter()
            .map(|aggregate| match *aggregate {
                ResultAggregate::CountRows => Ok(None),
                ResultAggregate::Count(column) | ResultAggregate::CountDistinct(column) => lookup(column).map(Some),
                ResultAggregate::Sum(column)
                | ResultAggregate::Avg(column)
                | ResultAggregate::Min(column)
                | ResultAggregate::Max(column) => match column {
                    ResultColumn::Iri(_) => Err("IRI columns support Count and Count distinct only."),
                    _ => lookup(column).map(Some),
                },
            })
            .collect::<Result<_, _>>()?;
        for filter in &definition.having {
            if filter.aggregate_index >= definition.aggregates.len() {
                return Err("A HAVING filter refers to an unavailable aggregate.".into());
            }
        }
        Ok(GroupingPlan {
            definition,
            keys,
            aggregates,
        })
    }

    pub fn run_grouping(
        &mut self,
        data: &NodeData,
        type_index: &TypeInstanceIndex,
        prefixes: &PrefixManager,
        language: LangIndex,
    ) -> Result<(), String> {
        let xsd_prefix = prefixes.prefixes.get_by_left(XSD).map(AsRef::as_ref);
        self.grouped_result = Some(
            self.grouping_plan(type_index)?
                .evaluate(self, data, xsd_prefix, language)?,
        );
        Ok(())
    }
}

struct Group<'a> {
    key_values: Vec<Cell<'a>>,
    aggregates: Vec<Accumulator<'a>>,
}

impl<'a> Group<'a> {
    fn new(key_values: Vec<Cell<'a>>, operations: &[ResultAggregate]) -> Self {
        Self {
            key_values,
            aggregates: operations.iter().copied().map(Accumulator::new).collect(),
        }
    }
}

impl GroupingPlan<'_> {
    fn evaluate(
        &self,
        query: &VisualQuery,
        data: &NodeData,
        xsd_prefix: Option<&str>,
        language: LangIndex,
    ) -> Result<GroupedQueryResult, String> {
        let operations = &self.definition.aggregates;
        let mut groups = IndexMap::new();
        if self.keys.is_empty() {
            groups.insert(Vec::new(), Group::new(Vec::new(), operations));
        }
        for row_index in 0..query.len() {
            let start = row_index * query.tables_pro_row;
            let row = query
                .instances
                .get(start..start + query.tables_pro_row)
                .ok_or("Joined rows no longer match the query columns. Run the base query again.")?;
            let values: Vec<_> = self.keys.iter().map(|key| key.read(row, data, language)).collect();
            let key: Vec<_> = values.iter().map(|value| value.key(&data.indexers)).collect();
            let group = groups.entry(key).or_insert_with(|| Group::new(values, operations));
            for (index, (accumulator, column)) in group.aggregates.iter_mut().zip(&self.aggregates).enumerate() {
                let value = column.map_or(Cell::Missing, |column| column.read(row, data, language));
                accumulator
                    .push(value, &data.indexers, xsd_prefix)
                    .map_err(|error| format!("Aggregate {}: {error}", index + 1))?;
            }
        }

        let mut rows = Vec::new();
        let mut thresholds = vec![None; self.definition.having.len()];
        for group in groups.into_values() {
            let values: Vec<_> = group.aggregates.into_iter().map(Accumulator::finish).collect();
            let mut keep = true;
            for (index, filter) in self.definition.having.iter().enumerate() {
                let output = &values[filter.aggregate_index];
                let Some(value) = comparable_output(output, &data.indexers, xsd_prefix)? else {
                    keep = false;
                    continue;
                };
                let kind = value.kind();
                let threshold = match &thresholds[index] {
                    Some((previous_kind, parsed)) if *previous_kind == kind => *parsed,
                    _ => {
                        let parsed = kind
                            .parse(&filter.value)
                            .map_err(|error| format!("HAVING filter {}: {error}", index + 1))?;
                        thresholds[index] = Some((kind, parsed));
                        parsed
                    }
                };
                let order = value.compare(threshold)?;
                keep &= match filter.operator {
                    HavingOperator::Eq => order.is_eq(),
                    HavingOperator::Ne => !order.is_eq(),
                    HavingOperator::Lt => order.is_lt(),
                    HavingOperator::Lte => !order.is_gt(),
                    HavingOperator::Gt => order.is_gt(),
                    HavingOperator::Gte => !order.is_lt(),
                };
            }
            if keep {
                rows.push(group.key_values.into_iter().map(Cell::output).chain(values).collect());
            }
        }
        let columns = self
            .definition
            .group_by
            .iter()
            .copied()
            .map(GroupedResultColumn::GroupKey)
            .chain(operations.iter().copied().map(GroupedResultColumn::Aggregate))
            .collect();
        Ok(GroupedQueryResult { columns, rows })
    }
}

enum Accumulator<'a> {
    Count {
        rows: bool,
        count: i64,
    },
    Distinct(HashSet<TermKey<'a>>),
    Numeric {
        average: bool,
        sum: f64,
        count: usize,
    },
    Extrema {
        max: bool,
        value: Option<(&'a Literal, Comparable<'a>)>,
    },
}

impl<'a> Accumulator<'a> {
    fn new(aggregate: ResultAggregate) -> Self {
        match aggregate {
            ResultAggregate::CountRows => Self::Count { rows: true, count: 0 },
            ResultAggregate::Count(_) => Self::Count { rows: false, count: 0 },
            ResultAggregate::CountDistinct(_) => Self::Distinct(HashSet::new()),
            ResultAggregate::Sum(_) => Self::Numeric {
                average: false,
                sum: 0.0,
                count: 0,
            },
            ResultAggregate::Avg(_) => Self::Numeric {
                average: true,
                sum: 0.0,
                count: 0,
            },
            ResultAggregate::Min(_) => Self::Extrema {
                max: false,
                value: None,
            },
            ResultAggregate::Max(_) => Self::Extrema { max: true, value: None },
        }
    }

    fn push(&mut self, cell: Cell<'a>, indexers: &'a Indexers, xsd_prefix: Option<&str>) -> Result<(), String> {
        let missing = matches!(cell, Cell::Missing | Cell::Literal(Literal::NoValue()));
        match self {
            Self::Count { rows, count } => *count += i64::from(*rows || !missing),
            _ if missing => {}
            Self::Distinct(values) => {
                values.insert(cell.key(indexers));
            }
            Self::Numeric { sum, count, .. } => {
                let Cell::Literal(literal) = cell else { unreachable!() };
                *sum += match comparable_literal(literal, indexers, xsd_prefix)? {
                    Comparable::Int(value) => value as f64,
                    Comparable::Float(value) => value,
                    _ => return Err("Sum and average require numeric RDF literals.".into()),
                };
                if !sum.is_finite() {
                    return Err("The numeric total is out of range.".into());
                }
                *count += 1;
            }
            Self::Extrema { max, value } => {
                let Cell::Literal(literal) = cell else { unreachable!() };
                let candidate = comparable_literal(literal, indexers, xsd_prefix)?;
                let replace = match value {
                    Some((_, previous)) => {
                        candidate.compare(*previous)? == if *max { Ordering::Greater } else { Ordering::Less }
                    }
                    None => true,
                };
                if replace {
                    *value = Some((literal, candidate));
                }
            }
        }
        Ok(())
    }

    fn finish(self) -> GroupedResultValue {
        match self {
            Self::Count { count, .. } => GroupedResultValue::Int(count),
            Self::Distinct(values) => GroupedResultValue::Int(values.len() as i64),
            Self::Numeric { count: 0, .. } | Self::Extrema { value: None, .. } => GroupedResultValue::Missing,
            Self::Numeric { average, sum, count } => {
                GroupedResultValue::Float(if average { sum / count as f64 } else { sum })
            }
            Self::Extrema {
                value: Some((literal, _)),
                ..
            } => GroupedResultValue::Literal(literal.clone()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ComparableKind {
    Int,
    Float,
    Date,
    LocalDateTime,
    DateTime,
    Time,
    Text,
}

#[derive(Clone, Copy)]
enum Comparable<'a> {
    Int(i64),
    Float(f64),
    Date(NaiveDate),
    LocalDateTime(NaiveDateTime),
    DateTime(DateTime<Utc>),
    Time(NaiveTime),
    Text(&'a str),
}

impl ComparableKind {
    fn parse(self, input: &str) -> Result<Comparable<'_>, String> {
        let value = input.trim();
        let invalid = |kind| format!("Expected {kind}, got {input:?}.");
        Ok(match self {
            Self::Int => Comparable::Int(value.parse().map_err(|_| invalid("an integer"))?),
            Self::Float => Comparable::Float(
                value
                    .parse::<f64>()
                    .ok()
                    .filter(|number| number.is_finite())
                    .ok_or_else(|| invalid("a finite number"))?,
            ),
            Self::Date => Comparable::Date(value.parse().map_err(|_| invalid("an ISO date"))?),
            Self::LocalDateTime => {
                Comparable::LocalDateTime(value.parse().map_err(|_| invalid("an ISO date and time"))?)
            }
            Self::DateTime => Comparable::DateTime(
                DateTime::parse_from_rfc3339(value)
                    .map_err(|_| invalid("an ISO date and time with timezone"))?
                    .to_utc(),
            ),
            Self::Time => Comparable::Time(value.parse().map_err(|_| invalid("an ISO time"))?),
            Self::Text => Comparable::Text(input),
        })
    }
}

impl Comparable<'_> {
    fn kind(self) -> ComparableKind {
        match self {
            Self::Int(_) => ComparableKind::Int,
            Self::Float(_) => ComparableKind::Float,
            Self::Date(_) => ComparableKind::Date,
            Self::LocalDateTime(_) => ComparableKind::LocalDateTime,
            Self::DateTime(_) => ComparableKind::DateTime,
            Self::Time(_) => ComparableKind::Time,
            Self::Text(_) => ComparableKind::Text,
        }
    }

    fn compare(self, other: Self) -> Result<Ordering, String> {
        Ok(match (self, other) {
            (Self::Int(a), Self::Int(b)) => a.cmp(&b),
            (Self::Float(a), Self::Float(b)) => a.partial_cmp(&b).unwrap(),
            (Self::Int(a), Self::Float(b)) => (a as f64).partial_cmp(&b).unwrap(),
            (Self::Float(a), Self::Int(b)) => a.partial_cmp(&(b as f64)).unwrap(),
            (Self::Date(a), Self::Date(b)) => a.cmp(&b),
            (Self::LocalDateTime(a), Self::LocalDateTime(b)) => a.cmp(&b),
            (Self::DateTime(a), Self::DateTime(b)) => a.cmp(&b),
            (Self::Time(a), Self::Time(b)) => a.cmp(&b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            _ => return Err("Cannot compare values of different types.".into()),
        })
    }
}

fn comparable_literal<'a>(
    literal: &Literal,
    indexers: &'a Indexers,
    xsd_prefix: Option<&str>,
) -> Result<Comparable<'a>, String> {
    let input = literal.as_str_ref(indexers);
    let datatype = match literal {
        Literal::TypedString(id, _) => indexers.datatype_indexer.index_to_str(*id as IriIndex),
        _ => None,
    };
    let local_name = datatype.and_then(|iri| {
        iri.strip_prefix(XSD).or_else(|| {
            let (prefix, local) = iri.split_once(':')?;
            (Some(prefix) == xsd_prefix).then_some(local)
        })
    });
    let kind = match local_name {
        Some(
            "integer" | "int" | "long" | "short" | "byte" | "nonNegativeInteger" | "positiveInteger" | "unsignedInt"
            | "unsignedLong" | "unsignedShort" | "unsignedByte" | "nonPositiveInteger" | "negativeInteger",
        ) => ComparableKind::Int,
        Some("decimal" | "float" | "double") => ComparableKind::Float,
        Some("date") => ComparableKind::Date,
        Some("time") => ComparableKind::Time,
        Some("dateTime" | "dateTimeStamp") => {
            if DateTime::parse_from_rfc3339(input).is_ok() {
                ComparableKind::DateTime
            } else {
                ComparableKind::LocalDateTime
            }
        }
        _ => ComparableKind::Text,
    };
    kind.parse(input)
}

fn comparable_output<'a>(
    value: &GroupedResultValue,
    indexers: &'a Indexers,
    xsd_prefix: Option<&str>,
) -> Result<Option<Comparable<'a>>, String> {
    Ok(match value {
        GroupedResultValue::Missing | GroupedResultValue::Iri(_) => None,
        GroupedResultValue::Literal(literal) => Some(comparable_literal(literal, indexers, xsd_prefix)?),
        GroupedResultValue::Int(value) => Some(Comparable::Int(*value)),
        GroupedResultValue::Float(value) => Some(Comparable::Float(*value)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::visual_query::{
        AggregatedValue, HavingFilter, PredicateAggregation, QueryReference, TableQuery, TableQueryId,
    };

    fn typed(data: &mut NodeData, datatype: &str, text: &str) -> Literal {
        Literal::TypedString(
            data.indexers.get_data_type_index(datatype),
            data.indexers.literal_cache.push_str(text),
        )
    }

    #[test]
    fn groups_joined_rows_by_table_occurrence_and_counts_distinct_iris() {
        use GroupedResultValue::{Int, Iri};
        let mut data = NodeData::new();
        let (_, cache) = data.split_mut();
        let a = cache.get_node_index_or_insert("ex:a", false);
        let b = cache.get_node_index_or_insert("ex:b", false);
        let root = TableQueryId(8);
        let child = TableQueryId(4);
        let mut query = VisualQuery::default();
        query.root_table = Some(TableQuery {
            id: root,
            references: vec![QueryReference {
                table_query: TableQuery {
                    id: child,
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        });
        query.tables_pro_row = 2;
        let instances = vec![a, b, a, b, a, a, b, a];
        query.set_joined_rows(instances.clone(), Vec::new());
        query.grouping = Some(QueryAggregation {
            group_by: vec![ResultColumn::Iri(root)],
            aggregates: vec![
                ResultAggregate::CountRows,
                ResultAggregate::CountDistinct(ResultColumn::Iri(child)),
            ],
            ..Default::default()
        });
        query
            .run_grouping(&data, &TypeInstanceIndex::default(), &PrefixManager::default(), 0)
            .unwrap();
        assert!(query.grouped_result.unwrap().rows == [vec![Iri(a), Int(3), Int(2)], vec![Iri(b), Int(1), Int(1)]]);
        assert_eq!(query.instances, instances);
    }

    #[test]
    fn groups_equal_literal_text_and_applies_typed_having_with_missing_inputs() {
        use GroupedResultValue::{Float, Int, Literal as CellLiteral, Missing};
        let mut data = NodeData::new();
        let kind = data.get_type_index("ex:Item");
        let group = data.get_predicate_index("ex:group");
        let date = data.get_predicate_index("ex:date");
        let text = data.get_predicate_index("ex:text");
        let number = data.get_predicate_index("ex:number");
        let mut instances = Vec::new();
        for (iri, key, values) in [
            ("ex:a", Some("same group"), Some(("2025-02-03", "apple", "2"))),
            ("ex:b", Some("same group"), Some(("2025-02-04", "zebra", "4"))),
            ("ex:c", Some("same group"), None),
            ("ex:d", None, None),
        ] {
            let mut properties = Vec::new();
            if let Some(key) = key {
                properties.push((group, Literal::String(data.indexers.literal_cache.push_str(key))));
            }
            if let Some((d, s, n)) = values {
                properties.extend([
                    (date, typed(&mut data, "xsd:date", d)),
                    (text, typed(&mut data, "ex:integer", s)),
                    (number, typed(&mut data, "xsd:integer", n)),
                ]);
            }
            let (_, cache) = data.split_mut();
            let id = cache.get_node_index_or_insert(iri, false);
            let (_, node) = cache.get_node_by_index_mut(id).unwrap();
            node.types.push(kind);
            node.properties = properties;
            node.has_subject = true;
            instances.push(id);
        }
        let mut index = TypeInstanceIndex::default();
        index.update(&data);
        let table = TableQueryId(1);
        let property = |predicate| ResultColumn::Property { table, predicate };
        let mut query = VisualQuery::default();
        query.root_table = Some(TableQuery {
            id: table,
            type_iri: kind,
            ..Default::default()
        });
        query.tables_pro_row = 1;
        query.set_joined_rows(instances, Vec::new());
        query.grouping = Some(QueryAggregation {
            group_by: vec![property(group)],
            aggregates: vec![
                ResultAggregate::Min(property(date)),
                ResultAggregate::Max(property(text)),
                ResultAggregate::Count(property(number)),
                ResultAggregate::Sum(property(number)),
                ResultAggregate::Avg(property(number)),
            ],
            ..Default::default()
        });
        let prefixes = PrefixManager::default();
        query.run_grouping(&data, &index, &prefixes, 0).unwrap();
        let rows = &query.grouped_result.as_ref().unwrap().rows;
        assert_eq!(rows.len(), 2);
        assert!(rows[1] == [Missing, Missing, Missing, Int(0), Missing, Missing]);
        let lexical = |value: &GroupedResultValue| match value {
            CellLiteral(literal) => literal.as_str_ref(&data.indexers),
            _ => panic!("expected literal"),
        };
        assert_eq!(lexical(&rows[0][0]), "same group");
        assert_eq!(lexical(&rows[0][1]), "2025-02-03");
        assert_eq!(lexical(&rows[0][2]), "zebra");
        assert!(rows[0][3..] == [Int(2), Float(6.0), Float(3.0)]);

        query.grouping.as_mut().unwrap().having = vec![
            HavingFilter {
                aggregate_index: 0,
                operator: HavingOperator::Lte,
                value: "2025-02-03".into(),
            },
            HavingFilter {
                aggregate_index: 1,
                operator: HavingOperator::Gt,
                value: "yak".into(),
            },
        ];
        query.run_grouping(&data, &index, &prefixes, 0).unwrap();
        assert_eq!(query.grouped_result.as_ref().unwrap().rows.len(), 1);
        query.grouping.as_mut().unwrap().having[0].value = "not a date".into();
        assert!(
            query
                .run_grouping(&data, &index, &prefixes, 0)
                .unwrap_err()
                .contains("ISO date")
        );
    }

    #[test]
    fn counts_completed_empty_or_aggregate_only_rows_but_rejects_unavailable_inputs() {
        let data = NodeData::new();
        let index = TypeInstanceIndex::default();
        let prefixes = PrefixManager::default();
        let mut query = VisualQuery::default();
        query.root_table = Some(TableQuery::default());
        query.grouping = Some(QueryAggregation {
            aggregates: vec![ResultAggregate::CountRows],
            ..Default::default()
        });
        assert!(
            query
                .validate_grouping(&index)
                .unwrap_err()
                .contains("Run the base query")
        );

        query.set_joined_rows(Vec::new(), Vec::new());
        query.run_grouping(&data, &index, &prefixes, 0).unwrap();
        assert!(query.grouped_result.as_ref().unwrap().rows == [vec![GroupedResultValue::Int(0)]]);

        let root = query.root_table.as_mut().unwrap();
        root.aggregations.push(PredicateAggregation::default());
        (query.tables_pro_row, query.aggregations_pro_row) = root.refresh_table_data();
        query.set_joined_rows(Vec::new(), vec![AggregatedValue::Int(22), AggregatedValue::Empty]);
        query.run_grouping(&data, &index, &prefixes, 0).unwrap();
        assert!(query.grouped_result.as_ref().unwrap().rows == [vec![GroupedResultValue::Int(2)]]);

        let table = query.root_table.as_ref().unwrap().id;
        query.grouping.as_mut().unwrap().group_by = vec![ResultColumn::Iri(table)];
        assert!(
            query
                .validate_grouping(&index)
                .unwrap_err()
                .contains("unavailable query table")
        );
        let root = query.root_table.as_mut().unwrap();
        root.aggregations.clear();
        (query.tables_pro_row, query.aggregations_pro_row) = root.refresh_table_data();
        query.set_joined_rows(Vec::new(), Vec::new());
        query.grouping.as_mut().unwrap().group_by = vec![ResultColumn::Property { table, predicate: 0 }];
        assert!(
            query
                .validate_grouping(&index)
                .unwrap_err()
                .contains("unavailable property")
        );
    }
}
