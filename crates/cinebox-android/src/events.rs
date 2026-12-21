//! Device events and state raised outside the UI thread (Java callbacks, the
//! window's key router) and handed to the app on its next frame.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU8, AtomicU16, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use cinebox::platform::{DeviceEvent, EdgePixels, PictureInPicture};
use eframe::egui;

type Wake = Box<dyn Fn() + Send + Sync>;

static QUEUE: Mutex<VecDeque<DeviceEvent>> = Mutex::new(VecDeque::new());
static COVERED: Mutex<EdgePixels> = Mutex::new(EdgePixels { left: 0, top: 0, right: 0, bottom: 0 });
/// Physical pixels the on-screen keyboard covers at the bottom.
static KEYBOARD: AtomicU16 = AtomicU16::new(0);
static PIP: AtomicU8 = AtomicU8::new(PIP_OFF);
static UI: OnceLock<egui::Context> = OnceLock::new();
/// What the player runs when Java reports a change; see `Player::on_change`.
static PLAYER_WAKE: Mutex<Option<Wake>> = Mutex::new(None);

const PIP_OFF: u8 = 0;
const PIP_READY: u8 = 1;
const PIP_SHOWN: u8 = 2;

pub(crate) fn attach(ctx: &egui::Context) {
    UI.get_or_init(|| ctx.clone());
}

pub(crate) fn push(event: DeviceEvent) {
    let Ok(mut queue) = QUEUE.lock() else {
        return;
    };

    queue.push_back(event);
    drop(queue);

    repaint();
}

pub(crate) fn pop() -> Option<DeviceEvent> {
    QUEUE.lock().ok()?.pop_front()
}

pub(crate) fn set_covered(edges: EdgePixels, keyboard: u16) {
    KEYBOARD.store(keyboard, Ordering::Relaxed);
    let Ok(mut covered) = COVERED.lock() else {
        return;
    };

    *covered = edges;
    drop(covered);

    repaint();
}

pub(crate) fn covered() -> EdgePixels {
    COVERED.lock().map(|covered| *covered).unwrap_or_default()
}

pub(crate) fn keyboard() -> u16 {
    KEYBOARD.load(Ordering::Relaxed)
}

pub(crate) fn set_picture_in_picture(state: PictureInPicture) {
    let code = match state {
        PictureInPicture::Off => PIP_OFF,
        PictureInPicture::Ready => PIP_READY,
        PictureInPicture::Shown => PIP_SHOWN,
    };

    // Relaxed: the state is a single value that guards nothing else.
    PIP.store(code, Ordering::Relaxed);
    repaint();
}

pub(crate) fn picture_in_picture() -> PictureInPicture {
    match PIP.load(Ordering::Relaxed) {
        PIP_READY => PictureInPicture::Ready,
        PIP_SHOWN => PictureInPicture::Shown,
        _ => PictureInPicture::Off,
    }
}

pub(crate) fn set_player_wake(wake: Wake) {
    // A panic while the slot was held left either the old callback or the new one: both are whole.
    let mut slot = PLAYER_WAKE.lock().unwrap_or_else(PoisonError::into_inner);
    *slot = Some(wake);
}

pub(crate) fn wake_player() {
    let wake = PLAYER_WAKE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(wake) = wake.as_ref() {
        wake();
    }
}

fn repaint() {
    if let Some(ctx) = UI.get() {
        ctx.request_repaint();
    }
}
