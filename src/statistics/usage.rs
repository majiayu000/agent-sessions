//! Typed token counters avoid allocating JSON maps on the hot usage path.
use super::{
    DecodeError,
    header::{self, Header},
};
use crate::parser::{Parsed, State};
use crate::{Event, LineErrorKind, ReadOptions, TokenCounts, UsageAdjustment};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::value::RawValue;
use std::borrow::Cow;

#[derive(Deserialize)]
struct Info<'a> {
    #[serde(default, deserialize_with = "header::optional_object")]
    total_token_usage: Option<Counters>,
    #[serde(default, deserialize_with = "header::optional_object")]
    last_token_usage: Option<Counters>,
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
    #[serde(borrow)]
    model_name: Option<Cow<'a, str>>,
    #[serde(default, borrow, deserialize_with = "header::optional_object")]
    metadata: Option<Metadata<'a>>,
}
#[derive(Deserialize)]
struct Metadata<'a> {
    #[serde(borrow)]
    model: Option<Cow<'a, str>>,
}
#[derive(Deserialize)]
struct CacheCreation {
    ephemeral_1h_input_tokens: Option<u64>,
}
#[derive(Deserialize)]
struct Counters {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cached_input_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_write_input_tokens: Option<u64>,
    reasoning_output_tokens: Option<u64>,
    total_tokens: Option<u64>,
    #[serde(default, deserialize_with = "header::optional_object")]
    cache_creation: Option<CacheCreation>,
}
impl Counters {
    fn counts(self) -> Result<(TokenCounts, Vec<UsageAdjustment>), DecodeError> {
        let counts = TokenCounts {
            input: self.input_tokens,
            output: self.output_tokens,
            cache_read: self.cached_input_tokens.or(self.cache_read_input_tokens),
            cache_write: self.cache_write_input_tokens,
            cache_write_1h: self
                .cache_creation
                .and_then(|c| c.ephemeral_1h_input_tokens),
            reasoning: self.reasoning_output_tokens,
            reported_total: self.total_tokens,
        };
        if matches!((counts.cache_write_1h,counts.cache_write),(Some(h),Some(w)) if h>w) {
            return Err(DecodeError::Fields(LineErrorKind::InvalidField(
                "cache_creation".into(),
            )));
        }
        let changes = if counts.is_missing() {
            vec![UsageAdjustment::UnreportedCounters]
        } else {
            Vec::new()
        };
        Ok((counts, changes))
    }
}
fn text<'a>(value: Option<&'a RawValue>, field: &str) -> Result<Option<Cow<'a, str>>, DecodeError> {
    match value {
        None => Ok(None),
        Some(v) if v.get() == "null" => Ok(None),
        v => header::string(v)
            .map(Some)
            .ok_or_else(|| DecodeError::Fields(LineErrorKind::InvalidField(field.into()))),
    }
}
pub(super) fn decode(
    h: &Header<'_>,
    state: &mut State,
    opts: &ReadOptions,
    at: Option<Timestamp>,
) -> Result<Option<Parsed>, DecodeError> {
    let Some(payload) = &h.payload else {
        return Err(DecodeError::Fields(LineErrorKind::MissingField("payload")));
    };
    let Some(raw) = payload.info.filter(|v| v.get() != "null") else {
        return Ok(None);
    };
    let header::Object(info) = serde_json::from_str::<header::Object<Info<'_>>>(raw.get())?;
    let timestamp = header::string(h.timestamp).ok_or(DecodeError::Fields(
        LineErrorKind::MissingField("timestamp"),
    ))?;
    let payload_model = text(payload.model, "/payload/model")?;
    for (value, field) in [
        (payload.id, "/payload/id"),
        (payload.cwd, "/payload/cwd"),
        (payload.thread_source, "/payload/thread_source"),
    ] {
        text(value, field)?;
    }
    let Some(total) = info.total_token_usage else {
        return Ok(None);
    };
    let (total, adjustments) = total.counts()?;
    let last = info.last_token_usage.map(Counters::counts).transpose()?;
    let observed = [
        info.model,
        info.model_name,
        info.metadata.and_then(|m| m.model),
        payload_model,
    ]
    .into_iter()
    .flatten()
    .find(|model| !model.trim().is_empty());
    let mut parsed = Parsed {
        at,
        include: opts.include,
        accounting: opts.accounting,
        timestamp_text: Some(timestamp.into_owned()),
        record_id: header::string(h.uuid).map(Cow::into_owned),
        record_type: Some("event_msg".into()),
        ..Default::default()
    };
    // Only the cumulative baseline is speculative. Keep the potentially large
    // session identity and model in place until counter validation succeeds.
    let mut baseline = State {
        previous: state.previous,
        broken_usage: state.broken_usage,
        ..State::default()
    };
    let mut usage =
        crate::codex::usage::from_counts(total, last, adjustments, &mut baseline, opts.accounting)
            .map_err(DecodeError::Fields)?;
    state.previous = baseline.previous;
    state.broken_usage = baseline.broken_usage;
    crate::codex::usage::apply_model(usage.as_mut(), state, observed.map(Cow::into_owned));
    if let Some(usage) = usage {
        parsed.emit(2, Event::Usage(usage));
    }
    Ok(Some(parsed))
}
