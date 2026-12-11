//! Builder for the values a formula may read.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use cel_interpreter::Value;

/// A CEL value tree. Numbers are doubles, which is what formulas see.
#[derive(Debug, Clone, PartialEq)]
pub enum CelTree {
    /// A finite double.
    Num(f64),
    /// A boolean.
    Bool(bool),
    /// A string.
    Str(String),
    /// A nested object.
    Map(ValueMap),
    /// A list.
    List(Vec<CelTree>),
}

/// Field map used by [`Ctx`] and by [`crate::reality::RealitySnapshot::cel_map`].
pub type ValueMap = BTreeMap<String, CelTree>;

/// Variables bound for one evaluation.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Ctx {
    vars: ValueMap,
}

impl Ctx {
    /// An empty context.
    #[must_use]
    pub fn new() -> Self {
        Self {
            vars: ValueMap::new(),
        }
    }

    /// Binds a double.
    #[must_use]
    pub fn num(mut self, name: &str, value: f64) -> Self {
        self.vars.insert(name.to_owned(), CelTree::Num(value));
        self
    }

    /// Binds a bool.
    #[must_use]
    pub fn bool(mut self, name: &str, value: bool) -> Self {
        self.vars.insert(name.to_owned(), CelTree::Bool(value));
        self
    }

    /// Binds a string.
    #[must_use]
    pub fn str(mut self, name: &str, value: impl Into<String>) -> Self {
        self.vars
            .insert(name.to_owned(), CelTree::Str(value.into()));
        self
    }

    /// Binds an object built by `fill`.
    #[must_use]
    pub fn obj(mut self, name: &str, fill: impl FnOnce(Obj) -> Obj) -> Self {
        let child = fill(Obj::new());
        self.vars
            .insert(name.to_owned(), CelTree::Map(child.fields));
        self
    }

    /// Binds a prebuilt object, such as [`crate::reality::RealitySnapshot::cel_map`].
    #[must_use]
    pub fn obj_map(mut self, name: &str, fields: ValueMap) -> Self {
        self.vars.insert(name.to_owned(), CelTree::Map(fields));
        self
    }

    pub(crate) fn apply(&self, ctx: &mut cel_interpreter::Context<'_>) {
        for (name, value) in &self.vars {
            ctx.add_variable_from_value(name.clone(), to_value(value));
        }
    }
}

/// One object being built for [`Ctx::obj`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Obj {
    fields: ValueMap,
}

impl Obj {
    /// An empty object.
    #[must_use]
    pub fn new() -> Self {
        Self {
            fields: ValueMap::new(),
        }
    }

    /// Adds a double field.
    #[must_use]
    pub fn num(mut self, name: &str, value: f64) -> Self {
        self.fields.insert(name.to_owned(), CelTree::Num(value));
        self
    }

    /// Adds a bool field.
    #[must_use]
    pub fn bool(mut self, name: &str, value: bool) -> Self {
        self.fields.insert(name.to_owned(), CelTree::Bool(value));
        self
    }

    /// Adds a string field.
    #[must_use]
    pub fn str(mut self, name: &str, value: impl Into<String>) -> Self {
        self.fields
            .insert(name.to_owned(), CelTree::Str(value.into()));
        self
    }

    /// Adds a nested object.
    #[must_use]
    pub fn obj(mut self, name: &str, fill: impl FnOnce(Self) -> Self) -> Self {
        let child = fill(Self::new());
        self.fields
            .insert(name.to_owned(), CelTree::Map(child.fields));
        self
    }
}

pub(crate) fn to_value(tree: &CelTree) -> Value {
    match tree {
        CelTree::Num(value) => Value::Float(*value),
        CelTree::Bool(value) => Value::Bool(*value),
        CelTree::Str(value) => Value::String(Arc::new(value.clone())),
        CelTree::Map(map) => {
            let mut out = HashMap::with_capacity(map.len());
            for (key, value) in map {
                out.insert(key.clone(), to_value(value));
            }
            Value::from(out)
        }
        CelTree::List(items) => {
            let values = items.iter().map(to_value).collect::<Vec<_>>();
            Value::List(Arc::new(values))
        }
    }
}
