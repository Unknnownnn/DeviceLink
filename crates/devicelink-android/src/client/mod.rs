pub mod firebase;
pub mod mdns;
pub mod udp;
pub mod ws;

use std::sync::Arc;

use devicelink_core::NexusMessage;
use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinHandle;

/// Handle to an active transport's outgoing channel and background task.
pub struct ActiveTransport {
    pub tx: UnboundedSender<Vec<u8>>,
    pub task: JoinHandle<()>,
}

/// Callback invoked for every decrypted incoming protocol message.
pub type MsgCallback = Arc<dyn Fn(NexusMessage) + Send + Sync>;

/// Callback invoked when a transport disconnects unexpectedly or times out.
pub type DisconnectCallback = Arc<dyn Fn(String) + Send + Sync>;
