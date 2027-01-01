// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! The arguments of a tool call. They are checked here, before the server is
//! asked, and a name the tool does not have is an error: a mistyped `to`
//! must not become a message for everyone.

use serde_json::{Map, Value};

/// The largest ID, as on the server.
pub const MAX_ID: u64 = i64::MAX as u64;

pub struct Args(Map<String, Value>);

impl Args {
    pub fn new(args: Option<Map<String, Value>>) -> Args {
        Args(args.unwrap_or_default())
    }

    /// The arguments that are texts, with their names.
    pub fn texts(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .filter_map(|(name, value)| Some((name.as_str(), value.as_str()?)))
    }

    /// Takes an argument out; `null` is the same as none.
    fn take(&mut self, name: &str) -> Option<Value> {
        self.0.remove(name).filter(|value| !value.is_null())
    }

    /// A text. One that is there must not be empty: an empty `to` could be a
    /// name that got lost on the way.
    pub fn text(&mut self, name: &str) -> Result<Option<String>, String> {
        match self.take(name) {
            None => Ok(None),
            Some(Value::String(text)) if text.is_empty() => {
                Err(format!("{name}: must not be empty"))
            }
            Some(Value::String(text)) => Ok(Some(text)),
            Some(_) => Err(format!("{name}: must be a string")),
        }
    }

    /// An integer from `min` to `max`, also one written as a string of digits.
    pub fn int(&mut self, name: &str, min: u64, max: u64) -> Result<Option<u64>, String> {
        let Some(value) = self.take(name) else {
            return Ok(None);
        };
        let number = match &value {
            Value::Number(n) => n.as_u64().or_else(|| {
                // 5.0 is 5; above 2^53 a fraction says nothing certain.
                n.as_f64()
                    .filter(|f| f.fract() == 0.0 && (0.0..9_007_199_254_740_992.0).contains(f))
                    .map(|f| f as u64)
            }),
            Value::String(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => {
                s.parse().ok()
            }
            _ => None,
        };
        number
            .filter(|n| (min..=max).contains(n))
            .map(Some)
            .ok_or_else(|| format!("{name}: must be an integer from {min} to {max}"))
    }

    pub fn id(&mut self, name: &str) -> Result<Option<u64>, String> {
        self.int(name, 0, MAX_ID)
    }

    pub fn flag(&mut self, name: &str) -> Result<bool, String> {
        match self.take(name) {
            None => Ok(false),
            Some(Value::Bool(flag)) => Ok(flag),
            Some(Value::String(s)) if s == "true" => Ok(true),
            Some(Value::String(s)) if s == "false" => Ok(false),
            Some(_) => Err(format!("{name}: must be true or false")),
        }
    }

    /// The chat of a call. Its name becomes a part of the path, so nothing
    /// but the characters of a chat name passes.
    pub fn chat(&mut self) -> Result<String, String> {
        let chat = required("chat", self.text("chat")?)?;
        let valid = chat.len() <= 64
            && !chat.starts_with('-')
            && chat
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
        if valid {
            Ok(chat)
        } else {
            Err(
                "chat: a chat name has 1 to 64 characters [a-z0-9-] and does not begin with -"
                    .into(),
            )
        }
    }

    /// Ends the reading: what is left is no argument of this tool.
    pub fn end(self) -> Result<(), String> {
        match self.0.keys().next() {
            None => Ok(()),
            Some(name) => Err(format!("unknown argument {name:?}")),
        }
    }
}

pub fn required<T>(name: &str, value: Option<T>) -> Result<T, String> {
    value.ok_or_else(|| format!("{name}: is required"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn args(value: Value) -> Args {
        Args::new(value.as_object().cloned())
    }

    #[test]
    fn integers() {
        for (value, read) in [
            (json!(0), Some(0)),
            (json!(50), Some(50)),
            (json!(7.0), Some(7)),
            (json!("007"), Some(7)),
            (json!(51), None),
            (json!(-1), None),
            (json!(1.5), None),
            (json!("-1"), None),
            (json!(" 1"), None),
            (json!(""), None),
            (json!("99999999999999999999999"), None),
            (json!(true), None),
            (json!([1]), None),
        ] {
            let got = args(json!({ "n": value })).int("n", 0, 50);
            match read {
                Some(n) => assert_eq!(got, Ok(Some(n)), "{value}"),
                None => assert_eq!(
                    got,
                    Err("n: must be an integer from 0 to 50".into()),
                    "{value}"
                ),
            }
        }
        assert_eq!(args(json!({ "id": MAX_ID })).id("id"), Ok(Some(MAX_ID)));
        assert!(args(json!({ "id": MAX_ID + 1 })).id("id").is_err());
        assert_eq!(args(json!({ "n": null })).int("n", 0, 1), Ok(None));
    }

    #[test]
    fn texts_flags_and_chats() {
        assert_eq!(args(json!({})).text("to"), Ok(None));
        assert!(args(json!({"to": ""})).text("to").is_err());
        assert!(args(json!({"to": 1})).text("to").is_err());
        assert_eq!(args(json!({"f": true})).flag("f"), Ok(true));
        assert_eq!(args(json!({"f": "false"})).flag("f"), Ok(false));
        assert!(args(json!({"f": 1})).flag("f").is_err());
        assert_eq!(
            args(json!({"chat": "release-1-2"})).chat(),
            Ok("release-1-2".into())
        );
        for bad in [
            "",
            "-a",
            "A",
            "a/b",
            "a?b",
            "a b",
            "..",
            "ж",
            &"a".repeat(65),
        ] {
            assert!(args(json!({ "chat": bad })).chat().is_err(), "{bad}");
        }
        assert_eq!(args(json!({})).chat(), Err("chat: is required".into()));
    }

    #[test]
    fn what_is_left_is_an_error() {
        let mut a = args(json!({"chat": "a", "too": "lab/tester"}));
        a.chat().unwrap();
        assert_eq!(a.end(), Err("unknown argument \"too\"".into()));
    }
}
