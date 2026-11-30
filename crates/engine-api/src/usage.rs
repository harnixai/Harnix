//! The engine's usage object, read into Harnix's [`Tokens`].

use harnix_contract::Tokens;
use serde_json::Value;

/// The four counts of an engine usage object: a count it does not say is 0, and a value that is
/// not an object (`null`, an absent usage) is `None`. The object itself is for the caller to keep
/// beside, as the record's `usage_raw`.
pub fn tokens_of(usage: &Value) -> Option<Tokens> {
    let usage = usage.as_object()?;
    let n = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    Some(Tokens {
        input: n("input_tokens"),
        output: n("output_tokens"),
        cache_read: n("cache_read_input_tokens"),
        cache_write: n("cache_creation_input_tokens"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn counts_are_read_by_the_engines_names_and_the_rest_is_zero() {
        let t = tokens_of(&json!({"input_tokens": 4, "cache_creation_input_tokens": 2, "other": 9})).unwrap();
        assert_eq!(t, Tokens { input: 4, output: 0, cache_read: 0, cache_write: 2 });
    }

    #[test]
    fn what_is_not_an_object_is_no_usage() {
        assert_eq!(tokens_of(&Value::Null), None);
        assert_eq!(tokens_of(&json!(3)), None);
        assert_eq!(tokens_of(&json!({})), Some(Tokens::default()));
    }
}
