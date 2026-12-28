pub mod graph_model;
pub mod ingest;
pub mod prefix_manager;
pub mod sorted_vec;
pub mod string_indexer;
pub mod value_types;

pub use graph_model::*;
pub use ingest::{IndexCache, add_triple};
pub use prefix_manager::PrefixManager;
pub use sorted_vec::SortedVec;
pub use string_indexer::{IndexSpan, StringCache, StringIndexer};
pub use value_types::ValueTypes;

pub type IriIndex = u32;
pub type LangIndex = u16;
pub type DataTypeIndex = u16;

pub fn contains_with_case(haystack: &str, needle: &str, case_sensitive: bool) -> bool {
    if case_sensitive {
        haystack.contains(needle)
    } else {
        needle.is_empty()
            || haystack
                .as_bytes()
                .windows(needle.len())
                .any(|window| window.eq_ignore_ascii_case(needle.as_bytes()))
    }
}

#[derive(serde::Deserialize, serde::Serialize, PartialEq, Copy, Clone)]
pub enum IriDisplay {
    Full,
    Prefixed,
    Label,
    LabelOrShorten,
    Shorten,
}

pub trait NodeStyleCatalog {
    fn label_index(&self, type_index: IriIndex) -> Option<IriIndex>;
    fn priority(&self, type_index: IriIndex) -> Option<u32>;
}

#[cfg(test)]
mod tests {
    use super::contains_with_case;

    #[test]
    fn case_matching_handles_empty_and_non_ascii_strings() {
        assert!(contains_with_case("Hello", "", false));
        assert!(contains_with_case("", "", false));
        assert!(contains_with_case("Hello", "EL", false));
        assert!(!contains_with_case("Hello", "EL", true));
        assert!(!contains_with_case("hi", "longer", false));
        assert!(contains_with_case("ÄBC", "Äbc", false));
        assert!(!contains_with_case("ÄBC", "äbc", false));
        assert!(!contains_with_case("Straße", "STRASSE", false));
    }
}
