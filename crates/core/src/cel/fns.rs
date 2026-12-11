//! Custom functions registered for every formula.
//!
//! `min(a, b)`, `max(a, b)`, `clamp(x, lo, hi)`, `exp`, `ln`, `pow`,
//! `sqrt`, `abs`, and `floor`. Numeric arguments are coerced to doubles.
//! A non-finite result is an error.

use cel_interpreter::extractors::Arguments;
use cel_interpreter::{ExecutionError, Value};

/// Names a formula may call, besides CEL operators (those start with `_`).
pub(crate) const ALLOWED: &[&str] = &[
    "min", "max", "clamp", "exp", "ln", "pow", "sqrt", "abs", "floor",
];

pub(crate) fn register(ctx: &mut cel_interpreter::Context<'_>) {
    ctx.add_function("min", min_fn);
    ctx.add_function("max", max_fn);
    ctx.add_function("clamp", clamp_fn);
    ctx.add_function("exp", exp_fn);
    ctx.add_function("ln", ln_fn);
    ctx.add_function("pow", pow_fn);
    ctx.add_function("sqrt", sqrt_fn);
    ctx.add_function("abs", abs_fn);
    ctx.add_function("floor", floor_fn);
}

fn min_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let (left, right) = pair("min", &args)?;
    Ok(Value::Float(left.min(right)))
}

fn max_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let (left, right) = pair("max", &args)?;
    Ok(Value::Float(left.max(right)))
}

fn clamp_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    if args.len() != 3 {
        return Err(ExecutionError::invalid_argument_count(3, args.len()));
    }
    let value = number("clamp", &args[0])?;
    let lo = number("clamp", &args[1])?;
    let hi = number("clamp", &args[2])?;
    if lo > hi {
        return Err(ExecutionError::function_error(
            "clamp",
            "lower bound above upper bound",
        ));
    }
    Ok(Value::Float(value.clamp(lo, hi)))
}

fn exp_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let value = one("exp", &args)?;
    finite("exp", value.exp())
}

fn ln_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let value = one("ln", &args)?;
    if value <= 0.0 {
        return Err(ExecutionError::function_error("ln", "non-positive input"));
    }
    finite("ln", value.ln())
}

fn pow_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let (base, exp) = pair("pow", &args)?;
    finite("pow", base.powf(exp))
}

fn sqrt_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let value = one("sqrt", &args)?;
    if value < 0.0 {
        return Err(ExecutionError::function_error("sqrt", "negative input"));
    }
    finite("sqrt", value.sqrt())
}

fn abs_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let value = one("abs", &args)?;
    Ok(Value::Float(value.abs()))
}

fn floor_fn(Arguments(args): Arguments) -> Result<Value, ExecutionError> {
    let value = one("floor", &args)?;
    Ok(Value::Float(value.floor()))
}

fn one(name: &str, args: &[Value]) -> Result<f64, ExecutionError> {
    if args.len() != 1 {
        return Err(ExecutionError::invalid_argument_count(1, args.len()));
    }
    number(name, &args[0])
}

fn pair(name: &str, args: &[Value]) -> Result<(f64, f64), ExecutionError> {
    if args.len() != 2 {
        return Err(ExecutionError::invalid_argument_count(2, args.len()));
    }
    Ok((number(name, &args[0])?, number(name, &args[1])?))
}

fn finite(name: &str, value: f64) -> Result<Value, ExecutionError> {
    if value.is_finite() {
        Ok(Value::Float(value))
    } else {
        Err(ExecutionError::function_error(name, "non-finite result"))
    }
}

fn number(name: &str, value: &Value) -> Result<f64, ExecutionError> {
    let number = match value {
        Value::Float(inner) => *inner,
        Value::Int(inner) => f64_from_i64(*inner)?,
        Value::UInt(inner) => f64_from_u64(*inner)?,
        other => {
            return Err(ExecutionError::function_error(
                name,
                format!("expected a number, got {}", other.type_of()),
            ));
        }
    };
    if number.is_finite() {
        Ok(number)
    } else {
        Err(ExecutionError::function_error(name, "non-finite input"))
    }
}

fn f64_from_i64(value: i64) -> Result<f64, ExecutionError> {
    if let Ok(small) = i32::try_from(value) {
        return Ok(f64::from(small));
    }
    if !(-9_007_199_254_740_992..=9_007_199_254_740_992).contains(&value) {
        return Err(ExecutionError::function_error("number", "out of range"));
    }
    #[allow(clippy::cast_precision_loss)]
    Ok(value as f64)
}

fn f64_from_u64(value: u64) -> Result<f64, ExecutionError> {
    if let Ok(small) = u32::try_from(value) {
        return Ok(f64::from(small));
    }
    if value > 9_007_199_254_740_992 {
        return Err(ExecutionError::function_error("number", "out of range"));
    }
    #[allow(clippy::cast_precision_loss)]
    Ok(value as f64)
}
