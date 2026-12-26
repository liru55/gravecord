//! cocoaRelay (Cocoa's own Vencord userplugin `src/userplugins/cocoaRelay/index.ts`, GPL-3.0-or-later): the
//! relay's rules — what of the account's own sending goes out, and the shape it goes out in (`RelayMessage`).
//! The wiring that hands a surviving send to the network side is `ui/plugin_hooks/cocoa_relay.rs`; the
//! sending itself is `Request::PluginCocoaRelay` in `net.rs`.
//!
//! The rules as settled on 2026-12-26, replacing the original's channel allowlist:
//! - Only the text this account itself sends is relayed, taken at the send itself (the composer's send
//!   queue), never from the gateway: nobody else's message is ever looked at, in any channel.
//! - There is no channel allowlist: a send in any channel goes out.
//! - A send with no text of hers (files alone, a sticker, a forward) carries nothing to relay.
//! - With no endpoint set, nothing is sent at all: the plugin being on is not enough.

use serde_json::{Value, json};

/// The plugin's settings, as its card keeps them (`settings` in the original).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Settings {
    /// The endpoint's URL; empty means the relay does nothing.
    pub endpoint: String,
    /// The endpoint's bearer token; empty means no `Authorization` header.
    pub relay_token: String,
}

/// What the rules read of a send of the account's own: the channel it goes to, as the stores know it, the
/// text as typed, and who the account is.
pub(crate) struct Sent<'a> {
    /// The channel the send goes to.
    pub channel_id: &'a str,
    /// The channel's name, when the stores know the channel (guild channels only).
    pub channel_name: Option<&'a str>,
    /// The guild the channel is in, as text; `None` for a DM.
    pub guild_id: Option<&'a str>,
    /// The content as typed, before the send's own trimming (a leading `@silent` still on it).
    pub content: &'a str,
    /// The send's nonce: the one identifier the send itself has (the real message id is Discord's to
    /// give, after the send). The endpoint will not record an event without an id, so the nonce stands
    /// in the id's place.
    pub nonce: &'a str,
    /// The account's own user id, as text; `None` before it is known.
    pub author_id: Option<&'a str>,
    /// The account's username.
    pub author_username: &'a str,
    /// The account's display name, when it has one.
    pub author_display_name: Option<&'a str>,
}

/// A relay that passed every rule: where it goes, with what token, and the body it carries.
pub(crate) struct Outgoing {
    pub url: String,
    pub bearer: Option<String>,
    pub body: Value,
}

/// The message as the endpoint receives it (`RelayMessage`), or `None` when a rule keeps it home. Only two
/// rules remain: no endpoint, no relay; and a send with no text of hers carries nothing. `received_at` is
/// the moment of the relay as an ISO 8601 string, made by the caller so this stays a pure function of its
/// inputs.
pub(crate) fn relay_request(
    settings: &Settings,
    sent: &Sent,
    received_at: &str,
) -> Option<Outgoing> {
    // No endpoint, no relay: the plugin being installed (or on) is not enough.
    let endpoint = settings.endpoint.trim();
    if endpoint.is_empty() {
        return None;
    }
    // The text that actually goes out: a leading `@silent` is the send's own directive, not text she sent.
    let (_, content) = dc_state::split_silent_prefix(sent.content);
    if content.trim().is_empty() {
        return None;
    }
    let body = json!({
        "v": 1,
        "event": "MESSAGE_CREATE",
        "receivedAt": received_at,
        "channel": {
            "id": sent.channel_id,
            "name": sent.channel_name.map_or(Value::Null, Value::from),
            "guildId": sent.guild_id.map_or(Value::Null, Value::from),
        },
        "message": {
            // The real id is Discord's to give and is not known at the send; the send's nonce stands in
            // its place (the endpoint records nothing without an id), and the relay time stands in for
            // the timestamp.
            "id": sent.nonce,
            "content": content,
            "timestamp": received_at,
            "author": {
                "id": sent.author_id.map_or(Value::Null, Value::from),
                "username": sent.author_username,
                "displayName": sent.author_display_name.map_or(Value::Null, Value::from),
                "bot": false,
            },
            // Uploads have no addresses yet at the send; the relay carries the text alone.
            "attachments": [],
            "embedCount": 0,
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
            endpoint: " http://127.0.0.1:4192/relay ".to_owned(),
            relay_token: "secret".to_owned(),
        }
    }

    fn sent() -> Sent<'static> {
        Sent {
            channel_id: "111",
            channel_name: Some("general"),
            guild_id: Some("555"),
            content: "hello",
            nonce: "999",
            author_id: Some("42"),
            author_username: "someone",
            author_display_name: Some("Some One"),
        }
    }

    #[test]
    fn an_own_send_relays_with_the_originals_shape() {
        let out = relay_request(&settings(), &sent(), "2026-12-23T01:00:01.000Z")
            .expect("an own send relays");
        // The endpoint is trimmed before it is used, as the original trims it.
        assert_eq!(out.url, "http://127.0.0.1:4192/relay");
        assert_eq!(out.bearer.as_deref(), Some("secret"));
        assert_eq!(
            out.body,
            json!({
                "v": 1,
                "event": "MESSAGE_CREATE",
                "receivedAt": "2026-12-23T01:00:01.000Z",
                "channel": {"id": "111", "name": "general", "guildId": "555"},
                "message": {
                    "id": "999",
                    "content": "hello",
                    "timestamp": "2026-12-23T01:00:01.000Z",
                    "author": {"id": "42", "username": "someone", "displayName": "Some One", "bot": false},
                    "attachments": [],
                    "embedCount": 0,
                },
            })
        );
    }

    #[test]
    fn each_rule_keeps_its_send_home() {
        // No endpoint.
        let mut cfg = settings();
        cfg.endpoint = "  ".to_owned();
        assert!(relay_request(&cfg, &sent(), "t").is_none());
        // No text at all (a send of files alone, a sticker, a forward).
        let mut s = sent();
        s.content = "";
        assert!(relay_request(&settings(), &s, "t").is_none());
        // Whitespace alone is no text either.
        let mut s = sent();
        s.content = "  \n ";
        assert!(relay_request(&settings(), &s, "t").is_none());
        // A `@silent` directive alone sends no text.
        let mut s = sent();
        s.content = "@silent";
        assert!(relay_request(&settings(), &s, "t").is_none());
    }

    #[test]
    fn the_silent_prefix_is_not_part_of_the_text() {
        let mut s = sent();
        s.content = "@silent hello there";
        let out = relay_request(&settings(), &s, "t").expect("the text after the directive relays");
        assert_eq!(out.body["message"]["content"], json!("hello there"));
        // A word that merely starts alike is text as typed.
        let mut s = sent();
        s.content = "@silently hello";
        let out = relay_request(&settings(), &s, "t").expect("a lookalike word relays whole");
        assert_eq!(out.body["message"]["content"], json!("@silently hello"));
    }

    #[test]
    fn missing_fields_fall_back_as_the_originals_do() {
        // A DM (no guild, no channel name), an account not known yet, no token.
        let s = Sent {
            channel_id: "222",
            channel_name: None,
            guild_id: None,
            content: "hello",
            nonce: "888",
            author_id: None,
            author_username: "",
            author_display_name: None,
        };
        let mut cfg = settings();
        cfg.relay_token = String::new();
        let out = relay_request(&cfg, &s, "t").expect("a DM send relays");
        assert_eq!(out.bearer, None);
        // The nonce stands in for the id even when nothing else is known.
        assert_eq!(out.body["message"]["id"], json!("888"));
        assert_eq!(out.body["channel"]["name"], Value::Null);
        assert_eq!(out.body["channel"]["guildId"], Value::Null);
        assert_eq!(out.body["message"]["author"]["id"], Value::Null);
        assert_eq!(out.body["message"]["author"]["displayName"], Value::Null);
        assert_eq!(out.body["message"]["author"]["bot"], json!(false));
    }
}
