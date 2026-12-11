//! `names.yaml`.
//!
//! `words` is locale, then word class (`adj`, `noun`, `category`, …), then
//! stable id, then the display string. Pattern parts must name a class that
//! exists in every locale.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Display-name and business-name builder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamesConfig {
    /// Informational file version.
    pub version: u32,
    /// Parts of a player display name.
    pub display: NamePattern,
    /// Parts of a business name.
    pub business: NamePattern,
    /// Locale to class to id to display text.
    pub words: BTreeMap<String, BTreeMap<String, BTreeMap<String, String>>>,
}

/// An ordered list of word classes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NamePattern {
    /// Class names, for example `adj`, `noun`, `category`.
    pub pattern: Vec<String>,
}
