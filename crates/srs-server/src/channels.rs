//! The channels the server holds open, as `src/server/channels.ts`.

use std::collections::HashMap;
use std::sync::Mutex;

use srs_protocol::noise::HandshakeResult;
use srs_protocol::replay::ReplayWindow;

use crate::util::now;

pub const UNAUTHENTICATED_TTL_MS: i64 = 10 * 60_000;
pub const CHANNEL_TTL_MS: i64 = 24 * 60 * 60_000;
pub const MAX_REQUESTS: u64 = 1 << 32;
pub const MAX_CHANNELS: usize = 100_000;

/// A login bound to a channel by a session certificate.
#[derive(Debug, Clone)]
pub struct ChannelLogin {
    pub user_id: String,
    pub login_id: String,
    pub session_public: Vec<u8>,
    pub certificate_id: String,
    pub expires_at: i64,
}

/// A login whose identity key was revoked, waiting to re-key.
#[derive(Debug, Clone)]
pub struct PendingRekey {
    pub user_id: String,
    pub login_id: String,
}

/// One open channel.
#[derive(Clone)]
pub struct Channel {
    pub sid: [u8; 16],
    pub client_to_server: [u8; 32],
    pub server_to_client: [u8; 32],
    pub handshake_hash: [u8; 32],
    pub created_at: i64,
    pub window: ReplayWindow,
    pub requests: u64,
    pub login: Option<ChannelLogin>,
    pub pending_rekey: Option<PendingRekey>,
}

fn ended(channel: &Channel, now: i64) -> bool {
    now - channel.created_at >= CHANNEL_TTL_MS
        || (channel.login.is_none() && now - channel.created_at >= UNAUTHENTICATED_TTL_MS)
        || channel
            .login
            .as_ref()
            .is_some_and(|login| now >= login.expires_at)
        || channel.requests >= MAX_REQUESTS
}

/// Every open channel, by id.
#[derive(Default)]
pub struct ChannelStore {
    channels: Mutex<HashMap<[u8; 16], Channel>>,
}

impl ChannelStore {
    fn evict(channels: &mut HashMap<[u8; 16], Channel>, now: i64) {
        channels.retain(|_, channel| !ended(channel, now));
        if channels.len() < MAX_CHANNELS {
            return;
        }
        let unauthenticated: Vec<[u8; 16]> = channels
            .iter()
            .filter(|(_, c)| c.login.is_none())
            .map(|(k, _)| *k)
            .collect();
        for key in unauthenticated {
            if channels.len() < MAX_CHANNELS {
                break;
            }
            channels.remove(&key);
        }
    }

    /// Open a channel from a finished handshake.
    pub fn open(&self, sid: [u8; 16], result: &HandshakeResult) {
        let now = now();
        let mut channels = self.channels.lock().unwrap();
        if channels.len() >= MAX_CHANNELS {
            Self::evict(&mut channels, now);
        }
        channels.insert(
            sid,
            Channel {
                sid,
                client_to_server: result.initiator_to_responder,
                server_to_client: result.responder_to_initiator,
                handshake_hash: result.handshake_hash,
                created_at: now,
                window: ReplayWindow::new(),
                requests: 0,
                login: None,
                pending_rekey: None,
            },
        );
    }

    /// A copy of a channel that is open and has not ended.
    pub fn get(&self, sid: &[u8]) -> Option<Channel> {
        let sid: [u8; 16] = sid.try_into().ok()?;
        let mut channels = self.channels.lock().unwrap();
        let channel = channels.get(&sid)?;
        if ended(channel, now()) {
            channels.remove(&sid);
            return None;
        }
        Some(channel.clone())
    }

    /// Whether a counter is new on a channel.
    pub fn fresh(&self, sid: &[u8; 16], n: u64) -> bool {
        self.channels
            .lock()
            .unwrap()
            .get(sid)
            .is_some_and(|c| c.window.fresh(n))
    }

    /// Record a counter as used; false when the channel has gone or the counter was taken meanwhile.
    pub fn accept(&self, sid: &[u8; 16], n: u64) -> bool {
        let mut channels = self.channels.lock().unwrap();
        match channels.get_mut(sid) {
            Some(channel) if channel.window.fresh(n) => {
                channel.window.accept(n);
                channel.requests += 1;
                true
            }
            _ => false,
        }
    }

    /// Change a channel.
    pub fn update(&self, sid: &[u8; 16], change: impl FnOnce(&mut Channel)) {
        if let Some(channel) = self.channels.lock().unwrap().get_mut(sid) {
            change(channel);
        }
    }

    /// End every channel bound to a login.
    pub fn end_login(&self, login_id: &str) {
        self.channels.lock().unwrap().retain(|_, c| {
            c.login
                .as_ref()
                .is_none_or(|login| login.login_id != login_id)
        });
    }
}
