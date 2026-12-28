use crate::IriIndex;

#[derive(Default)]
pub struct VisualQueryUIState {
    pub selected_type_iri: Option<IriIndex>,
    pub grouping_open: bool,
    pub show_grouped_results: bool,
    pub grouping_error: Option<String>,
    pub grouped_scroll_pos: f32,
    pub grouped_scroll_drag: Option<f32>,
    pub grouped_column_widths: Vec<f32>,
    pub grouped_column_resize: Option<(usize, f32)>,
    pub grouped_column_menu: Option<(egui::Pos2, usize)>,
}

impl VisualQueryUIState {
    pub fn clean(&mut self) {
        self.selected_type_iri = None;
        self.grouping_open = false;
        self.show_grouped_results = false;
        self.grouping_error = None;
        self.grouped_scroll_pos = 0.0;
        self.grouped_scroll_drag = None;
        self.grouped_column_widths.clear();
        self.grouped_column_resize = None;
        self.grouped_column_menu = None;
    }
}
