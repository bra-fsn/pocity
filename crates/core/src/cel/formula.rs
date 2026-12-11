//! Compile and evaluate one expression.

use cel_interpreter::{Context, Program, Value};

use super::context::Ctx;
use super::fns;

/// Maximum accepted expression length, in Unicode scalar values.
const MAX_CHARS: usize = 2_000;

/// `cel-parser` names operators with punctuation: `-_`, `!_`, `_>_`, `@in`, `_?_:_`.
fn is_operator(name: &str) -> bool {
    name.starts_with('_')
        || name.starts_with('@')
        || name.chars().any(|ch| !ch.is_ascii_alphanumeric())
}

/// A compiled formula. Cheap to share; evaluation allocates the context.
#[derive(Debug)]
pub struct Formula {
    source: String,
    program: Program,
}

/// A formula failed to compile or evaluate.
#[derive(Debug, thiserror::Error)]
pub enum CelError {
    /// The source is longer than 2,000 characters.
    #[error("expression is longer than {MAX_CHARS} characters")]
    TooLong,
    /// The source is not a CEL expression.
    #[error("expression failed to parse: {0}")]
    Parse(String),
    /// The expression names a variable outside its documented set.
    #[error("unknown variable {0}")]
    UnknownVariable(String),
    /// The expression calls a function that is not registered.
    #[error("unknown function {0}")]
    UnknownFunction(String),
    /// Evaluation failed.
    #[error("expression failed: {0}")]
    Eval(String),
    /// A numeric result was NaN or infinite.
    #[error("non-finite result")]
    NonFinite,
    /// `eval_f64` saw a non-number, or `eval_bool` saw a non-bool.
    #[error("unexpected result type {0}")]
    Type(String),
}

impl Formula {
    /// Compiles `src`, rejecting identifiers that are not in `vars`.
    ///
    /// `vars` is the set of top-level names. Field access (`plot.area_m2`)
    /// counts as a use of `plot` only. CEL operators are allowed. The custom
    /// functions from the config contract are registered at evaluation time.
    ///
    /// # Errors
    ///
    /// [`CelError`] when the expression is too long, does not parse, or
    /// names an unknown variable or function.
    pub fn compile(src: &str, vars: &[&str]) -> Result<Self, CelError> {
        if src.chars().count() > MAX_CHARS {
            return Err(CelError::TooLong);
        }
        let program = Program::compile(src).map_err(|err| CelError::Parse(err.to_string()))?;
        let refs = program.references();
        for name in refs.variables() {
            if !vars.contains(&name) {
                return Err(CelError::UnknownVariable(name.to_owned()));
            }
        }
        for name in refs.functions() {
            if is_operator(name) || fns::ALLOWED.contains(&name) {
                continue;
            }
            return Err(CelError::UnknownFunction(name.to_owned()));
        }
        Ok(Self {
            source: src.to_owned(),
            program,
        })
    }

    /// The source text.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Evaluates to a finite double.
    ///
    /// Integers are widened when they are exactly representable.
    ///
    /// # Errors
    ///
    /// [`CelError::Eval`], [`CelError::NonFinite`], or [`CelError::Type`].
    pub fn eval_f64(&self, ctx: &Ctx) -> Result<f64, CelError> {
        match self.eval(ctx)? {
            Value::Float(value) if value.is_finite() => Ok(value),
            Value::Float(_) => Err(CelError::NonFinite),
            Value::Int(value) => i64_to_f64(value),
            Value::UInt(value) => u64_to_f64(value),
            other => Err(CelError::Type(other.type_of().to_string())),
        }
    }

    /// Evaluates to a bool.
    ///
    /// # Errors
    ///
    /// [`CelError::Eval`] or [`CelError::Type`].
    pub fn eval_bool(&self, ctx: &Ctx) -> Result<bool, CelError> {
        match self.eval(ctx)? {
            Value::Bool(value) => Ok(value),
            other => Err(CelError::Type(other.type_of().to_string())),
        }
    }

    fn eval(&self, ctx: &Ctx) -> Result<Value, CelError> {
        let mut cel = Context::default();
        fns::register(&mut cel);
        ctx.apply(&mut cel);
        self.program
            .execute(&cel)
            .map_err(|err| CelError::Eval(err.to_string()))
    }
}

fn i64_to_f64(value: i64) -> Result<f64, CelError> {
    if let Ok(small) = i32::try_from(value) {
        return Ok(f64::from(small));
    }
    if !(-9_007_199_254_740_992..=9_007_199_254_740_992).contains(&value) {
        return Err(CelError::NonFinite);
    }
    #[allow(clippy::cast_precision_loss)]
    Ok(value as f64)
}

fn u64_to_f64(value: u64) -> Result<f64, CelError> {
    if let Ok(small) = u32::try_from(value) {
        return Ok(f64::from(small));
    }
    if value > 9_007_199_254_740_992 {
        return Err(CelError::NonFinite);
    }
    #[allow(clippy::cast_precision_loss)]
    Ok(value as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn num(expr: &str, ctx: &Ctx) -> f64 {
        Formula::compile(expr, &["plot", "avatar", "x", "y"])
            .expect("compile")
            .eval_f64(ctx)
            .expect("eval")
    }

    #[test]
    fn custom_functions() {
        let ctx = Ctx::new();
        assert_eq!(num("min(3.0, 1.0)", &ctx), 1.0);
        assert_eq!(num("max(2.0, 5.0)", &ctx), 5.0);
        assert_eq!(num("clamp(5.0, 0.0, 1.0)", &ctx), 1.0);
        assert_eq!(num("floor(1.9)", &ctx), 1.0);
        assert_eq!(num("abs(-2.0)", &ctx), 2.0);
        assert_eq!(num("sqrt(9.0)", &ctx), 3.0);
        assert_eq!(num("pow(2.0, 3.0)", &ctx), 8.0);
        assert_eq!(num("ln(1.0)", &ctx), 0.0);
        assert_eq!(num("exp(0.0)", &ctx), 1.0);
        assert_eq!(num("(1.0 < 2.0) ? 3.0 : 4.0", &ctx), 3.0);
    }

    #[test]
    fn rejects_unknown_variables_and_non_finite_results() {
        let err = Formula::compile("nope + 1.0", &["plot"]).expect_err("unknown");
        assert!(matches!(err, CelError::UnknownVariable(_)));
        let formula = Formula::compile("exp(1000.0)", &[]).expect("compiles");
        let err = formula.eval_f64(&Ctx::new()).expect_err("overflow");
        assert!(matches!(err, CelError::NonFinite | CelError::Eval(_)));
        let long = format!("1.0{}", "+ 1.0".repeat(400));
        assert!(matches!(
            Formula::compile(&long, &[]),
            Err(CelError::TooLong)
        ));
    }

    #[test]
    fn nested_fields_and_bools() {
        let ctx = Ctx::new().obj("avatar", |avatar| {
            avatar.obj("needs", |needs| {
                needs.num("food", 10.0).num("rest", 80.0).num("fun", 80.0)
            })
        });
        let hungry = Formula::compile("avatar.needs.food < 25.0", &["avatar"]).expect("compile");
        assert!(hungry.eval_bool(&ctx).expect("bool"));
        let grumpy = Formula::compile(
            "(avatar.needs.food < 40.0 ? 1.0 : 0.0) + (avatar.needs.rest < 40.0 ? 1.0 : 0.0) >= 2.0",
            &["avatar"],
        )
        .expect("grumpy");
        assert!(!grumpy.eval_bool(&ctx).expect("bool"));
    }
}
