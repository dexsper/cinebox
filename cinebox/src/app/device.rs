//! Input from the device rather than the window: remote, voice, app focus.

use egui::Context;

use super::App;
use crate::platform::{self, DeviceEvent, MediaCommand, SpeechEvent};

impl App {
    /// Home button or another app on top: the film should not keep playing
    /// unseen. It goes on in a floating window if the OS has one for it.
    pub(super) fn pause_in_background(&mut self, ctx: &Context) {
        if !self.has_left_foreground(ctx) {
            return;
        }

        if !self.nav.current().is_player() {
            return;
        }

        if platform::device(ctx).picture_in_picture().can_float() {
            return;
        }

        self.player.pause(&self.services);
    }

    /// The window lost focus since the last frame.
    fn has_left_foreground(&mut self, ctx: &Context) -> bool {
        let is_focused = ctx.input(|i| i.viewport().focused) != Some(false);
        let has_left = self.foreground && !is_focused;
        self.foreground = is_focused;

        has_left
    }

    pub(super) fn handle_device_events(&mut self, ctx: &Context) {
        for event in std::mem::take(&mut self.device_events) {
            match event {
                DeviceEvent::Media(command) => self.media_command(command, ctx),
                DeviceEvent::Speech(speech) => self.voice_search(speech, ctx),
                DeviceEvent::SearchKey => self.search_bar.start_search(ctx),
                DeviceEvent::Forward => self.step_forward(ctx),
                DeviceEvent::File(pick) => self.services.picked_file = Some(pick),
                // Already turned into input for the focused field by `take_input`.
                DeviceEvent::Text(_) | DeviceEvent::Back => {}
            }
        }
    }

    fn media_command(&mut self, command: MediaCommand, ctx: &Context) {
        if self.nav.current().is_player() {
            self.player.apply(command, &mut self.services, ctx);
        }
    }

    fn voice_search(&mut self, speech: SpeechEvent, ctx: &Context) {
        let Some(action) = self.search_bar.on_speech(speech) else {
            return;
        };

        self.apply_nav(action, ctx.input(|i| i.time), ctx);
    }
}
