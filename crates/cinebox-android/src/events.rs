//! Device events and state raised outside the UI thread (Java callbacks, the
//! window's key router) and handed to the app on its next frame.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock};

use cinebox::platform::{DeviceEvent, EdgePixels};
use eframe::egui;

static QUEUE: Mutex<VecDeque<DeviceEvent>> = Mutex::new(VecDeque::new());
static COVERED: Mutex<EdgePixels> = Mutex::new(EdgePixels { left: 0, top: 0, right: 0, bottom: 0 });
/// Physical pixels the on-screen keyboard covers at the bottom.
static KEYBOARD: AtomicU16 = AtomicU16::new(0);
static UI: OnceLock<egui::Context> = OnceLock::new();

pub fn attach(ctx: &egui::Context) {
    let _ = UI.set(ctx.clone());
}

pub fn push(event: DeviceEvent) {
    let Ok(mut queue) = QUEUE.lock() else {
        return;
    };

    queue.push_back(event);
    drop(queue);

    if let Some(ctx) = UI.get() {
        ctx.request_repaint();
    }
}

pub fn pop() -> Option<DeviceEvent> {
    QUEUE.lock().ok()?.pop_front()
}

pub fn set_covered(edges: EdgePixels, keyboard: u16) {
    KEYBOARD.store(keyboard, Ordering::Relaxed);
    let Ok(mut covered) = COVERED.lock() else {
        return;
    };

    *covered = edges;
    drop(covered);

    if let Some(ctx) = UI.get() {
        ctx.request_repaint();
    }
}

pub fn covered() -> EdgePixels {
    COVERED.lock().map(|covered| *covered).unwrap_or_default()
}

pub fn keyboard() -> u16 {
    KEYBOARD.load(Ordering::Relaxed)
}
