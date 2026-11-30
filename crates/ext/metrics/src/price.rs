//! What a model costs, as a person gave it: a price per million tokens by model, kept beside the
//! ledger and applied when the figures are read, so a row never holds a cost and a changed price
//! reprices the whole window. No price list is built in: a model with no price here has no cost.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use harnix_ext::Tokens;

/// The currency a price names none of is in.
pub const DEFAULT_CURRENCY: &str = "USD";

/// A model's price per million tokens, in `currency`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(rename = "LedgerPrice"))]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    /// `USD` when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub currency: Option<String>,
}

impl Price {
    pub fn currency(&self) -> &str {
        self.currency.as_deref().filter(|c| !c.is_empty()).unwrap_or(DEFAULT_CURRENCY)
    }

    /// What `tokens` cost at this price, in its currency.
    pub fn cost(&self, tokens: &Tokens) -> f64 {
        (tokens.input as f64 * self.input
            + tokens.output as f64 * self.output
            + tokens.cache_read as f64 * self.cache_read
            + tokens.cache_write as f64 * self.cache_write)
            / 1_000_000.0
    }

    /// Whether this is a price a person may give: no number negative or beyond reckoning, a
    /// currency that is a short code.
    pub fn checked(&self) -> Result<(), String> {
        for (name, n) in [("input", self.input), ("output", self.output), ("cache_read", self.cache_read), ("cache_write", self.cache_write)] {
            if !n.is_finite() || n < 0.0 || n > 1e9 {
                return Err(format!("`{name}` is a price per million tokens, 0 or more"));
            }
        }
        if let Some(c) = &self.currency {
            if c.is_empty() || c.len() > 8 || !c.chars().all(|ch| ch.is_ascii_alphanumeric()) {
                return Err("`currency` is a short code such as USD or CNY".into());
            }
        }
        Ok(())
    }
}

/// Prices by `<provider>/<model>` or by `<model>`; the first is looked for first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Prices(pub BTreeMap<String, Price>);

impl Prices {
    pub fn for_model(&self, provider: Option<&str>, model: Option<&str>) -> Option<&Price> {
        let model = model?;
        provider.and_then(|p| self.0.get(&format!("{p}/{model}"))).or_else(|| self.0.get(model))
    }

    pub fn checked(&self) -> Result<(), String> {
        for (key, price) in &self.0 {
            if key.trim().is_empty() || key.len() > 200 {
                return Err("a price is for `<model>` or `<provider>/<model>`".into());
            }
            price.checked().map_err(|e| format!("prices[{key}]: {e}"))?;
        }
        Ok(())
    }
}

/// What a set of tokens cost by currency, and how many of them no price covered.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Spend {
    pub amounts: BTreeMap<String, f64>,
    pub unpriced: u64,
}

impl Spend {
    pub fn add(&mut self, other: &Spend) {
        for (currency, amount) in &other.amounts {
            *self.amounts.entry(currency.clone()).or_default() += amount;
        }
        self.unpriced += other.unpriced;
    }

    /// The cost of `tokens` of a model, or all of them unpriced.
    pub fn of(prices: &Prices, provider: Option<&str>, model: Option<&str>, tokens: &Tokens) -> Spend {
        let mut spend = Spend::default();
        match prices.for_model(provider, model) {
            Some(price) => {
                spend.amounts.insert(price.currency().to_string(), price.cost(tokens));
            }
            None => spend.unpriced = tokens.total(),
        }
        spend
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tokens() -> Tokens {
        Tokens { input: 2_000_000, output: 500_000, cache_read: 1_000_000, cache_write: 100_000 }
    }

    #[test]
    fn a_price_is_per_million_tokens_in_its_currency() {
        let price = Price { input: 3.0, output: 15.0, cache_read: 0.3, cache_write: 3.75, currency: None };
        assert!((price.cost(&tokens()) - (6.0 + 7.5 + 0.3 + 0.375)).abs() < 1e-9);
        assert_eq!(price.currency(), "USD");
        assert_eq!(Price { currency: Some("CNY".into()), ..price }.currency(), "CNY");
    }

    #[test]
    fn the_providers_price_wins_over_the_models() {
        let prices: Prices = serde_json::from_value(serde_json::json!({
            "m": {"input": 1.0}, "deepseek/m": {"input": 2.0, "currency": "CNY"}
        }))
        .unwrap();
        assert_eq!(prices.for_model(Some("deepseek"), Some("m")).unwrap().input, 2.0);
        assert_eq!(prices.for_model(Some("anthropic"), Some("m")).unwrap().input, 1.0);
        assert!(prices.for_model(Some("anthropic"), Some("other")).is_none());
        assert!(prices.for_model(Some("anthropic"), None).is_none());
    }

    #[test]
    fn what_no_price_covers_is_counted_apart() {
        let prices = Prices(BTreeMap::from([("m".to_string(), Price { input: 1.0, ..Price::default() })]));
        let mut spend = Spend::of(&prices, None, Some("m"), &Tokens { input: 1_000_000, ..Tokens::default() });
        assert_eq!(spend.amounts["USD"], 1.0);
        spend.add(&Spend::of(&prices, None, Some("x"), &Tokens { output: 7, ..Tokens::default() }));
        assert_eq!((spend.amounts["USD"], spend.unpriced), (1.0, 7));
    }

    #[test]
    fn a_price_a_person_gives_is_checked() {
        assert!(Price { input: -1.0, ..Price::default() }.checked().is_err());
        assert!(Price { input: f64::NAN, ..Price::default() }.checked().is_err());
        assert!(Price { currency: Some("US D".into()), ..Price::default() }.checked().is_err());
        assert!(serde_json::from_value::<Price>(serde_json::json!({"input": 1, "cost": 2})).is_err());
        assert!(Prices(BTreeMap::from([(" ".to_string(), Price::default())])).checked().is_err());
    }
}
