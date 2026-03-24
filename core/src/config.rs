use serde::{Deserialize, Serialize};
use std::path::{Component, Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AnalysisPathKind {
    Source,
    Test,
    Generated,
    Vendor,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct AnalysisConfig {
    #[serde(default)]
    pub include_roots: Vec<String>,
    #[serde(default)]
    pub exclude_roots: Vec<String>,
    #[serde(default)]
    pub source_roots: Vec<String>,
    #[serde(default)]
    pub test_roots: Vec<String>,
    #[serde(default)]
    pub generated_roots: Vec<String>,
    #[serde(default)]
    pub vendor_roots: Vec<String>,
    #[serde(default)]
    pub max_file_size_bytes: Option<u64>,
}

impl AnalysisConfig {
    pub fn includes_path(&self, path: &str) -> bool {
        let normalized = normalize_relative_path(path);
        if normalized.is_empty() {
            return false;
        }

        if self
            .exclude_roots
            .iter()
            .any(|root| matches_root(&normalized, root))
        {
            return false;
        }

        if self.include_roots.is_empty() {
            return true;
        }

        self.include_roots
            .iter()
            .any(|root| matches_root(&normalized, root))
    }

    pub fn allows_file_size(&self, size_bytes: u64) -> bool {
        self.max_file_size_bytes
            .map(|max| size_bytes <= max)
            .unwrap_or(true)
    }

    pub fn classify_path(&self, path: &str) -> AnalysisPathKind {
        let normalized = normalize_relative_path(path);

        if self
            .vendor_roots
            .iter()
            .any(|root| matches_root(&normalized, root))
        {
            return AnalysisPathKind::Vendor;
        }

        if self
            .generated_roots
            .iter()
            .any(|root| matches_root(&normalized, root))
        {
            return AnalysisPathKind::Generated;
        }

        if self
            .test_roots
            .iter()
            .any(|root| matches_root(&normalized, root))
        {
            return AnalysisPathKind::Test;
        }

        if self
            .source_roots
            .iter()
            .any(|root| matches_root(&normalized, root))
        {
            return AnalysisPathKind::Source;
        }

        AnalysisPathKind::Other
    }

    pub fn is_source_path(&self, path: &str) -> bool {
        self.classify_path(path) == AnalysisPathKind::Source
    }

    pub fn is_test_path(&self, path: &str) -> bool {
        self.classify_path(path) == AnalysisPathKind::Test
    }

    pub fn is_generated_path(&self, path: &str) -> bool {
        self.classify_path(path) == AnalysisPathKind::Generated
    }

    pub fn is_vendor_path(&self, path: &str) -> bool {
        self.classify_path(path) == AnalysisPathKind::Vendor
    }

    pub fn has_active_filters(&self) -> bool {
        !self.include_roots.is_empty()
            || !self.exclude_roots.is_empty()
            || self.max_file_size_bytes.is_some()
    }
}

pub fn normalize_relative_path(path: &str) -> String {
    let normalized: Vec<String> = Path::new(path)
        .components()
        .filter_map(|c| match c {
            Component::Normal(seg) => Some(seg.to_string_lossy().to_string()),
            _ => None,
        })
        .collect();

    normalized.join("/")
}

fn matches_root(path: &str, root: &str) -> bool {
    let normalized_root = normalize_relative_path(root);
    if normalized_root.is_empty() {
        return false;
    }

    path == normalized_root || path.starts_with(&(normalized_root + "/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn includes_path_respects_include_and_exclude_roots() {
        let config = AnalysisConfig {
            include_roots: vec!["src".to_string(), "tests".to_string()],
            exclude_roots: vec!["src/generated".to_string()],
            ..AnalysisConfig::default()
        };

        assert!(config.includes_path("src/app/main.py"));
        assert!(config.includes_path("tests/test_app.py"));
        assert!(!config.includes_path("docs/readme.md"));
        assert!(!config.includes_path("src/generated/schema.py"));
    }

    #[test]
    fn classify_path_prefers_vendor_then_generated_then_test_then_source() {
        let config = AnalysisConfig {
            source_roots: vec!["src".to_string()],
            test_roots: vec!["tests".to_string()],
            generated_roots: vec!["gen".to_string()],
            vendor_roots: vec!["vendor".to_string()],
            ..AnalysisConfig::default()
        };

        assert_eq!(
            config.classify_path("vendor/requests.py"),
            AnalysisPathKind::Vendor
        );
        assert_eq!(
            config.classify_path("gen/schema.py"),
            AnalysisPathKind::Generated
        );
        assert_eq!(
            config.classify_path("tests/test_app.py"),
            AnalysisPathKind::Test
        );
        assert_eq!(config.classify_path("src/app.py"), AnalysisPathKind::Source);
        assert_eq!(config.classify_path("README.md"), AnalysisPathKind::Other);
    }

    #[test]
    fn normalize_relative_path_strips_dot_slash_and_parent_components() {
        assert_eq!(normalize_relative_path("./src/app.py"), "src/app.py");
        assert_eq!(
            normalize_relative_path("../repo/src/app.py"),
            "repo/src/app.py"
        );
    }

    #[test]
    fn allows_file_size_respects_optional_limit() {
        let config = AnalysisConfig {
            max_file_size_bytes: Some(100),
            ..AnalysisConfig::default()
        };

        assert!(config.allows_file_size(100));
        assert!(!config.allows_file_size(101));
    }

    #[test]
    fn path_kind_helpers_delegate_to_classification() {
        let config = AnalysisConfig {
            source_roots: vec!["src".to_string()],
            test_roots: vec!["tests".to_string()],
            generated_roots: vec!["gen".to_string()],
            vendor_roots: vec!["vendor".to_string()],
            ..AnalysisConfig::default()
        };

        assert!(config.is_source_path("src/app.py"));
        assert!(config.is_test_path("tests/test_app.py"));
        assert!(config.is_generated_path("gen/schema.py"));
        assert!(config.is_vendor_path("vendor/lib.py"));
    }

    #[test]
    fn has_active_filters_detects_include_exclude_and_size_limits() {
        assert!(!AnalysisConfig::default().has_active_filters());

        assert!(
            AnalysisConfig {
                include_roots: vec!["src".to_string()],
                ..AnalysisConfig::default()
            }
            .has_active_filters()
        );

        assert!(
            AnalysisConfig {
                exclude_roots: vec!["vendor".to_string()],
                ..AnalysisConfig::default()
            }
            .has_active_filters()
        );

        assert!(
            AnalysisConfig {
                max_file_size_bytes: Some(100),
                ..AnalysisConfig::default()
            }
            .has_active_filters()
        );
    }
}
