//! Display names and business name parts from the config bundle.

use std::collections::BTreeMap;

use serde_json::{Value, json};
use terra_core::config::{Bundle, NamesConfig};
use uuid::Uuid;

/// Builds a display name from `names.display.pattern` in `locale`, or `en`.
///
/// # Errors
///
/// Returns `names` when a pattern class has no words.
pub fn display_name(bundle: &Bundle, locale: &str) -> Result<String, &'static str> {
    let words = locale_words(&bundle.names, locale).ok_or("names")?;
    let mut parts = Vec::new();
    let seed = mix(uuid::Uuid::now_v7().as_u128());
    for (index, class) in bundle.names.display.pattern.iter().enumerate() {
        let shift = u32::try_from(index).unwrap_or(0).saturating_mul(17);
        let word = pick(words, class, seed.rotate_left(shift))?;
        parts.push(word.to_owned());
    }
    if parts.is_empty() {
        return Err("names");
    }
    Ok(parts.join(" "))
}

/// `name_parts` for a business, keeping `category` as that business's category id.
///
/// # Errors
///
/// Returns `names` when the category or a pattern class is missing.
pub fn business_parts(
    bundle: &Bundle,
    locale: &str,
    category: &str,
) -> Result<Value, &'static str> {
    let words = locale_words(&bundle.names, locale).ok_or("names")?;
    let category_words = words.get("category").ok_or("names")?;
    if !category_words.contains_key(category) {
        return Err("category");
    }
    let width = u128::try_from(category.len()).unwrap_or(0);
    let seed = mix(Uuid::now_v7().as_u128() ^ mix(width));
    let mut object = serde_json::Map::new();
    for (index, class) in bundle.names.business.pattern.iter().enumerate() {
        let shift = u32::try_from(index).unwrap_or(0).saturating_mul(13);
        let id = if class == "category" {
            category
        } else {
            pick(words, class, seed.rotate_left(shift))?
        };
        object.insert(class.clone(), json!(id));
    }
    Ok(Value::Object(object))
}

fn locale_words<'a>(
    names: &'a NamesConfig,
    locale: &str,
) -> Option<&'a BTreeMap<String, BTreeMap<String, String>>> {
    names.words.get(locale).or_else(|| names.words.get("en"))
}

fn pick<'a>(
    words: &'a BTreeMap<String, BTreeMap<String, String>>,
    class: &str,
    seed: u128,
) -> Result<&'a str, &'static str> {
    let class_words = words.get(class).ok_or("names")?;
    if class_words.is_empty() {
        return Err("names");
    }
    let len = u128::try_from(class_words.len()).unwrap_or(1).max(1);
    let index = usize::try_from(seed % len).unwrap_or(0);
    class_words
        .keys()
        .nth(index)
        .map(String::as_str)
        .ok_or("names")
}

fn mix(mut value: u128) -> u128 {
    value = value.wrapping_mul(0x9E37_79B9_7F4A_7C15_9E37_79B9_7F4A_7C15);
    value ^= value >> 64;
    value
}
