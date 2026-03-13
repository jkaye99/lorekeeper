use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use std::path::Path;

use lorekeeper_core::skeletonizer::Skeletonizer;

#[pyfunction]
#[pyo3(signature = (path, content))]
fn skeletonize(path: &str, content: &str) -> PyResult<String> {
    let file_path = Path::new(path);

    Skeletonizer::skeletonize(file_path, content)
        .map_err(|e| PyValueError::new_err(format!("Failed to skeletonize file: {}", e)))
}

#[pymodule]
fn lorekeeper(_py: Python, m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(skeletonize, m)?)?;
    Ok(())
}
