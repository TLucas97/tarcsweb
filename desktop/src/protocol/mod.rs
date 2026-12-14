#![allow(dead_code)]

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

macro_rules! wire_enum {
    ($name:ident) => {
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                Self::deserialize(deserializer)
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                Self::serialize(self, serializer)
            }
        }
    };
    ($name:ident, sequence) => {
        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                let value = serde_json::Value::deserialize(deserializer)?;
                if value.get("seq").is_some() {
                    return Ok(SeqEvent::deserialize(&value)
                        .map(Self::Event)
                        .unwrap_or(Self::Unknown(value)));
                }
                Self::deserialize(value).map_err(serde::de::Error::custom)
            }
        }

        impl serde::Serialize for $name {
            fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                Self::serialize(self, serializer)
            }
        }
    };
}

pub mod gh;
pub mod pairing;
mod wire;
pub use wire::*;

pub const PROTOCOL_VERSION: u32 = 1;

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TimedEvent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(flatten)]
    pub body: ServerEvent,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqEvent {
    pub seq: i64,
    pub session_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
    #[serde(flatten)]
    pub body: ServerEvent,
}

impl ServerEvent {
    pub fn user(id: String, text: String) -> Self {
        Self::User {
            id,
            text,
            origin: None,
            pastes: None,
            files: None,
            links: None,
            queued: None,
            stopped: None,
            phone: None,
            paired: None,
        }
    }
}

impl ClientMessage {
    pub fn prompt(session_id: String, text: String) -> Self {
        Self::Send {
            session_id,
            text,
            pastes: None,
            files: None,
            thumbs: None,
            links: None,
            id: None,
            style: None,
            seen: None,
        }
    }
}

fn optional_nullable<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Clone, Copy, Debug)]
pub struct LiteralBool<const VALUE: bool>;

impl<const VALUE: bool> Serialize for LiteralBool<VALUE> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(VALUE)
    }
}

impl<'de, const VALUE: bool> Deserialize<'de> for LiteralBool<VALUE> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if bool::deserialize(deserializer)? == VALUE {
            Ok(Self)
        } else {
            Err(de::Error::custom("Unexpected boolean literal"))
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct LiteralInt<const VALUE: i64>;

impl<const VALUE: i64> Serialize for LiteralInt<VALUE> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_i64(VALUE)
    }
}

impl<'de, const VALUE: i64> Deserialize<'de> for LiteralInt<VALUE> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        if i64::deserialize(deserializer)? == VALUE {
            Ok(Self)
        } else {
            Err(de::Error::custom("Unexpected integer literal"))
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RTCPeerConnectionState {
    Closed,
    Connected,
    Connecting,
    Disconnected,
    Failed,
    New,
    #[serde(untagged)]
    Unknown(String),
}
