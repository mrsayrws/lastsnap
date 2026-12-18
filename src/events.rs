//! Shared application events. The tray thread and the optional global
//! Ctrl+V hook send into this channel; the egui loop drains it every frame.

use crossbeam_channel::{unbounded, Receiver, Sender};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppEvent {
    Show,
    Capture,
    Clipboard,
    Settings,
    CtrlV,
    Quit,
}

static EVENT_TX: OnceLock<Sender<AppEvent>> = OnceLock::new();
static EVENT_RX: OnceLock<Receiver<AppEvent>> = OnceLock::new();

pub fn init() -> Receiver<AppEvent> {
    let (tx, rx) = unbounded();
    let _ = EVENT_TX.set(tx);
    let _ = EVENT_RX.set(rx.clone());
    rx
}

pub fn sender() -> Option<Sender<AppEvent>> {
    EVENT_TX.get().cloned()
}

pub fn send(event: AppEvent) {
    if let Some(tx) = EVENT_TX.get() {
        let _ = tx.send(event);
    }
}
