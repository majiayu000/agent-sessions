pub(super) use crate::parser::Object;
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value, value::RawValue};
use std::borrow::Cow;

pub(super) fn optional_object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::<Object<T>>::deserialize(deserializer).map(|value| value.map(|object| object.0))
}

fn present<'de, D: Deserializer<'de>>(d: D) -> Result<Option<&'de RawValue>, D::Error> {
    <&RawValue>::deserialize(d).map(Some)
}
macro_rules! fields {
    ($name:ident { $($field:ident => $wire:literal),* $(,)? })=> {
        #[derive(Deserialize)]
        pub(super) struct $name<'a> {
            $(#[serde(rename=$wire,default,borrow,deserialize_with="present")]
            pub(super) $field:Option<&'a RawValue>,)*
        }
    }
}
#[derive(Deserialize)]
pub(super) struct Header<'a> {
    #[serde(rename = "type", default, borrow, deserialize_with = "present")]
    kind: Option<&'a RawValue>,
    #[serde(default, borrow, deserialize_with = "present")]
    pub(super) timestamp: Option<&'a RawValue>,
    #[serde(default, borrow, deserialize_with = "present")]
    pub(super) created_at: Option<&'a RawValue>,
    #[serde(rename = "createdAt", default, borrow, deserialize_with = "present")]
    pub(super) created_at_camel: Option<&'a RawValue>,
    #[serde(default, borrow, deserialize_with = "present")]
    pub(super) uuid: Option<&'a RawValue>,
    #[serde(default, borrow, deserialize_with = "present")]
    data: Option<&'a RawValue>,
    #[serde(default, borrow, deserialize_with = "optional_object")]
    pub payload: Option<Payload<'a>>,
}
fields!(Payload {
    content=>"content",history_mode=>"history_mode",item=>"item",
    kind=>"type",id=>"id",cwd=>"cwd",model=>"model",cli_version=>"cli_version",
    originator=>"originator",thread_source=>"thread_source",source=>"source",git=>"git",
    info=>"info",usage=>"usage",response_id=>"response_id",rate_limits=>"rate_limits",timestamp=>"timestamp",
});
fields!(CompletedItem { kind=>"type", extension=>"kind", id=>"id" });

fn completed_item(raw_item: &RawValue) -> Result<Value, serde_json::Error> {
    if !raw_item.get().starts_with('{') {
        // Preserve presence: canonical parsing reports a missing item type.
        return Ok(Value::Null);
    }
    let Ok(Object(item)) = serde_json::from_str::<Object<CompletedItem<'_>>>(raw_item.get()) else {
        // Duplicate selected fields follow Value's last-key-wins behavior.
        return serde_json::from_str(raw_item.get());
    };
    let mut value = Map::new();
    raw(&mut value, "type", item.kind)?;
    raw(&mut value, "kind", item.extension)?;
    raw(&mut value, "id", item.id)?;
    Ok(Value::Object(value))
}

pub(super) fn string(value: Option<&RawValue>) -> Option<Cow<'_, str>> {
    let raw = value?.get();
    let text = raw.strip_prefix('"')?.strip_suffix('"')?;
    if text.as_bytes().contains(&b'\\') {
        serde_json::from_str::<String>(raw).ok().map(Cow::Owned)
    } else {
        Some(Cow::Borrowed(text))
    }
}
fn raw(
    map: &mut Map<String, Value>,
    key: &str,
    v: Option<&RawValue>,
) -> Result<(), serde_json::Error> {
    if let Some(v) = v {
        map.insert(key.into(), serde_json::from_str(v.get())?);
    }
    Ok(())
}
impl Payload<'_> {
    pub(super) fn kind(&self) -> Option<Cow<'_, str>> {
        string(self.kind)
    }
}
impl Header<'_> {
    pub(super) fn timestamp(&self) -> Result<Option<jiff::Timestamp>, super::DecodeError> {
        let native = self
            .timestamp
            .or(self.created_at)
            .or(self.created_at_camel)
            .or_else(|| self.payload.as_ref().and_then(|p| p.timestamp));
        if let Some(raw) = native {
            if raw.get() == "null" {
                return Ok(None);
            }
            let text = string(Some(raw));
            return crate::parser::timestamp_parts(
                if text.is_none() {
                    serde_json::from_str::<i64>(raw.get()).ok()
                } else {
                    None
                },
                text.as_deref(),
            )
            .map(Some)
            .ok_or_else(|| {
                super::DecodeError::Fields(crate::LineErrorKind::InvalidField("timestamp".into()))
            });
        }
        // Rare legacy nested timestamp; only this small field is materialized.
        if let Some(data) = self.data {
            #[derive(Deserialize)]
            struct Data<'a> {
                #[serde(default, borrow, deserialize_with = "present")]
                message: Option<&'a RawValue>,
            }
            if let Ok(data) = serde_json::from_str::<Data<'_>>(data.get())
                && let Some(message) = data.message
            {
                #[derive(Deserialize)]
                struct Message<'a> {
                    #[serde(default, borrow, deserialize_with = "present")]
                    timestamp: Option<&'a RawValue>,
                }
                if let Ok(message) = serde_json::from_str::<Message<'_>>(message.get())
                    && let Some(timestamp) = message.timestamp
                {
                    let value: Value = serde_json::from_str(timestamp.get())?;
                    return crate::parser::timestamp(&serde_json::json!({"timestamp":value}))
                        .map_err(super::DecodeError::Fields);
                }
            }
        }
        Ok(None)
    }

    pub(super) fn kind(&self) -> Option<Cow<'_, str>> {
        string(self.kind)
    }
    pub(super) fn value(self) -> Result<Value, serde_json::Error> {
        let mut root = Map::new();
        for (key, v) in [
            ("type", self.kind),
            ("timestamp", self.timestamp),
            ("created_at", self.created_at),
            ("createdAt", self.created_at_camel),
            ("uuid", self.uuid),
            ("data", self.data),
        ] {
            raw(&mut root, key, v)?;
        }
        if let Some(p) = self.payload {
            let mut value = Map::new();
            for (key, v) in [
                ("type", p.kind),
                ("id", p.id),
                ("history_mode", p.history_mode),
                ("cwd", p.cwd),
                ("model", p.model),
                ("cli_version", p.cli_version),
                ("originator", p.originator),
                ("thread_source", p.thread_source),
                ("response_id", p.response_id),
                ("source", p.source),
                ("git", p.git),
                ("info", p.info),
                ("usage", p.usage),
                ("rate_limits", p.rate_limits),
                ("timestamp", p.timestamp),
            ] {
                raw(&mut value, key, v)?;
            }
            if root.get("type").and_then(Value::as_str) == Some("event_msg")
                && p.kind().as_deref() == Some("item_completed")
                && let Some(item) = p.item
            {
                value.insert("item".into(), completed_item(item)?);
            }
            // A legacy response can use content presence instead of a payload type.
            if root.get("type").and_then(Value::as_str) == Some("response_item")
                && p.kind.is_none()
                && p.content.is_some()
            {
                value.insert("content".into(), Value::Null);
            }
            root.insert("payload".into(), Value::Object(value));
        }
        Ok(Value::Object(root))
    }
}
