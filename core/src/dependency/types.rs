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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportResolutionStatus {
    Resolved,
    Unresolved,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedImport {
    pub raw_path: String,
    pub kind: ImportKind,
    pub resolved_path: Option<String>,
    pub status: ImportResolutionStatus,
}
