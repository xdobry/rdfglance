use std::{borrow::Cow, io};

use crate::{
    IriIndex,
    domain::{
        LabelContext, NodeData,
        visual_query::{
            AggregatedValue, AggregationType, GroupedResultColumn, GroupedResultValue, ResultAggregate, ResultColumn,
            VisualQueryView,
        },
    },
};

pub(crate) struct GroupingTable {
    pub label: String,
    pub columns: Vec<(ResultColumn, String)>,
}

pub(crate) fn grouping_tables(view: &VisualQueryView, nodes: &NodeData, labels: &LabelContext) -> Vec<GroupingTable> {
    let Some(root) = &view.query.root_table else {
        return Vec::new();
    };
    root.iter_tables()
        .take_while(|table| table.aggregations.is_empty())
        .enumerate()
        .map(|(index, table)| {
            let type_name = nodes.type_display(table.type_iri, labels, &nodes.indexers);
            let mut columns = vec![(ResultColumn::Iri(table.id), "IRI".into())];
            if let Some(view) = view.table_views.get(&table.id) {
                columns.extend(view.visible_predicates.iter().map(|column| {
                    let predicate = column.predicate_index;
                    (
                        ResultColumn::Property {
                            table: table.id,
                            predicate,
                        },
                        nodes
                            .predicate_display(predicate, labels, &nodes.indexers)
                            .as_str()
                            .to_owned(),
                    )
                }));
            }
            GroupingTable {
                label: format!("{} (table {})", type_name.as_str(), index + 1),
                columns,
            }
        })
        .collect()
}

pub(crate) fn column_label(column: ResultColumn, tables: &[GroupingTable]) -> String {
    tables
        .iter()
        .find_map(|table| {
            let (_, name) = table.columns.iter().find(|(key, _)| *key == column)?;
            Some(format!("{} - {name}", table.label))
        })
        .unwrap_or_else(|| "Unavailable column".to_string())
}

pub(crate) fn aggregate_parts(aggregate: ResultAggregate) -> (&'static str, Option<ResultColumn>) {
    match aggregate {
        ResultAggregate::CountRows => ("Count rows", None),
        ResultAggregate::Count(column) => ("Count", Some(column)),
        ResultAggregate::CountDistinct(column) => ("Count distinct", Some(column)),
        ResultAggregate::Sum(column) => ("Sum", Some(column)),
        ResultAggregate::Avg(column) => ("Average", Some(column)),
        ResultAggregate::Min(column) => ("Minimum", Some(column)),
        ResultAggregate::Max(column) => ("Maximum", Some(column)),
    }
}

pub(crate) fn grouped_column_label(column: GroupedResultColumn, tables: &[GroupingTable]) -> String {
    match column {
        GroupedResultColumn::GroupKey(key) => column_label(key, tables),
        GroupedResultColumn::Aggregate(aggregate) => {
            let (name, column) = aggregate_parts(aggregate);
            match column {
                Some(column) => format!("{name} ({})", column_label(column, tables)),
                None => name.to_string(),
            }
        }
    }
}

pub fn grouped_value_text<'a>(value: &'a GroupedResultValue, nodes: &'a NodeData) -> Cow<'a, str> {
    match value {
        GroupedResultValue::Missing => Cow::Borrowed(""),
        GroupedResultValue::Iri(id) => Cow::Borrowed(nodes.get_node_by_index(*id).map_or("", |(iri, _)| iri.as_ref())),
        GroupedResultValue::Literal(literal) => Cow::Borrowed(literal.as_str_ref(&nodes.indexers)),
        GroupedResultValue::Int(value) => Cow::Owned(value.to_string()),
        GroupedResultValue::Float(value) => Cow::Owned(value.to_string()),
    }
}

#[derive(Clone, Copy)]
pub struct VisualQueryExportColumn {
    pub table_idx: usize,
    pub type_iri: IriIndex,
    pub source_index: usize,
    pub kind: VisualQueryColumnKind,
}

#[derive(Clone, Copy)]
pub enum VisualQueryColumnKind {
    Iri,
    Property(IriIndex),
    Aggregation(IriIndex, AggregationType),
}

impl VisualQueryView {
    pub fn export_displayed_csv<W: io::Write>(
        &self,
        wtr: &mut csv::Writer<W>,
        node_data: &NodeData,
        label_context: &LabelContext,
        show_grouped: bool,
    ) -> io::Result<()> {
        if let (true, Some(result)) = (show_grouped, &self.query.grouped_result) {
            let tables = grouping_tables(self, node_data, label_context);
            wtr.write_record(
                result
                    .columns
                    .iter()
                    .map(|column| grouped_column_label(*column, &tables)),
            )?;
            for row in &result.rows {
                let fields: Vec<_> = (0..result.columns.len())
                    .map(|index| {
                        row.get(index)
                            .map_or(Cow::Borrowed(""), |value| grouped_value_text(value, node_data))
                    })
                    .collect();
                wtr.write_record(fields.iter().map(|field| field.as_bytes()))?;
            }
            wtr.flush()
        } else {
            self.export_csv(wtr, node_data, label_context)
        }
    }

    pub fn export_columns(&self) -> Vec<VisualQueryExportColumn> {
        self.result_columns(false)
    }

    pub fn result_columns(&self, include_hidden: bool) -> Vec<VisualQueryExportColumn> {
        let Some(root_table) = self.query.root_table.as_ref() else {
            return Vec::new();
        };
        let mut columns = Vec::new();
        let mut has_aggregation = false;
        for (table_idx, table) in root_table.iter_tables().enumerate() {
            if !table.aggregations.is_empty() {
                has_aggregation = true;
                columns.extend(table.aggregations.iter().enumerate().map(|(offset, aggregation)| {
                    VisualQueryExportColumn {
                        table_idx,
                        type_iri: table.type_iri,
                        source_index: table.aggregation_index + offset,
                        kind: VisualQueryColumnKind::Aggregation(
                            aggregation.predicate_iri,
                            aggregation.aggregation_type,
                        ),
                    }
                }));
            } else if !has_aggregation {
                let view = &self.table_views[&table.id];
                if view.show_iri {
                    columns.push(VisualQueryExportColumn {
                        table_idx,
                        type_iri: table.type_iri,
                        source_index: table.row_index,
                        kind: VisualQueryColumnKind::Iri,
                    });
                }
                columns.extend(
                    view.visible_predicates
                        .iter()
                        .filter(|column| column.visible || include_hidden)
                        .map(|column| VisualQueryExportColumn {
                            table_idx,
                            type_iri: table.type_iri,
                            source_index: table.row_index,
                            kind: VisualQueryColumnKind::Property(column.predicate_index),
                        }),
                );
            }
        }
        columns
    }

    pub fn export_csv<W: io::Write>(
        &self,
        wtr: &mut csv::Writer<W>,
        node_data: &NodeData,
        label_context: &LabelContext,
    ) -> std::io::Result<()> {
        if self.query.root_table.is_some() {
            let columns = self.export_columns();
            let mut row: Vec<String> = columns
                .iter()
                .map(|column| match column.kind {
                    VisualQueryColumnKind::Iri => "IRI".to_string(),
                    VisualQueryColumnKind::Property(predicate) => node_data
                        .predicate_display(predicate, label_context, &node_data.indexers)
                        .as_str()
                        .to_string(),
                    VisualQueryColumnKind::Aggregation(predicate, aggregation) => format!(
                        "{}({})",
                        aggregation,
                        node_data
                            .predicate_display(predicate, label_context, &node_data.indexers)
                            .as_str(),
                    ),
                })
                .collect();
            wtr.write_record(&row)?;

            if self.query.instances.is_empty() && self.query.aggregated_values.is_empty() {
                return wtr.flush();
            }

            let instances_chunks: Box<dyn Iterator<Item = &[IriIndex]>> = if self.query.tables_pro_row == 0 {
                Box::new(
                    std::iter::repeat_n([].as_slice(), self.query.aggregated_values.len() / self.query.aggregations_pro_row),
                )
            } else {
                Box::new(self.query.instances.chunks(self.query.tables_pro_row))
            };

            let aggregated_chunks: Box<dyn Iterator<Item = &[AggregatedValue]>> = if self.query.aggregations_pro_row
                == 0
            {
                Box::new(std::iter::repeat_n([].as_slice(), self.query.instances.len() / self.query.tables_pro_row))
            } else {
                Box::new(self.query.aggregated_values.chunks(self.query.aggregations_pro_row))
            };

            for (instances, aggregated_values) in instances_chunks.zip(aggregated_chunks) {
                row.clear();
                row.extend(columns.iter().map(|column| {
                    let index = column.source_index;
                    match column.kind {
                        VisualQueryColumnKind::Iri => node_data
                            .get_node_by_index(instances[index])
                            .map(|(iri, _)| iri.to_string())
                            .unwrap_or_default(),
                        VisualQueryColumnKind::Property(predicate) => node_data
                            .get_node_by_index(instances[index])
                            .and_then(|(_, node)| node.get_property_count(predicate, label_context.language_index))
                            .map(|(value, _)| value.as_str_ref(&node_data.indexers).to_string())
                            .unwrap_or_default(),
                        VisualQueryColumnKind::Aggregation(..) => {
                            aggregated_values[index].to_display_str(&node_data.indexers).to_string()
                        }
                    }
                }));
                wtr.write_record(&row)?;
            }
        }
        wtr.flush()?;

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{
            RdfData,
            prefix_manager::PrefixManager,
            type_index::ColumnDesc,
            visual_query::{GroupedQueryResult, QueryReference, TableQuery, TableQueryView},
        },
        integration::rdfwrap::RDFWrap,
    };
    use rdf_core::{IriDisplay, Literal};

    #[test]
    fn csv_export_uses_displayed_grouped_rows_and_falls_back_to_joined_rows() {
        let mut node_data = NodeData::new();
        let type_iri = node_data.get_type_index("ex:Type");
        let predicate = node_data.get_predicate_index("ex:name");
        let first = node_data.node_cache.get_node_index_or_insert("ex:first", false);
        let second = node_data.node_cache.get_node_index_or_insert("ex:second", false);
        let literal = Literal::String(node_data.indexers.literal_cache.push_str("red, \"green\"\nblue"));
        let prefixes = PrefixManager::new();
        let context = LabelContext::new(0, IriDisplay::Prefixed, &prefixes);
        let mut view = VisualQueryView::default();
        let root = view.allocate_table_id();
        let child = view.allocate_table_id();
        view.query.root_table = Some(TableQuery {
            id: root,
            type_iri,
            references: vec![QueryReference {
                table_query: TableQuery {
                    id: child,
                    type_iri,
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        });
        view.table_views.insert(
            root,
            TableQueryView {
                show_iri: true,
                visible_predicates: vec![ColumnDesc {
                    predicate_index: predicate,
                    width: 100.0,
                    visible: true,
                }],
                ..Default::default()
            },
        );
        view.table_views.insert(child, TableQueryView::default());
        view.query.tables_pro_row = 1;
        view.query.instances.push(first);
        let property = ResultColumn::Property { table: root, predicate };
        view.query.grouped_result = Some(GroupedQueryResult {
            columns: vec![
                GroupedResultColumn::GroupKey(ResultColumn::Iri(child)),
                GroupedResultColumn::GroupKey(property),
                GroupedResultColumn::Aggregate(ResultAggregate::CountRows),
                GroupedResultColumn::Aggregate(ResultAggregate::Avg(property)),
                GroupedResultColumn::Aggregate(ResultAggregate::Min(property)),
            ],
            rows: vec![
                vec![
                    GroupedResultValue::Iri(second),
                    GroupedResultValue::Literal(literal),
                    GroupedResultValue::Int(10),
                    GroupedResultValue::Float(2.5),
                    GroupedResultValue::Missing,
                ],
                vec![
                    GroupedResultValue::Iri(first),
                    GroupedResultValue::Missing,
                    GroupedResultValue::Int(2),
                    GroupedResultValue::Float(-1.25),
                    GroupedResultValue::Missing,
                ],
            ],
        });
        let export = |view: &VisualQueryView, grouped| {
            let mut writer = csv::Writer::from_writer(Vec::new());
            view.export_displayed_csv(&mut writer, &node_data, &context, grouped)
                .unwrap();
            writer.into_inner().unwrap()
        };
        let grouped = export(&view, true);
        let mut reader = csv::Reader::from_reader(grouped.as_slice());
        assert_eq!(
            reader.headers().unwrap().iter().collect::<Vec<_>>(),
            [
                "ex:Type (table 2) - IRI",
                "ex:Type (table 1) - ex:name",
                "Count rows",
                "Average (ex:Type (table 1) - ex:name)",
                "Minimum (ex:Type (table 1) - ex:name)",
            ]
        );
        let rows: Vec<_> = reader.records().map(Result::unwrap).collect();
        assert_eq!(
            rows[0].iter().collect::<Vec<_>>(),
            ["ex:second", "red, \"green\"\nblue", "10", "2.5", ""]
        );
        assert_eq!(rows[1].iter().collect::<Vec<_>>(), ["ex:first", "", "2", "-1.25", ""]);

        let joined = export(&view, false);
        let mut reader = csv::Reader::from_reader(joined.as_slice());
        assert_eq!(reader.headers().unwrap().iter().collect::<Vec<_>>(), ["IRI", "ex:name"]);
        assert_eq!(
            reader.records().next().unwrap().unwrap().iter().collect::<Vec<_>>(),
            ["ex:first", ""]
        );

        view.query.grouped_result.as_mut().unwrap().rows.clear();
        let empty = export(&view, true);
        let mut reader = csv::Reader::from_reader(empty.as_slice());
        assert_eq!(reader.headers().unwrap().len(), 5);
        assert!(reader.records().next().is_none());
    }

    #[test]
    fn csv_export_uses_visible_columns_from_table_view() {
        let mut rdf_data = RdfData {
            node_data: NodeData::new(),
            prefix_manager: PrefixManager::new(),
        };
        RDFWrap::load_file(
            "../../sample-rdf-data/programming_languages.ttl",
            &mut rdf_data,
            &[],
            None,
        )
        .unwrap();
        let node_data = &mut rdf_data.node_data;
        let label = node_data.get_predicate_index("rdfs:label");
        let date = node_data.get_predicate_index("dbo:latestReleaseDate");
        let english = node_data.get_language_index("en");
        let instance = node_data.get_node_index("dbr:.QL").unwrap();
        let mut view = VisualQueryView::default();
        let id = view.allocate_table_id();
        view.query.root_table = Some(TableQuery {
            id,
            ..Default::default()
        });
        view.table_views.insert(
            id,
            TableQueryView {
                show_iri: true,
                visible_predicates: vec![
                    ColumnDesc {
                        predicate_index: label,
                        width: 100.0,
                        visible: true,
                    },
                    ColumnDesc {
                        predicate_index: date,
                        width: 100.0,
                        visible: false,
                    },
                ],
                ..Default::default()
            },
        );
        let context = LabelContext::new(english, IriDisplay::Prefixed, &rdf_data.prefix_manager);
        let mut empty_writer = csv::Writer::from_writer(Vec::new());
        view.export_csv(&mut empty_writer, node_data, &context).unwrap();
        let empty_data = empty_writer.into_inner().unwrap();
        let mut empty_reader = csv::Reader::from_reader(empty_data.as_slice());
        assert_eq!(
            empty_reader.headers().unwrap().iter().collect::<Vec<_>>(),
            vec!["IRI", "rdfs:label"]
        );
        assert!(empty_reader.records().next().is_none());

        view.query.instances.push(instance);
        let mut writer = csv::Writer::from_writer(Vec::new());
        view.export_csv(&mut writer, node_data, &context).unwrap();
        let data = writer.into_inner().unwrap();
        let mut reader = csv::Reader::from_reader(data.as_slice());
        assert_eq!(
            reader.headers().unwrap().iter().collect::<Vec<_>>(),
            vec!["IRI", "rdfs:label"]
        );
        assert_eq!(
            reader.records().next().unwrap().unwrap().iter().collect::<Vec<_>>(),
            vec!["dbr:.QL", ".QL"]
        );
    }
}
