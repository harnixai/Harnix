//! What a model call, a turn or a task used, as Harnix keeps it: four counts of tokens.

use serde::{Deserialize, Serialize};

/// Four counts of tokens. The wire names are the engine's (`input_tokens` and so on), so a record
/// reads the same to a client that knew the engine's usage object; the four do not overlap, and
/// what the engine says beyond them stays in the record's `usage_raw`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "UsageTokens"))]
pub struct Tokens {
    #[serde(default, rename = "input_tokens")]
    pub input: u64,
    #[serde(default, rename = "output_tokens")]
    pub output: u64,
    #[serde(default, rename = "cache_read_input_tokens")]
    pub cache_read: u64,
    #[serde(default, rename = "cache_creation_input_tokens")]
    pub cache_write: u64,
}

impl Tokens {
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    pub fn add(&mut self, other: &Tokens) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }

    /// What is left of `self` once `other` is taken out, never below 0.
    pub fn less(&self, other: &Tokens) -> Tokens {
        Tokens {
            input: self.input.saturating_sub(other.input),
            output: self.output.saturating_sub(other.output),
            cache_read: self.cache_read.saturating_sub(other.cache_read),
            cache_write: self.cache_write.saturating_sub(other.cache_write),
        }
    }

    pub fn is_zero(&self) -> bool {
        self.total() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_wire_names_are_the_engines() {
        let t: Tokens = serde_json::from_value(json!({"input_tokens": 1, "output_tokens": 2, "cache_read_input_tokens": 3})).unwrap();
        assert_eq!(t, Tokens { input: 1, output: 2, cache_read: 3, cache_write: 0 });
        assert_eq!(
            serde_json::to_value(t).unwrap(),
            json!({"input_tokens": 1, "output_tokens": 2, "cache_read_input_tokens": 3, "cache_creation_input_tokens": 0})
        );
    }
}
