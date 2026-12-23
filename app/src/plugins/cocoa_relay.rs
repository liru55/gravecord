//! cocoaRelay (Cocoa's own Vencord userplugin `src/userplugins/cocoaRelay/index.ts`, GPL-3.0-or-later): the
//! relay's rules — which new messages go out, and the shape they go out in (`RelayMessage`). The wiring that
//! hands a surviving message to the network side is `ui/plugin_hooks/cocoa_relay.rs`; the sending itself is
//! `Request::PluginCocoaRelay` in `net.rs`.
//!
//! The promises of the original hold here too:
//! - Only new messages are seen (the gateway's `MESSAGE_CREATE`); history is never read or sent.
//! - Nothing is posted, reacted to, edited or deleted: the relay only reads.
//! - A channel that is not on the allowlist is never looked at.
//! - Own messages and bots' messages stay home unless their setting says otherwise.
//! - With no endpoint set, nothing is sent at all: the plugin being on is not enough.

use serde_json::{Value, json};
use std::collections::HashSet;

/// The plugin's settings, as its card keeps them (`settings` in the original).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// The channels to relay, as typed: channel ids separated by commas.
    pub channel_ids: String,
    /// The endpoint's URL; empty means the relay does nothing.
    pub endpoint: String,
    /// The endpoint's bearer token; empty means no `Authorization` header.
    pub relay_token: String,
    /// `includeBots`: bots' messages are relayed too.
    pub include_bots: bool,
    /// `includeOwnMessages`: the account's own messages are relayed too.
    pub include_own_messages: bool,
}

/// What the rules read of a message that arrived: the gateway's message object itself, and the two things
/// that are not in it — the channel's name as the stores know it, and who the account is.
pub(crate) struct Seen<'a> {
    /// The `MESSAGE_CREATE` data (the message object).
    pub message: &'a Value,
    /// The channel the event names (`event.channelId`, else the message's own `channel_id`).
    pub channel_id: &'a str,
    /// The channel's name, when the stores know the channel.
    pub channel_name: Option<&'a str>,
    /// The account's own user id, as text; `None` before it is known.
    pub current_user: Option<&'a str>,
    /// `event.optimistic`: a message of one's own that is not confirmed yet. The gateway's dispatches carry
    /// no optimistic events (that marker is Vencord's own), so this is false on the path that feeds it; the
    /// rule is kept so the filter reads as the original's.
    pub optimistic: bool,
}

/// A relay that passed every rule: where it goes, with what token, and the body it carries.
pub(crate) struct Outgoing {
    pub url: String,
    pub bearer: Option<String>,
    pub body: Value,
}

/// `parseChannelAllowlist`: "1, 2, 3" as a set, blanks and spaces dropped.
pub(crate) fn parse_channel_allowlist(raw: &str) -> HashSet<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
        .collect()
}

/// The message as the endpoint receives it (`RelayMessage`), or `None` when a rule keeps it home. The rules
/// run in the original's order: optimistic first, then the endpoint, the allowlist, one's own messages, and
/// bots. `received_at` is the moment of the relay as an ISO 8601 string, made by the caller so this stays a
/// pure function of its inputs.
pub(crate) fn relay_request(
    settings: &Settings,
    seen: &Seen,
    received_at: &str,
) -> Option<Outgoing> {
    // A message of one's own that is not confirmed yet is not relayed; only settled ones are.
    if seen.optimistic {
        return None;
    }
    // No endpoint, no relay: the plugin being installed (or on) is not enough.
    let endpoint = settings.endpoint.trim();
    if endpoint.is_empty() {
        return None;
    }
    if !parse_channel_allowlist(&settings.channel_ids).contains(seen.channel_id) {
        return None;
    }
    let message = seen.message;
    let author = &message["author"];
    // One's own messages stay home unless the setting says otherwise. An unknown account id keeps nothing:
    // the original compares only when `getCurrentUser()` answered.
    if !settings.include_own_messages
        && seen
            .current_user
            .is_some_and(|me| author["id"].as_str() == Some(me))
    {
        return None;
    }
    // Bots' messages stay home unless the setting says otherwise.
    let bot = author["bot"].as_bool().unwrap_or(false);
    if !settings.include_bots && bot {
        return None;
    }
    let str_or_null = |value: &Value| value.as_str().map_or(Value::Null, Value::from);
    let body = json!({
        "v": 1,
        "event": "MESSAGE_CREATE",
        "receivedAt": received_at,
        "channel": {
            "id": seen.channel_id,
            "name": seen.channel_name.map_or(Value::Null, Value::from),
            "guildId": str_or_null(&message["guild_id"]),
        },
        "message": {
            "id": str_or_null(&message["id"]),
            "content": message["content"].as_str().unwrap_or_default(),
            "timestamp": str_or_null(&message["timestamp"]),
            "author": {
                "id": str_or_null(&author["id"]),
                "username": author["username"].as_str().unwrap_or_default(),
                "displayName": str_or_null(&author["global_name"]),
                "bot": bot,
            },
            "attachments": message["attachments"].as_array().into_iter().flatten().map(|a| json!({
                "id": str_or_null(&a["id"]),
                "filename": a["filename"].as_str().unwrap_or_default(),
                "url": a["url"].as_str().unwrap_or_default(),
                "contentType": str_or_null(&a["content_type"]),
            })).collect::<Vec<_>>(),
            "embedCount": message["embeds"].as_array().map_or(0, Vec::len),
        },
    });
    Some(Outgoing {
        url: endpoint.to_owned(),
        // The token goes out as it was typed; an empty one sends no header at all.
        bearer: (!settings.relay_token.is_empty()).then(|| settings.relay_token.clone()),
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> Settings {
        Settings {
            channel_ids: "111, 222".to_owned(),
            endpoint: " http://100.82.78.75:4192/relay ".to_owned(),
            relay_token: "secret".to_owned(),
            include_bots: false,
            include_own_messages: false,
        }
    }

    fn message() -> Value {
        json!({
            "id": "900",
            "channel_id": "111",
            "guild_id": "555",
            "content": "hello",
            "timestamp": "2026-12-23T01:00:00.000Z",
            "author": {"id": "42", "username": "someone", "global_name": "Some One", "bot": false},
            "attachments": [{"id": "7", "filename": "a.png", "url": "https://cdn.example/a.png", "content_type": "image/png"}],
            "embeds": [{"title": "t"}, {"title": "u"}],
        })
    }

    fn seen<'a>(message: &'a Value) -> Seen<'a> {
        Seen {
            message,
            channel_id: "111",
            channel_name: Some("general"),
            current_user: Some("99"),
            optimistic: false,
        }
    }

    #[test]
    fn the_allowlist_trims_and_drops_blanks() {
        let list = parse_channel_allowlist(" 111,, 222 , ,333 ");
        assert_eq!(list.len(), 3);
        assert!(list.contains("111") && list.contains("222") && list.contains("333"));
        assert!(parse_channel_allowlist("").is_empty());
        assert!(parse_channel_allowlist(" , ,").is_empty());
    }

    #[test]
    fn a_listed_message_relays_with_the_originals_shape() {
        let message = message();
        let out = relay_request(&settings(), &seen(&message), "2026-12-23T01:00:01.000Z")
            .expect("a listed message relays");
        // The endpoint is trimmed before it is used, as the original trims it.
        assert_eq!(out.url, "http://100.82.78.75:4192/relay");
        assert_eq!(out.bearer.as_deref(), Some("secret"));
        assert_eq!(
            out.body,
            json!({
                "v": 1,
                "event": "MESSAGE_CREATE",
                "receivedAt": "2026-12-23T01:00:01.000Z",
                "channel": {"id": "111", "name": "general", "guildId": "555"},
                "message": {
                    "id": "900",
                    "content": "hello",
                    "timestamp": "2026-12-23T01:00:00.000Z",
                    "author": {"id": "42", "username": "someone", "displayName": "Some One", "bot": false},
                    "attachments": [{"id": "7", "filename": "a.png", "url": "https://cdn.example/a.png", "contentType": "image/png"}],
                    "embedCount": 2,
                },
            })
        );
    }

    #[test]
    fn each_rule_keeps_its_message_home() {
        let base = message();
        // Optimistic.
        let mut s = seen(&base);
        s.optimistic = true;
        assert!(relay_request(&settings(), &s, "t").is_none());
        // No endpoint.
        let mut cfg = settings();
        cfg.endpoint = "  ".to_owned();
        assert!(relay_request(&cfg, &seen(&base), "t").is_none());
        // A channel that is not listed.
        let mut s = seen(&base);
        s.channel_id = "333";
        assert!(relay_request(&settings(), &s, "t").is_none());
        // One's own message, then the same with the setting on.
        let mut own = message();
        own["author"]["id"] = json!("99");
        assert!(relay_request(&settings(), &seen(&own), "t").is_none());
        let mut cfg = settings();
        cfg.include_own_messages = true;
        assert!(relay_request(&cfg, &seen(&own), "t").is_some());
        // A bot's message, then the same with the setting on.
        let mut bots = message();
        bots["author"]["bot"] = json!(true);
        assert!(relay_request(&settings(), &seen(&bots), "t").is_none());
        let mut cfg = settings();
        cfg.include_bots = true;
        assert!(relay_request(&cfg, &seen(&bots), "t").is_some());
    }

    #[test]
    fn missing_fields_fall_back_as_the_originals_do() {
        // No guild (a DM), no global name, no attachments or embeds, an unnamed channel, no token.
        let message = json!({
            "id": "901",
            "channel_id": "111",
            "content": "",
            "timestamp": "2026-12-23T01:00:00.000Z",
            "author": {"id": "42", "username": "someone"},
        });
        let mut s = seen(&message);
        s.channel_name = None;
        s.current_user = None;
        let mut cfg = settings();
        cfg.relay_token = String::new();
        let out = relay_request(&cfg, &s, "t").expect("a listed message relays");
        assert_eq!(out.bearer, None);
        assert_eq!(out.body["channel"]["name"], Value::Null);
        assert_eq!(out.body["channel"]["guildId"], Value::Null);
        assert_eq!(out.body["message"]["author"]["displayName"], Value::Null);
        assert_eq!(out.body["message"]["author"]["bot"], json!(false));
        assert_eq!(out.body["message"]["attachments"], json!([]));
        assert_eq!(out.body["message"]["embedCount"], json!(0));
    }
}
