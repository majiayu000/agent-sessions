use crate::{AccountingPolicy, LineErrorKind, TokenCounts};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub enum UsageAdjustment {
    NegativeClamped { field: String, original: i64 },
    CacheTtlCapped { original: u64, total: u64 },
    UnreportedCounters,
    MissingCumulativeBaseline,
    CumulativeRegression,
    UncertainCumulativeBaseline,
}

pub(crate) fn counts(
    v: &Value,
    claude: bool,
    policy: AccountingPolicy,
) -> Result<(TokenCounts, Vec<UsageAdjustment>), LineErrorKind> {
    let statistics = policy == AccountingPolicy::UsageStatistics;
    let mut adjustments = Vec::new();
    if statistics && claude {
        for key in [
            "input_tokens",
            "output_tokens",
            "cache_creation_input_tokens",
            "cache_read_input_tokens",
        ] {
            if let Some(original) = v.get(key).and_then(Value::as_i64).filter(|n| *n < 0) {
                adjustments.push(UsageAdjustment::NegativeClamped {
                    field: key.into(),
                    original,
                });
            }
        }
        if let Some(original) = v
            .pointer("/cache_creation/ephemeral_1h_input_tokens")
            .and_then(Value::as_i64)
            .filter(|n| *n < 0)
        {
            adjustments.push(UsageAdjustment::NegativeClamped {
                field: "ephemeral_1h_input_tokens".into(),
                original,
            });
        }
        let total = v.get("cache_creation_input_tokens").and_then(|n| {
            n.as_u64()
                .or_else(|| n.as_i64().filter(|n| *n < 0).map(|_| 0))
        });
        let original = v
            .pointer("/cache_creation/ephemeral_1h_input_tokens")
            .and_then(Value::as_u64);
        if let (Some(total), Some(original)) = (total, original)
            && original > total
        {
            adjustments.push(UsageAdjustment::CacheTtlCapped { original, total });
        }
    }
    let counts = crate::tokens::parse_counts(v, claude, statistics)?;
    if counts.is_missing() {
        adjustments.push(UsageAdjustment::UnreportedCounters);
    }
    Ok((counts, adjustments))
}
