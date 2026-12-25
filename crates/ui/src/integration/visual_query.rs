use std::io;

use crate::{
    IriIndex,
    domain::{
        LabelContext, NodeData,
        visual_query::{AggregatedValue, AggregationType, VisualQueryView},
    },
};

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
            visual_query::{TableQuery, TableQueryView},
        },
        integration::rdfwrap::RDFWrap,
    };
    use rdf_core::IriDisplay;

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
