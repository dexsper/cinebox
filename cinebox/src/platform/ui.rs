//! Where the platform meets egui: each frame's input and upkeep, and the
//! on-screen keyboard behind text fields.

pub(crate) mod text_input;

use egui::{Context, Key, RawInput};

use super::{DeviceEvent, Windowing, device, profile, take_covered_edges};

/// Before egui sees the frame's input: the OS Back becomes Escape, which
/// popups, fields and navigation already handle, and on-screen keyboard edits
/// wait for their field. Returns the device events the app itself acts on.
pub(crate) fn take_input(ctx: &Context, raw_input: &mut RawInput) -> Vec<DeviceEvent> {
    if profile(ctx).windowing == Windowing::System {
        back_is_escape(raw_input);
    }

    let device = device(ctx);
    let mut for_app = Vec::new();
    while let Some(event) = device.poll_event() {
        match event {
            DeviceEvent::Text(text) => text_input::feed(ctx, raw_input, text),
            DeviceEvent::Back => press_escape(raw_input),
            DeviceEvent::Media(_) | DeviceEvent::Speech(_) | DeviceEvent::SearchKey | DeviceEvent::File(_) => {
                for_app.push(event);
            }
        }
    }

    for_app
}

fn back_is_escape(raw_input: &mut RawInput) {
    for event in &mut raw_input.events {
        let egui::Event::Key { key, .. } = event else {
            continue;
        };

        if *key == Key::BrowserBack {
            *key = Key::Escape;
        }
    }
}

fn press_escape(raw_input: &mut RawInput) {
    for pressed in [true, false] {
        raw_input.events.push(egui::Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
    }
}

/// Per-frame upkeep before the app's own logic.
pub(crate) fn begin_frame(ctx: &Context) {
    if let Some(width) = profile(ctx).layout_width {
        fit_layout_width(ctx, width);
    }

    take_covered_edges(ctx);
}

/// After every widget of the frame is shown.
pub(crate) fn end_frame(ctx: &Context) {
    text_input::sync(ctx);
}

fn fit_layout_width(ctx: &Context, layout_points: f32) {
    let Some(native) = ctx.input(|i| i.viewport().native_pixels_per_point) else {
        return;
    };

    if native <= 0.0 {
        return;
    }

    let window_pixels = ctx.content_rect().width() * ctx.pixels_per_point();
    if window_pixels <= 0.0 {
        return;
    }

    let zoom = window_pixels / layout_points / native;
    if (ctx.zoom_factor() - zoom).abs() > 0.01 {
        ctx.set_zoom_factor(zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: Key, pressed: bool) -> egui::Event {
        egui::Event::Key { key, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE }
    }

    #[test]
    fn back_becomes_escape_both_ways() {
        let events = vec![key(Key::BrowserBack, true), key(Key::BrowserBack, false)];
        let mut raw = RawInput { events, ..Default::default() };

        back_is_escape(&mut raw);

        let all_escape = raw.events.iter().all(|event| {
            let egui::Event::Key { key, .. } = event else {
                return false;
            };

            *key == Key::Escape
        });
        assert!(all_escape);
    }
}
