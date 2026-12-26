//! cocoaRelay (Cocoa's own Vencord userplugin `src/userplugins/cocoaRelay/index.ts`, GPL-3.0-or-later):
//! when the account itself sends a message, the relay's rules (`plugins/cocoa_relay.rs`) decide whether
//! the send goes out to the endpoint, and a survivor is handed to the network side as
//! `Request::PluginCocoaRelay`. The hook sits on the send queue (`ui/send_state.rs`'s `send_pump`), so
//! the only messages it can ever see are the account's own sends — the gateway's dispatches are never
//! read, and nobody else's message has a path here. Not part of the pinned client.

use super::super::Root;
use crate::net::Request;
use crate::plugins::cocoa_relay::{Sent, Settings, relay_request};
use dc_state::Id;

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
        endpoint: text(state, "endpoint"),
        relay_token: text(state, "relayToken"),
    })
}

impl Root {
    /// cocoaRelay's relay: a send of the account's own, at the moment the send queue issues its request.
    /// `content` is the send's text as typed and `nonce` the send's own nonce; the channel's name and
    /// guild are read from the stores, as the gateway hook read them before.
    pub(in crate::ui) fn cocoa_relay_own_send(&self, channel: Id, content: &str, nonce: &str) {
        if !on() {
            return;
        }
        let settings = settings();
        let channel_id = channel.to_string();
        let (guild_id, channel_name) = match self.stores.guild_channel(channel) {
            Some((guild, known)) => (
                Some(guild.id.to_string()),
                Some(known.name.clone()),
            ),
            None => (None, None),
        };
        let me = self.stores.current_user.as_ref();
        let author_id = me.map(|me| me.id.to_string());
        let sent = Sent {
            channel_id: &channel_id,
            channel_name: channel_name.as_deref(),
            guild_id: guild_id.as_deref(),
            content,
            nonce,
            author_id: author_id.as_deref(),
            author_username: me.map_or("", |me| me.username.as_str()),
            author_display_name: me.and_then(|me| me.global_name.as_deref()),
        };
        // `new Date().toISOString()`: UTC with milliseconds and a `Z`.
        let received_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let Some(outgoing) = relay_request(&settings, &sent, &received_at) else {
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
