// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 Vadim Smirnov

//! The ways out of the process, and the token that must not take any of them.
//!
//! The token is known here from the moment it is found in the profile, before
//! anything is said about that profile. `say` and `print` are the only places
//! that write to the standard error and the standard output (the lints at the
//! top of `main.rs` see to it). What goes to the client goes through
//! `clean_message` in `bridge.rs`.

use std::sync::{PoisonError, RwLock};

use serde_json::Value;

const REMOVED: &str = "[token removed]";

/// A token shorter than this cannot be hidden: it could be a part of any
/// word, and the holes in the words would show what it is. The bridge works
/// with no such token. Those of `wireroost add` have 64 characters.
pub const SHORTEST: usize = 12;

/// A token as `wireroost add` makes it has this many hexadecimal digits.
const USUAL: usize = 64;

/// Every form a token can have in a text, the longest first.
static TOKENS: RwLock<Vec<String>> = RwLock::new(Vec::new());

/// From now on no text has `token` in it. One that is too short is let be.
pub fn hide(token: &str) {
    if token.len() < SHORTEST {
        return;
    }
    // Inside JSON, and in a text that Rust quoted, which here is the same.
    let quoted = Value::from(token).to_string();
    let quoted = quoted[1..quoted.len() - 1].to_owned();
    let mut tokens = TOKENS.write().unwrap_or_else(PoisonError::into_inner);
    for form in [token.to_owned(), quoted] {
        if !tokens.contains(&form) {
            tokens.push(form);
        }
    }
    tokens.sort_by_key(|form| std::cmp::Reverse(form.len()));
}

/// `text` without the token, wherever it got there from.
pub fn clean(mut text: String) -> String {
    for token in &*TOKENS.read().unwrap_or_else(PoisonError::into_inner) {
        if text.contains(token) {
            text = text.replace(token, REMOVED);
        }
    }
    text
}

/// The same for what is said before a token is known, or about a file it
/// could not be read from: without everything that looks like one. Not for
/// other texts, because a SHA-256 looks the same.
pub fn clean_of_strangers(text: &str) -> String {
    let mut cleaned = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let digits = |c: char| c.is_ascii_hexdigit();
        let end = rest.find(|c| !digits(c)).unwrap_or(rest.len());
        let (run, after) = rest.split_at(end);
        cleaned.push_str(if run.len() >= USUAL { REMOVED } else { run });
        let next = after.find(digits).unwrap_or(after.len());
        cleaned.push_str(&after[..next]);
        rest = &after[next..];
    }
    clean(cleaned)
}

/// A message to the client, one line of JSON, without the token. The ID of a
/// request stays as it is: it is the client's own, and the client knows the
/// answer by it.
pub fn clean_message(line: Vec<u8>) -> Vec<u8> {
    if !holds_token(&line) {
        return line;
    }
    let Ok(Value::Object(mut message)) = serde_json::from_slice(&line) else {
        return clean(String::from_utf8_lossy(&line).into_owned()).into_bytes();
    };
    for (name, value) in &mut message {
        if name != "id" {
            clean_value(value);
        }
    }
    let mut cleaned = Value::from(message).to_string().into_bytes();
    if line.ends_with(b"\n") {
        cleaned.push(b'\n');
    }
    cleaned
}

/// Not in the text of the JSON: a token of digits is a number there too, and
/// a hole in place of a number is no JSON.
fn clean_value(value: &mut Value) {
    match value {
        Value::String(text) => *text = clean(std::mem::take(text)),
        Value::Array(all) => all.iter_mut().for_each(clean_value),
        Value::Object(all) => {
            *all = std::mem::take(all)
                .into_iter()
                .map(|(name, mut value)| {
                    clean_value(&mut value);
                    (clean(name), value)
                })
                .collect();
        }
        Value::Number(number) if holds_token(number.to_string().as_bytes()) => {
            *value = REMOVED.into();
        }
        _ => {}
    }
}

/// Whether the token is in a value, at any depth and also as a number.
pub fn value_holds_token(value: &Value) -> bool {
    match value {
        Value::String(text) => holds_token(text.as_bytes()),
        other => holds_token(other.to_string().as_bytes()),
    }
}

/// Whether the token is in what is about to be sent.
pub fn holds_token(bytes: &[u8]) -> bool {
    TOKENS
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .any(|token| {
            bytes
                .windows(token.len())
                .any(|part| part == token.as_bytes())
        })
}

/// Says something to the person who started the bridge, or to the log of
/// the client.
#[expect(clippy::print_stderr, reason = "the one place")]
pub fn say(text: &str) {
    eprintln!("wireroost-mcp: {}", clean(text.to_owned()));
}

/// Prints what an option asked for. With an MCP client at the other end
/// nothing but its messages may go to the standard output.
#[expect(clippy::print_stdout, reason = "the one place")]
pub fn print(text: &str) {
    println!("{}", clean(text.to_owned()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_is_in_no_text() {
        hide("out-test-1234");
        hide("out-test-1234-longer");
        hide("out-\"test\\5678");
        for (text, left) in [
            ("a out-test-1234.", "a [token removed]."),
            (
                "out-test-1234-longer out-test-1234",
                "[token removed] [token removed]",
            ),
            ("out-\"test\\5678", "[token removed]"),
            (r#"{"a":"out-\"test\\5678"}"#, r#"{"a":"[token removed]"}"#),
            ("out-test-123", "out-test-123"),
        ] {
            assert_eq!(clean(text.into()), left);
            assert_eq!(holds_token(text.as_bytes()), text != left, "{text}");
        }
        hide("to");
        assert_eq!(clean("to do".into()), "to do");
    }

    #[test]
    fn what_looks_like_a_token() {
        let token = "0123456789abcdef".repeat(4);
        for (text, left) in [
            (
                format!("/a/{token}.curl: no"),
                "/a/[token removed].curl: no",
            ),
            (token.clone(), "[token removed]"),
            (format!("{token}00 \u{436}"), "[token removed] \u{436}"),
            ("a decade, 12 caf\u{e9}s".into(), "a decade, 12 caf\u{e9}s"),
            (String::new(), ""),
        ] {
            assert_eq!(clean_of_strangers(&text), left);
        }
    }

    #[test]
    fn a_message_stays_one() {
        hide("210987654321");
        for (line, left) in [
            (
                r#"{"id":210987654321,"result":{"a":[210987654321,"x210987654321"]}}"#,
                r#"{"id":210987654321,"result":{"a":["[token removed]","x[token removed]"]}}"#,
            ),
            (
                r#"{"id":1,"error":{"210987654321":1.5}}"#,
                r#"{"error":{"[token removed]":1.5},"id":1}"#,
            ),
            (r#"{"id":1}"#, r#"{"id":1}"#),
            ("no JSON 210987654321", "no JSON [token removed]"),
        ] {
            let cleaned = String::from_utf8(clean_message(format!("{line}\n").into())).unwrap();
            assert_eq!(cleaned, format!("{left}\n"));
        }
        assert!(value_holds_token(
            &serde_json::json!({"a": [210987654321_u64]})
        ));
        assert!(!value_holds_token(&serde_json::json!(210987654322_u64)));
    }
}
