//! `ModelProvider` for Anthropic (`docs/factory/agents.md`): resolves the profile aliases to model ids, names the
//! endpoint sandboxes send model calls to, and prices usage for budgets.

use trailhead_factory::{Endpoint, ModelAlias, ModelId, ModelProvider, Usage, Usd};

/// The name profiles give this provider (`provider = "anthropic"`).
pub const NAME: &str = "anthropic";

/// How the factory's registry builds this provider from the model endpoint (`trailhead-plugins` lists it).
pub fn kind() -> trailhead_factory::ProviderKind {
    |endpoint| std::sync::Arc::new(Anthropic::new(endpoint))
}

/// Where model calls go without a connector.
pub const API_URL: &str = "https://api.anthropic.com";

/// Dollars per million tokens, in micro-dollars, so prices like $0.125 stay exact.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Price {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    /// Five-minute cache writes, 1.25× input.
    pub cache_write: u64,
    /// One-hour cache writes, 2× input.
    pub cache_write_1h: u64,
}

impl Price {
    pub fn of(&self, usage: &Usage) -> Usd {
        let per_million = u128::from(usage.input_tokens) * u128::from(self.input)
            + u128::from(usage.output_tokens) * u128::from(self.output)
            + u128::from(usage.cache_read_tokens) * u128::from(self.cache_read)
            + u128::from(usage.cache_write_tokens) * u128::from(self.cache_write)
            + u128::from(usage.cache_write_1h_tokens) * u128::from(self.cache_write_1h);
        // Rounded up: budgets should err towards stopping.
        Usd(u64::try_from(per_million.div_ceil(1_000_000)).unwrap_or(u64::MAX))
    }
}

/// First-party API prices as of 2026-12-22 (https://platform.claude.com/docs/en/about-claude/pricing). Haiku's rate is for prompts up
/// to 100K tokens; longer ones cost five times as much and are underpriced here.
pub const FABLE: Price = Price {
    input: 8_000_000,
    output: 40_000_000,
    cache_read: 200_000,
    cache_write: 10_000_000,
    cache_write_1h: 16_000_000,
};
pub const OPUS: Price = Price {
    input: 4_000_000,
    output: 20_000_000,
    cache_read: 200_000,
    cache_write: 5_000_000,
    cache_write_1h: 8_000_000,
};
pub const SONNET: Price = Price {
    input: 2_000_000,
    output: 10_000_000,
    cache_read: 200_000,
    cache_write: 2_500_000,
    cache_write_1h: 4_000_000,
};
pub const HAIKU: Price =
    Price { input: 100_000, output: 500_000, cache_read: 10_000, cache_write: 125_000, cache_write_1h: 200_000 };

pub struct Anthropic {
    endpoint: Endpoint,
}

impl Anthropic {
    /// `base_url` is a connector's gateway URL, or [`API_URL`].
    pub fn new(base_url: impl Into<String>) -> Anthropic {
        Anthropic { endpoint: Endpoint { base_url: base_url.into() } }
    }

    /// The price for a model id as Claude Code reports it. An id this table doesn't know is priced as Fable, the
    /// most expensive, so a budget stops early rather than late.
    pub fn price_for(model: &ModelId) -> Price {
        let id = model.0.as_str();
        if id.starts_with("claude-fable") {
            FABLE
        } else if id.starts_with("claude-haiku") {
            HAIKU
        } else if id.starts_with("claude-sonnet") {
            SONNET
        } else if id.starts_with("claude-opus") {
            OPUS
        } else {
            tracing::warn!(model = id, "no price for this model; pricing it as Fable");
            FABLE
        }
    }
}

impl ModelProvider for Anthropic {
    fn resolve(&self, alias: ModelAlias) -> ModelId {
        ModelId(
            match alias {
                ModelAlias::Fable => "claude-fable-5-2",
                ModelAlias::Opus => "claude-opus-5-5",
                ModelAlias::Sonnet => "claude-sonnet-5-5",
                ModelAlias::Haiku => "claude-haiku-5-5",
            }
            .into(),
        )
    }

    fn endpoint(&self) -> Endpoint {
        self.endpoint.clone()
    }

    fn price(&self, model: &ModelId, usage: &Usage) -> Usd {
        Anthropic::price_for(model).of(usage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(input: u64, output: u64, cache_read: u64, cache_write: u64) -> Usage {
        Usage {
            input_tokens: input,
            output_tokens: output,
            cache_read_tokens: cache_read,
            cache_write_tokens: cache_write,
            cache_write_1h_tokens: 0,
        }
    }

    #[test]
    fn prices_per_million_tokens() {
        let a = Anthropic::new(API_URL);
        let sonnet = a.resolve(ModelAlias::Sonnet);
        assert_eq!(sonnet.0, "claude-sonnet-5-5");
        assert_eq!(a.price(&sonnet, &usage(1_000_000, 0, 0, 0)), Usd::dollars(2.0));
        assert_eq!(a.price(&sonnet, &usage(0, 1_000_000, 0, 0)), Usd::dollars(10.0));
        let opus = a.resolve(ModelAlias::Opus);
        assert_eq!(a.price(&opus, &usage(10_000, 2_000, 50_000, 4_000)), Usd::dollars(0.04 + 0.04 + 0.01 + 0.02));
        let fable = a.resolve(ModelAlias::Fable);
        assert_eq!(fable.0, "claude-fable-5-2");
        assert_eq!(a.price(&fable, &usage(1_000_000, 1_000_000, 0, 0)), Usd::dollars(48.0));
        let haiku = a.resolve(ModelAlias::Haiku);
        assert_eq!(
            a.price(&haiku, &usage(1_000_000, 1_000_000, 1_000_000, 1_000_000)),
            Usd::dollars(0.1 + 0.5 + 0.01 + 0.125)
        );
    }

    /// A real session's totals and the `total_cost_usd` Claude Code gave for them (2.1.354).
    #[test]
    fn agrees_with_claude_code_on_a_session_that_wrote_both_caches() {
        let used = Usage { cache_write_1h_tokens: 26_309, ..usage(8, 978, 106_774, 43_597) };
        let cost = Anthropic::new(API_URL).price(&ModelId("claude-haiku-5-5".into()), &used);
        assert_eq!(cost, Usd(12_269), "$0.012268965, rounded up");
    }

    #[test]
    fn rounds_up_and_prices_unknown_models_as_the_most_expensive() {
        let a = Anthropic::new(API_URL);
        assert_eq!(
            a.price(&ModelId("claude-haiku-5-5".into()), &usage(1, 0, 0, 0)),
            Usd(1),
            "a tenth of a micro rounds up"
        );
        let unknown = ModelId("claude-something-new".into());
        assert_eq!(a.price(&unknown, &usage(1_000_000, 0, 0, 0)), Usd::dollars(8.0));
    }
}
