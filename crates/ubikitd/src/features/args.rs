// SPDX-License-Identifier: GPL-3.0-or-later
//! Reading D-Bus action arguments; every error text is translated here.

use gettextrs::gettext;
use serde_json::Value;
use ubikit_core::feature::InvokeError;

use crate::i18n::fill;

pub fn invalid(name: &str) -> InvokeError {
    InvokeError::InvalidArgs(fill(&gettext("Missing or invalid argument: {}"), &[name]))
}

pub fn str_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, InvokeError> {
    args.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| invalid(name))
}

pub fn bool_arg(args: &Value, name: &str) -> Result<bool, InvokeError> {
    args.get(name)
        .and_then(Value::as_bool)
        .ok_or_else(|| invalid(name))
}

pub fn f64_arg(args: &Value, name: &str) -> Result<f64, InvokeError> {
    args.get(name)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .ok_or_else(|| invalid(name))
}

pub fn i64_arg(args: &Value, name: &str) -> Result<i64, InvokeError> {
    args.get(name)
        .and_then(Value::as_i64)
        .ok_or_else(|| invalid(name))
}

pub fn token_arg(args: &Value) -> Option<u64> {
    args.get("token").and_then(Value::as_u64)
}

pub fn not_connected() -> InvokeError {
    InvokeError::Failed(gettext("Not connected to the sound server"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn arguments_are_typed_and_named_in_errors() {
        let a = json!({"key": "x", "on": true, "v": 0.5, "d": -1, "bad": "NaN"});
        assert_eq!(str_arg(&a, "key"), Ok("x"));
        assert_eq!(bool_arg(&a, "on"), Ok(true));
        assert_eq!(f64_arg(&a, "v"), Ok(0.5));
        assert_eq!(i64_arg(&a, "d"), Ok(-1));
        assert_eq!(
            f64_arg(&a, "bad"),
            Err(InvokeError::InvalidArgs(
                "Missing or invalid argument: bad".into()
            ))
        );
        assert!(str_arg(&a, "on").is_err());
    }
}
