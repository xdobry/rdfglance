use crate::IriIndex;

#[derive(Default)]
pub struct VisualQueryUIState {
    pub selected_type_iri: Option<IriIndex>,
}


impl VisualQueryUIState {
    pub fn clean(&mut self) {
        self.selected_type_iri = None;
    }
}
