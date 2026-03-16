use std::collections::HashSet;

use crate::dependency::languages::{PythonAnalyzer, RustAnalyzer};
use crate::dependency::types::RawImport;

pub trait LanguageAnalyzer: Send + Sync {
    fn extensions(&self) -> &[&str];
    fn extract_imports(&self, content: &str) -> Vec<RawImport>;
    fn resolve_import(
        &self,
        import: &RawImport,
        importer_rel: &str,
        known_files: &HashSet<String>,
    ) -> Option<String>;
}

pub fn default_analyzers() -> Vec<Box<dyn LanguageAnalyzer>> {
    vec![Box::new(RustAnalyzer), Box::new(PythonAnalyzer)]
}
