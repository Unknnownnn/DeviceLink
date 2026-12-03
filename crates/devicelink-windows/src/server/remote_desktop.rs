use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use rand::{rngs::OsRng, Rng};
#[cfg(windows)]
use serde::Deserialize;
use serde_json::json;
use tokio::sync::mpsc::{Sender, UnboundedSender};
use uuid::Uuid;

#[cfg(windows)]
use devicelink_core::b64_std_encode;
use devicelink_core::peers::{PeerRecord, PeerStore};
use devicelink_core::{MsgType, NexusMessage};

#[cfg(windows)]
mod native;

const CODE_LIFETIME: Duration = Duration::from_secs(300);
const CODE_ATTEMPTS: u8 = 5;
const SESSION_IDLE: Duration = Duration::from_secs(15);
#[cfg(windows)]
const FRAME_INTERVAL: Duration = Duration::from_millis(60);
#[cfg(windows)]
const DESKTOP_UNAVAILABLE: &str = "The Windows desktop is unavailable. Unlock the PC to reconnect.";

pub struct DesktopPeer {
    id: u64,
    phone: PeerRecord,
    last_sequence: u64,
}

impl DesktopPeer {
    pub fn new(id: u64, fingerprint: String, device_name: String) -> Self {
        Self {
            id,
            phone: PeerRecord {
                fingerprint,
                device_name,
                ..Default::default()
            },
            last_sequence: 0,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DesktopSessionToken {
    peer_id: u64,
    id: Uuid,
    start_sequence: u64,
}

pub struct DesktopFrame {
    pub session: DesktopSessionToken,
    pub plaintext: Vec<u8>,
}

pub enum DesktopStatus {
    Disabled,
    Off,
    Waiting(String),
    Sharing {
        session: DesktopSessionToken,
        phone: PeerRecord,
        trusted: bool,
    },
}

#[derive(Clone)]
pub struct RemoteDesktop(Arc<Mutex<DesktopState>>);

struct DesktopState {
    enabled: bool,
    share: ShareState,
    trusted_phones: PeerStore,
    require_code_for_trusted_devices: bool,
    selected_display: usize,
}

impl DesktopState {
    fn trusts(&self, fingerprint: &str) -> bool {
        self.trusted_phones
            .peers()
            .iter()
            .any(|phone| phone.fingerprint == fingerprint)
    }
}

#[derive(Default)]
enum ShareState {
    #[default]
    Off,
    Ready {
        code: String,
        expires: Instant,
        attempts_left: u8,
    },
    Sharing(Session),
}

struct Session {
    token: DesktopSessionToken,
    phone: PeerRecord,
    reply: UnboundedSender<Vec<u8>>,
    last_activity: Instant,
    #[cfg(windows)]
    display: usize,
    #[cfg(windows)]
    next_frame_at: Instant,
    #[cfg(windows)]
    dragging: bool,
}

impl ShareState {
    fn session(&mut self, peer_id: u64, id: Uuid) -> Option<&mut Session> {
        match self {
            Self::Sharing(session)
                if session.token.peer_id == peer_id && session.token.id == id =>
            {
                Some(session)
            }
            _ => None,
        }
    }

    fn is_current(&self, token: DesktopSessionToken) -> bool {
        matches!(self, Self::Sharing(session) if session.token == token)
    }

    fn check_code(&mut self, code: &str) -> Result<(), &'static str> {
        let Self::Ready {
            code: expected,
            attempts_left,
            ..
        } = self
        else {
            return Err("No connection code is active. In RDP Controls on the PC, choose Generate Code.");
        };
        if code == expected.as_str() {
            return Ok(());
        }
        *attempts_left -= 1;
        if *attempts_left == 0 {
            *self = Self::Off;
            Err("Too many incorrect attempts. Generate a new code in RDP Controls on the PC.")
        } else {
            Err("Incorrect connection code. Check the code displayed on the PC.")
        }
    }

    fn expire(&mut self, now: Instant) {
        match self {
            Self::Ready { expires, .. } if now >= *expires => *self = Self::Off,
            Self::Sharing(session) if now.duration_since(session.last_activity) >= SESSION_IDLE => {
                self.stop("The phone stopped requesting desktop frames. Reconnect to continue.");
            }
            _ => {}
        }
    }

    fn stop(&mut self, message: &str) {
        if let Self::Sharing(session) = std::mem::take(self) {
            #[cfg(windows)]
            if session.dragging {
                native::release_left();
            }
            log::info!("[Desktop] Sharing ended: {message}");
            send_status(&session.reply, session.token.id, "ended", message);
        }
    }
}

#[cfg(windows)]
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DesktopInput {
    Pointer {
        action: PointerAction,
        x: u16,
        y: u16,
    },
    Release,
    Scroll {
        direction: ScrollDirection,
    },
    Text {
        text: String,
    },
    Key {
        key: DesktopKey,
    },
}

#[cfg(windows)]
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum PointerAction {
    Click,
    RightClick,
    DragStart,
    DragMove,
    DragEnd,
}

#[cfg(windows)]
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum ScrollDirection {
    Up,
    Down,
}

#[cfg(windows)]
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum DesktopKey {
    Enter,
    Backspace,
}

impl RemoteDesktop {
    pub fn new(trusted_phones: PeerStore) -> Self {
        Self(Arc::new(Mutex::new(DesktopState {
            // Remote Desktop is dormant after every launch until the PC user
            // explicitly enables it.
            enabled: false,
            share: ShareState::Off,
            trusted_phones,
            require_code_for_trusted_devices: false,
            selected_display: 0,
        })))
    }

    pub fn enable(&self) {
        self.0.lock().enabled = true;
    }

    pub fn disable(&self) {
        let mut state = self.0.lock();
        state.enabled = false;
        state
            .share
            .stop("Remote Desktop was turned off on the PC.");
        state.share = ShareState::Off;
    }

    pub fn generate_code(&self) {
        let mut state = self.0.lock();
        let now = Instant::now();
        state.share.expire(now);
        if state.enabled && cfg!(windows) && matches!(state.share, ShareState::Off) {
            state.share = ShareState::Ready {
                code: format!("{:04}", OsRng.gen_range(0..10_000)),
                expires: now + CODE_LIFETIME,
                attempts_left: CODE_ATTEMPTS,
            };
        }
    }

    pub fn cancel_code(&self) {
        let mut state = self.0.lock();
        if matches!(state.share, ShareState::Ready { .. }) {
            state.share = ShareState::Off;
        }
    }

    pub fn stop(&self) {
        self.0
            .lock()
            .share
            .stop("Remote Desktop was stopped on the PC.");
    }

    pub fn status(&self) -> DesktopStatus {
        let mut state = self.0.lock();
        state.share.expire(Instant::now());
        if !state.enabled {
            return DesktopStatus::Disabled;
        }
        match &state.share {
            ShareState::Off => DesktopStatus::Off,
            ShareState::Ready { code, .. } => DesktopStatus::Waiting(code.clone()),
            ShareState::Sharing(session) => DesktopStatus::Sharing {
                session: session.token,
                phone: session.phone.clone(),
                trusted: state.trusts(&session.phone.fingerprint),
            },
        }
    }

    pub fn trusted_phones(&self) -> Vec<PeerRecord> {
        self.0.lock().trusted_phones.peers().to_vec()
    }

    pub fn requires_code_for_trusted_devices(&self) -> bool {
        self.0.lock().require_code_for_trusted_devices
    }

    pub fn set_require_code_for_trusted_devices(&self, require_code: bool) {
        self.0.lock().require_code_for_trusted_devices = require_code;
    }

    pub fn trust_phone(&self, token: DesktopSessionToken) -> io::Result<()> {
        let mut state = self.0.lock();
        state.share.expire(Instant::now());
        let phone = match &state.share {
            ShareState::Sharing(session) if session.token == token => session.phone.clone(),
            _ => return Err(io::Error::other("The phone is no longer sharing.")),
        };
        if !state.trusts(&phone.fingerprint) {
            let mut phones = state.trusted_phones.peers().to_vec();
            phones.push(phone);
            state.trusted_phones.replace(phones)?;
        }
        Ok(())
    }

    pub fn revoke_phone(&self, fingerprint: &str) -> io::Result<()> {
        let mut state = self.0.lock();
        let mut phones = state.trusted_phones.peers().to_vec();
        phones.retain(|phone| phone.fingerprint != fingerprint);
        state.trusted_phones.replace(phones)?;
        if matches!(&state.share, ShareState::Sharing(session) if session.phone.fingerprint == fingerprint)
        {
            state
                .share
                .stop("This phone's Remote Desktop access was removed on the PC.");
        }
        Ok(())
    }

    pub async fn expire_sessions(&self) {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            tick.tick().await;
            self.0.lock().share.expire(Instant::now());
        }
    }

    pub fn is_sharing(&self, token: DesktopSessionToken) -> bool {
        let mut state = self.0.lock();
        state.share.expire(Instant::now());
        state.share.is_current(token)
    }

    pub fn disconnect(&self, peer_id: u64, last_peer: bool) {
        let mut state = self.0.lock();
        if last_peer
            || matches!(&state.share, ShareState::Sharing(session) if session.token.peer_id == peer_id)
        {
            state.share.stop("The phone disconnected.");
        }
    }

    // Called only after the WebSocket handshake and decryption. Replies and
    // frames stay on this socket, outside the hub's broadcast/relay path.
    pub fn handle(
        &self,
        peer: &mut DesktopPeer,
        msg: &NexusMessage,
        reply: &UnboundedSender<Vec<u8>>,
        frames: &Sender<DesktopFrame>,
    ) {
        #[cfg(not(windows))]
        let _ = frames;
        let Some(sequence) = msg.payload.get("sequence").and_then(|value| value.as_u64()) else {
            return;
        };
        // Keep the replay check across sessions so a captured start command cannot reopen one.
        if sequence <= peer.last_sequence {
            return;
        }
        peer.last_sequence = sequence;
        #[cfg(windows)]
        if msg.msg_type == MsgType::DESKTOP_DISPLAYS_REQUEST {
            self.send_displays(reply);
            return;
        }
        let Some(id) = msg
            .payload_str("session_id")
            .and_then(|id| Uuid::parse_str(id).ok())
        else {
            return;
        };
        match msg.msg_type.as_str() {
            MsgType::DESKTOP_START => {
                let display = msg
                    .payload
                    .get("display")
                    .and_then(|value| value.as_u64())
                    .unwrap_or(0) as usize;
                self.start(peer, id, msg.payload_str("code"), display, reply);
            }
            MsgType::DESKTOP_STOP => {
                let mut state = self.0.lock();
                if state.share.session(peer.id, id).is_some() {
                    state.share.stop("Remote Desktop was stopped on the phone.");
                }
            }
            #[cfg(windows)]
            MsgType::DESKTOP_SELECT_DISPLAY => {
                let display = msg
                    .payload
                    .get("display")
                    .and_then(|value| value.as_u64())
                    .unwrap_or(0) as usize;
                self.select_display(peer.id, id, display, reply);
            }
            #[cfg(windows)]
            MsgType::DESKTOP_FRAME_REQUEST => {
                self.request_frame(peer.id, id, sequence, frames, native::capture_jpeg);
            }
            #[cfg(windows)]
            MsgType::DESKTOP_INPUT => self.apply_input(peer.id, id, &msg.payload),
            _ => {}
        }
    }

    fn start(
        &self,
        peer: &DesktopPeer,
        id: Uuid,
        code: Option<&str>,
        display: usize,
        reply: &UnboundedSender<Vec<u8>>,
    ) {
        if !cfg!(windows) {
            send_status(
                reply,
                id,
                "ended",
                "Remote Desktop is available on Windows only.",
            );
            return;
        }
        let mut state = self.0.lock();
        let now = Instant::now();
        state.share.expire(now);
        if !state.enabled {
            send_status(
                reply,
                id,
                "ended",
                "Remote Desktop is turned off on the PC. Enable it in the Windows dashboard.",
            );
            return;
        }
        if let ShareState::Sharing(session) = &state.share {
            if session.token.peer_id == peer.id && session.token.id == id {
                send_status(reply, id, "sharing", "");
            } else {
                send_status(reply, id, "ended", "The PC is already sharing its desktop.");
            }
            return;
        }
        let authorized = match code {
            Some(code) => state.share.check_code(code),
            None if !state.trusts(&peer.phone.fingerprint) => {
                Err("This phone isn't trusted. Generate a code in RDP Controls on the PC and enter it here.")
            }
            None if state.require_code_for_trusted_devices => {
                Err("The PC requires a code for trusted devices. Enter the code shown in RDP Controls.")
            }
            None => Ok(()),
        };
        if let Err(message) = authorized {
            send_status(reply, id, "ended", message);
            return;
        }
        #[cfg(windows)]
        let display = native::clamp_display(display);
        state.selected_display = display;
        state.share = ShareState::Sharing(Session {
            token: DesktopSessionToken {
                peer_id: peer.id,
                id,
                start_sequence: peer.last_sequence,
            },
            phone: peer.phone.clone(),
            reply: reply.clone(),
            last_activity: now,
            #[cfg(windows)]
            display,
            #[cfg(windows)]
            next_frame_at: now,
            #[cfg(windows)]
            dragging: false,
        });
        log::info!("[Desktop] Sharing started on WebSocket peer {}", peer.id);
        send_status(reply, id, "sharing", "");
    }

    #[cfg(windows)]
    fn send_displays(&self, reply: &UnboundedSender<Vec<u8>>) {
        let selected = {
            let mut state = self.0.lock();
            state.share.expire(Instant::now());
            match &state.share {
                ShareState::Sharing(session) => session.display,
                _ => state.selected_display,
            }
        };
        let displays = native::displays();
        let selected = selected.min(displays.len().saturating_sub(1));
        let _ = reply.send(
            NexusMessage::new(
                MsgType::DESKTOP_DISPLAYS,
                json!({ "displays": displays, "selected": selected }),
            )
            .to_bytes(),
        );
    }

    #[cfg(windows)]
    fn select_display(
        &self,
        peer_id: u64,
        id: Uuid,
        display: usize,
        reply: &UnboundedSender<Vec<u8>>,
    ) {
        let display = {
            let mut state = self.0.lock();
            let now = Instant::now();
            state.share.expire(now);
            let Some(session) = state.share.session(peer_id, id) else {
                return;
            };
            let display = native::clamp_display(display);
            if session.display != display && session.dragging {
                native::release_left();
                session.dragging = false;
            }
            session.display = display;
            session.last_activity = now;
            session.next_frame_at = now;
            state.selected_display = display;
            display
        };
        let displays = native::displays();
        let _ = reply.send(
            NexusMessage::new(
                MsgType::DESKTOP_DISPLAYS,
                json!({ "displays": displays, "selected": display }),
            )
            .to_bytes(),
        );
    }

    #[cfg(windows)]
    fn request_frame(
        &self,
        peer_id: u64,
        id: Uuid,
        sequence: u64,
        frames: &Sender<DesktopFrame>,
        capture: impl FnOnce(usize) -> Result<Vec<u8>, native::CaptureError> + Send + 'static,
    ) {
        let (token, slot, capture_at, display) = {
            let mut state = self.0.lock();
            let now = Instant::now();
            state.share.expire(now);
            let Some(session) = state.share.session(peer_id, id) else {
                return;
            };
            session.last_activity = now;
            // The slot covers both capture and queueing. If it is busy, answer with
            // a retry instead of leaving the phone waiting for its 4-second timeout.
            let Ok(slot) = frames.clone().try_reserve_owned() else {
                let payload = json!({
                    "session_id": id,
                    "sequence": sequence,
                    "display": session.display,
                    "retry": true,
                });
                let _ = session
                    .reply
                    .send(NexusMessage::new(MsgType::DESKTOP_FRAME, payload).to_bytes());
                return;
            };
            let capture_at = session.next_frame_at.max(now);
            session.next_frame_at = capture_at + FRAME_INTERVAL;
            (session.token, slot, capture_at, session.display)
        };

        let desktop = self.clone();
        tokio::spawn(async move {
            // Pace early requests instead of dropping them, without blocking keyboard or Stop.
            tokio::time::sleep_until(capture_at.into()).await;
            if !desktop.is_sharing(token) {
                return;
            }
            let frame = tokio::task::spawn_blocking(move || {
                let jpeg = capture(display)?;
                let payload = json!({
                    "session_id": id,
                    "sequence": sequence,
                    "display": display,
                    "jpeg": b64_std_encode(&jpeg),
                });
                Ok(NexusMessage::new(MsgType::DESKTOP_FRAME, payload).to_bytes())
            })
            .await;
            let mut state = desktop.0.lock();
            state.share.expire(Instant::now());
            // A monitor switch makes any capture still in flight obsolete. The phone
            // re-requests after it receives the display update.
            let display_matches = state
                .share
                .session(peer_id, id)
                .is_some_and(|session| session.display == display);
            if !display_matches || !state.share.is_current(token) {
                return;
            }
            let plaintext = match frame {
                Ok(Ok(frame)) => frame,
                Ok(Err(native::CaptureError::DesktopUnavailable)) => {
                    state.share.stop(DESKTOP_UNAVAILABLE);
                    return;
                }
                Ok(Err(native::CaptureError::FrameUnavailable)) | Err(_) => {
                    let payload = json!({
                        "session_id": id,
                        "sequence": sequence,
                        "display": display,
                        "retry": true,
                    });
                    NexusMessage::new(MsgType::DESKTOP_FRAME, payload).to_bytes()
                }
            };
            slot.send(DesktopFrame {
                session: token,
                plaintext,
            });
        });
    }

    #[cfg(windows)]
    fn apply_input(&self, peer_id: u64, id: Uuid, payload: &serde_json::Value) {
        let mut state = self.0.lock();
        state.share.expire(Instant::now());
        if let Some(session) = state.share.session(peer_id, id) {
            let Ok(input) = DesktopInput::deserialize(payload) else {
                return;
            };
            if native::is_input_desktop() {
                native::apply_input(input, &mut session.dragging, session.display);
            } else {
                state.share.stop(DESKTOP_UNAVAILABLE);
            }
        }
    }
}

fn send_status(reply: &UnboundedSender<Vec<u8>>, id: Uuid, status: &str, message: &str) {
    let _ = reply.send(
        NexusMessage::new(
            MsgType::DESKTOP_STATUS,
            json!({"session_id": id, "status": status, "message": message}),
        )
        .to_bytes(),
    );
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use tokio::sync::mpsc::{channel, unbounded_channel, UnboundedReceiver};

    fn wait_for_phone(desktop: &RemoteDesktop) -> String {
        desktop.enable();
        desktop.generate_code();
        match desktop.status() {
            DesktopStatus::Waiting(code) => {
                assert_eq!(code.len(), 4);
                assert!(code.bytes().all(|digit| digit.is_ascii_digit()));
                code
            }
            _ => panic!("expected a connection code"),
        }
    }

    fn status_reply(replies: &mut UnboundedReceiver<Vec<u8>>) -> String {
        let message = NexusMessage::from_bytes(&replies.try_recv().unwrap()).unwrap();
        assert_eq!(message.msg_type, MsgType::DESKTOP_STATUS);
        message.payload_str("status").unwrap().to_string()
    }

    fn active_session(desktop: &RemoteDesktop) -> DesktopSessionToken {
        match desktop.status() {
            DesktopStatus::Sharing { session, .. } => session,
            _ => panic!("expected an active sharing session"),
        }
    }

    #[test]
    fn only_the_authorized_socket_can_control_the_desktop() {
        let desktop = RemoteDesktop::new(PeerStore::default());
        let mut owner = DesktopPeer::new(1, "key-a".to_string(), "Phone".to_string());
        let mut other = DesktopPeer::new(2, "key-a".to_string(), "Phone".to_string());
        let (owner_tx, mut owner_rx) = unbounded_channel();
        let (other_tx, mut other_rx) = unbounded_channel();
        let (frames, _) = channel(1);
        let id = Uuid::new_v4();

        desktop.start(&owner, id, Some("1234"), 0, &owner_tx);
        assert_eq!(status_reply(&mut owner_rx), "ended");

        let code = wait_for_phone(&desktop);
        let start = NexusMessage::new(
            MsgType::DESKTOP_START,
            json!({"session_id": id, "sequence": 2, "code": &code}),
        );
        desktop.handle(&mut owner, &start, &owner_tx, &frames);
        assert_eq!(status_reply(&mut owner_rx), "sharing");
        let session = active_session(&desktop);

        desktop.handle(&mut other, &start, &other_tx, &frames);
        assert_eq!(status_reply(&mut other_rx), "ended");
        let stop = NexusMessage::new(
            MsgType::DESKTOP_STOP,
            json!({"session_id": id, "sequence": 3}),
        );
        desktop.handle(&mut other, &stop, &other_tx, &frames);
        desktop.disconnect(2, false);
        assert!(desktop.is_sharing(session));

        desktop.stop();
        assert!(!desktop.is_sharing(session));
        assert_eq!(status_reply(&mut owner_rx), "ended");

        desktop.start(&owner, id, Some(&code), 0, &owner_tx);
        assert_eq!(status_reply(&mut owner_rx), "ended");
    }

    #[test]
    fn codes_and_idle_sessions_expire() {
        let desktop = RemoteDesktop::new(PeerStore::default());
        let peer = DesktopPeer::new(1, "key-a".to_string(), "Phone".to_string());
        let (tx, mut rx) = unbounded_channel();
        let id = Uuid::new_v4();

        let code = wait_for_phone(&desktop);
        desktop.start(&peer, id, None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        for _ in 0..CODE_ATTEMPTS {
            assert!(matches!(desktop.status(), DesktopStatus::Waiting(_)));
            desktop.start(&peer, id, Some("wrong"), 0, &tx);
            assert_eq!(status_reply(&mut rx), "ended");
        }
        desktop.start(&peer, id, Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");

        let code = wait_for_phone(&desktop);
        desktop
            .0
            .lock()
            .share
            .expire(Instant::now() + CODE_LIFETIME);
        desktop.start(&peer, id, Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");

        let code = wait_for_phone(&desktop);
        desktop.start(&peer, id, Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");
        desktop.0.lock().share.expire(Instant::now() + SESSION_IDLE);
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(matches!(desktop.status(), DesktopStatus::Off));

        wait_for_phone(&desktop);
        desktop.disconnect(1, true);
        assert!(matches!(desktop.status(), DesktopStatus::Off));
    }

    #[test]
    fn trusted_devices_can_reconnect_without_a_code_when_enabled() {
        let path = std::env::temp_dir().join(format!("devicelink-desktop-{}.json", Uuid::new_v4()));
        let desktop = RemoteDesktop::new(PeerStore::load_from(path.clone()));
        let owner = DesktopPeer::new(1, "key-a".to_string(), "Phone".to_string());
        let (tx, mut rx) = unbounded_channel();
        let id = Uuid::new_v4();
        desktop.start(&owner, id, None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");

        let code = wait_for_phone(&desktop);
        desktop.start(&owner, id, Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");
        desktop.trust_phone(active_session(&desktop)).unwrap();
        desktop.stop();
        assert_eq!(status_reply(&mut rx), "ended");

        let desktop = RemoteDesktop::new(PeerStore::load_from(path.clone()));
        desktop.start(&owner, id, None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(matches!(desktop.status(), DesktopStatus::Disabled));

        desktop.enable();
        let other = DesktopPeer::new(2, "key-b".to_string(), "Phone".to_string());
        desktop.start(&other, id, None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(matches!(desktop.status(), DesktopStatus::Off));

        let mut owner = DesktopPeer::new(3, "key-a".to_string(), "Renamed phone".to_string());
        let (frames, _) = channel(1);
        let start = NexusMessage::new(
            MsgType::DESKTOP_START,
            json!({"session_id": id, "sequence": 1}),
        );
        desktop.handle(&mut owner, &start, &tx, &frames);
        assert_eq!(status_reply(&mut rx), "sharing");
        let session = active_session(&desktop);
        desktop.stop();
        assert_eq!(status_reply(&mut rx), "ended");

        desktop.handle(&mut owner, &start, &tx, &frames);
        assert!(rx.try_recv().is_err());
        assert!(matches!(desktop.status(), DesktopStatus::Off));

        desktop.start(&owner, Uuid::new_v4(), None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");
        desktop.disable();
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(matches!(desktop.status(), DesktopStatus::Disabled));

        desktop.enable();
        desktop.set_require_code_for_trusted_devices(true);
        desktop.start(&owner, Uuid::new_v4(), None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        let code = wait_for_phone(&desktop);
        desktop.start(&owner, Uuid::new_v4(), None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        desktop.start(&owner, Uuid::new_v4(), Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");
        desktop.stop();
        assert_eq!(status_reply(&mut rx), "ended");

        desktop.set_require_code_for_trusted_devices(false);
        desktop.start(&owner, Uuid::new_v4(), None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");
        assert!(desktop.trust_phone(session).is_err());
        desktop.revoke_phone("key-a").unwrap();
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(PeerStore::load_from(path.clone()).peers().is_empty());
        desktop.start(&owner, id, None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn early_frame_requests_get_a_reply_and_temporary_capture_errors_can_retry() {
        let desktop = RemoteDesktop::new(PeerStore::default());
        let peer = DesktopPeer::new(1, "key-a".to_string(), "Phone".to_string());
        let (tx, mut rx) = unbounded_channel();
        let (frames, mut replies) = channel(1);
        let id = Uuid::new_v4();
        let code = wait_for_phone(&desktop);
        desktop.start(&peer, id, Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");

        desktop.0.lock().share.session(1, id).unwrap().next_frame_at =
            Instant::now() + FRAME_INTERVAL;
        desktop.request_frame(1, id, 1, &frames, |_| {
            Err(native::CaptureError::FrameUnavailable)
        });
        let frame = tokio::time::timeout(Duration::from_secs(2), replies.recv())
            .await
            .unwrap()
            .unwrap();
        let retry = NexusMessage::from_bytes(&frame.plaintext).unwrap();
        assert_eq!(retry.msg_type, MsgType::DESKTOP_FRAME);
        assert_eq!(retry.payload["sequence"], 1);
        assert_eq!(retry.payload_bool("retry"), Some(true));
        assert!(desktop.is_sharing(frame.session));

        desktop.request_frame(1, id, 2, &frames, |_| Ok(vec![1, 2, 3]));
        let frame = tokio::time::timeout(Duration::from_secs(2), replies.recv())
            .await
            .unwrap()
            .unwrap();
        let next = NexusMessage::from_bytes(&frame.plaintext).unwrap();
        assert_eq!(next.payload["sequence"], 2);
        assert_eq!(next.payload_str("jpeg"), Some("AQID"));
    }

    #[test]
    fn remote_desktop_is_dormant_until_enabled_and_can_be_turned_off() {
        let desktop = RemoteDesktop::new(PeerStore::default());
        let peer = DesktopPeer::new(1, "key-a".to_string(), "Phone".to_string());
        let (tx, mut rx) = unbounded_channel();
        let id = Uuid::new_v4();

        assert!(matches!(desktop.status(), DesktopStatus::Disabled));
        desktop.generate_code();
        assert!(matches!(desktop.status(), DesktopStatus::Disabled));

        desktop.start(&peer, id, None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(matches!(desktop.status(), DesktopStatus::Disabled));

        desktop.enable();
        assert!(matches!(desktop.status(), DesktopStatus::Off));
        let cancelled_code = wait_for_phone(&desktop);
        desktop.cancel_code();
        desktop.start(&peer, id, Some(&cancelled_code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(matches!(desktop.status(), DesktopStatus::Off));

        let code = wait_for_phone(&desktop);
        desktop.start(&peer, id, Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");
        desktop.cancel_code();
        assert!(matches!(desktop.status(), DesktopStatus::Sharing { .. }));

        desktop.disable();
        assert_eq!(status_reply(&mut rx), "ended");
        assert!(matches!(desktop.status(), DesktopStatus::Disabled));

        desktop.start(&peer, id, None, 0, &tx);
        assert_eq!(status_reply(&mut rx), "ended");
    }

    #[tokio::test]
    async fn frames_captured_for_a_previous_monitor_are_discarded() {
        let desktop = RemoteDesktop::new(PeerStore::default());
        let peer = DesktopPeer::new(1, "key-a".to_string(), "Phone".to_string());
        let (tx, mut rx) = unbounded_channel();
        let (frames, mut replies) = channel(1);
        let id = Uuid::new_v4();
        let code = wait_for_phone(&desktop);
        desktop.start(&peer, id, Some(&code), 0, &tx);
        assert_eq!(status_reply(&mut rx), "sharing");

        {
            let mut state = desktop.0.lock();
            let session = state.share.session(1, id).unwrap();
            session.next_frame_at = Instant::now() + Duration::from_millis(150);
        }
        desktop.request_frame(1, id, 1, &frames, |_| Ok(vec![1, 2, 3]));
        desktop.0.lock().share.session(1, id).unwrap().display = 1;

        assert!(
            tokio::time::timeout(Duration::from_millis(600), replies.recv())
                .await
                .is_err(),
            "a frame captured for the old monitor must not be sent"
        );

        desktop.request_frame(1, id, 2, &frames, |_| Ok(vec![4, 5, 6]));
        let frame = tokio::time::timeout(Duration::from_secs(2), replies.recv())
            .await
            .unwrap()
            .unwrap();
        let next = NexusMessage::from_bytes(&frame.plaintext).unwrap();
        assert_eq!(next.payload["sequence"], 2);
        assert_eq!(next.payload["display"], 1);
        assert_eq!(next.payload_str("jpeg"), Some("BAUG"));
    }

    #[test]
    fn display_catalog_and_switching_are_available_before_and_during_sharing() {
        let desktop = RemoteDesktop::new(PeerStore::default());
        let mut peer = DesktopPeer::new(1, "key-a".to_string(), "Phone".to_string());
        let (tx, mut rx) = unbounded_channel();
        let (frames, _) = channel(1);

        let request = NexusMessage::new(MsgType::DESKTOP_DISPLAYS_REQUEST, json!({"sequence": 1}));
        desktop.handle(&mut peer, &request, &tx, &frames);
        let displays = NexusMessage::from_bytes(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(displays.msg_type, MsgType::DESKTOP_DISPLAYS);
        assert!(displays.payload["displays"].is_array());
        assert_eq!(displays.payload["selected"], 0);

        let code = wait_for_phone(&desktop);
        let start = NexusMessage::new(
            MsgType::DESKTOP_START,
            json!({"session_id": Uuid::new_v4(), "sequence": 2, "code": code, "display": 0}),
        );
        desktop.handle(&mut peer, &start, &tx, &frames);
        assert_eq!(status_reply(&mut rx), "sharing");

        let session = active_session(&desktop);
        let select = NexusMessage::new(
            MsgType::DESKTOP_SELECT_DISPLAY,
            json!({"session_id": session.id, "sequence": 3, "display": 0}),
        );
        desktop.handle(&mut peer, &select, &tx, &frames);
        let displays = NexusMessage::from_bytes(&rx.try_recv().unwrap()).unwrap();
        assert_eq!(displays.msg_type, MsgType::DESKTOP_DISPLAYS);
        assert_eq!(displays.payload["selected"], 0);
    }
}
