//! JSON Schema checks used by `configctl validate`.

use std::fs;
use std::path::Path;

use super::BUNDLE_FILES;
use super::error::ConfigError;

/// Validates each YAML file in `dir` against `dir/schema/<stem>.schema.json`.
///
/// # Errors
///
/// [`ConfigError`] when a schema or document is missing, or a document fails
/// its schema. Up to eight errors per file are reported.
pub fn check_dir(dir: &Path) -> Result<(), ConfigError> {
    let mut problems = Vec::new();
    for stem in BUNDLE_FILES {
        let schema_path = dir.join("schema").join(format!("{stem}.schema.json"));
        let yaml_path = dir.join(format!("{stem}.yaml"));
        if let Err(detail) = check_one(&schema_path, &yaml_path) {
            problems.push(format!("{stem}: {detail}"));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(ConfigError::Schema {
            file: String::from("bundle"),
            detail: problems.join("; "),
        })
    }
}

fn check_one(schema_path: &Path, yaml_path: &Path) -> Result<(), String> {
    let schema_text = fs::read_to_string(schema_path)
        .map_err(|err| format!("reading {}: {err}", schema_path.display()))?;
    let schema: serde_json::Value = serde_json::from_str(&schema_text)
        .map_err(|err| format!("parsing {}: {err}", schema_path.display()))?;
    let yaml_text = fs::read_to_string(yaml_path)
        .map_err(|err| format!("reading {}: {err}", yaml_path.display()))?;
    let yaml_value: serde_yaml::Value = serde_yaml::from_str(&yaml_text)
        .map_err(|err| format!("parsing {}: {err}", yaml_path.display()))?;
    let instance = serde_json::to_value(&yaml_value)
        .map_err(|err| format!("converting {} to json: {err}", yaml_path.display()))?;
    let validator = jsonschema::validator_for(&schema)
        .map_err(|err| format!("compiling {}: {err}", schema_path.display()))?;
    let mut errors = Vec::new();
    for error in validator.iter_errors(&instance) {
        errors.push(error.to_string());
        if errors.len() == 8 {
            break;
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(", "))
    }
}
