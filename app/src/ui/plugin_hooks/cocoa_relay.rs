//! cocoaRelay (Cocoa's own Vencord userplugin `src/userplugins/cocoaRelay/index.ts`, GPL-3.0-or-later): on
//! every `MESSAGE_CREATE` the relay's rules (`plugins/cocoa_relay.rs`) decide whether the message goes out,
//! and a survivor is handed to the network side as `Request::PluginCocoaRelay`. The hook runs after the
//! stores took the dispatch (beside UnreadCountBadge's), so the channel's name can be read from them. Not
//! part of the pinned client.

use super::super::Root;
use crate::net::Request;
use crate::plugins::cocoa_relay::{Seen, Settings, relay_request};
use dc_state::Id;
use serde_json::Value;

const ID: &str = "cocoaRelay";

fn on() -> bool {
    !crate::plugins::bypassed() && crate::plugins::on(ID)
}

/// The plugin's settings as its card keeps them (`settings.store` in the original).
fn settings() -> Settings {
    let text = |state: &crate::plugins::State, key: &str| {
        state.value(ID, key).as_str().unwrap_or_default().to_owned()
    };
    crate::plugins::with(|state| Settings {
        channel_ids: text(state, "channelIds"),
        endpoint: text(state, "endpoint"),
        relay_token: text(state, "relayToken"),
        include_bots: state.value(ID, "includeBots").as_bool().unwrap_or(false),
        include_own_messages: state
            .value(ID, "includeOwnMessages")
            .as_bool()
            .unwrap_or(false),
    })
}

impl Root {
    /// cocoaRelay's relay (`onMessageCreate` in the original, which subscribed to Flux's `MESSAGE_CREATE`).
    /// A gateway dispatch is the same event, already settled: it carries no optimistic messages, so that
    /// rule of the filter never fires here.
    pub(in crate::ui) fn cocoa_relay_dispatch(&self, name: &str, data: &Value) {
        if name != "MESSAGE_CREATE" || !on() {
            return;
        }
        let settings = settings();
        // The event's channel: a gateway dispatch carries it only in the message itself (the original read
        // `event.channelId || message.channel_id`).
        let channel_id = data["channel_id"].as_str().unwrap_or_default();
        let channel_name = channel_id
            .parse::<Id>()
            .ok()
            .and_then(|id| self.stores.guild_channel(id))
            .map(|(_, channel)| channel.name.clone());
        let me = self
            .stores
            .current_user
            .as_ref()
            .map(|user| user.id.to_string());
        let seen = Seen {
            message: data,
            channel_id,
            channel_name: channel_name.as_deref(),
            current_user: me.as_deref(),
            optimistic: data["optimistic"].as_bool().unwrap_or(false),
        };
        // `new Date().toISOString()`: UTC with milliseconds and a `Z`.
        let received_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let Some(outgoing) = relay_request(&settings, &seen, &received_at) else {
            return;
        };
        // Sent once, and the answer is not waited for: a failed relay is logged by the network side and
        // never retried, so no message can arrive twice.
        let _ = self.requests.send(Request::PluginCocoaRelay {
            url: outgoing.url,
            bearer: outgoing.bearer,
            body: outgoing.body,
        });
    }
}
