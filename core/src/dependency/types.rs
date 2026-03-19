#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawImport {
    pub path: String,
    pub kind: ImportKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportKind {
    Use,
    Import,
    FromImport,
}
