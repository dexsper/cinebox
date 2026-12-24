//! Trailer picker modal on the media card.

use std::sync::Arc;

use cinebox_core::Trailer;
use egui::{Id, Margin, Modal, Vec2};
use egui_async::Bind;
use rust_i18n::t;
use tracing::warn;

use crate::app::nav::NavAction;
use crate::i18n::errors::UserError;
use crate::platform::{self, Compact};
use crate::screens::play::{PlayOrigin, PlayRequest, PlaySource, WatchCard};
use crate::services::Services;
use crate::services::jobs::{self, JobError};
use crate::theme::Theme;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::poster::Fit;
use crate::widgets::text;
use crate::widgets::{self, dialog, focus, media_row, scroll};

#[derive(Clone, Copy, PartialEq, Eq)]
enum TrailersPhase {
    List,
    Resolving,
    Failed,
}

pub(super) struct TrailersModal {
    open: bool,
    phase: TrailersPhase,
    items: Vec<Trailer>,
    card: Option<WatchCard>,
    backdrop_path: Option<String>,
    resolve: Bind<cinebox_youtube::Playback, JobError>,
    pending_key: Option<String>,
    pending_title: String,
    error: Option<UserError>,
    pending_play: Option<PlayRequest>,
    /// The trailer last started; focus goes back to it after the player.
    picked: Option<usize>,
}

impl Default for TrailersModal {
    fn default() -> Self {
        let mut resolve = Bind::new(true);
        resolve.set_abort(true);

        Self {
            open: false,
            phase: TrailersPhase::List,
            items: Vec::new(),
            card: None,
            backdrop_path: None,
            resolve,
            pending_key: None,
            pending_title: String::new(),
            error: None,
            pending_play: None,
            picked: None,
        }
    }
}

impl TrailersModal {
    pub(super) fn open(&mut self, card: WatchCard, backdrop_path: Option<String>, items: Vec<Trailer>) {
        if items.is_empty() {
            return;
        }

        self.open = true;
        self.phase = TrailersPhase::List;
        self.items = items;
        self.card = Some(card);
        self.backdrop_path = backdrop_path;
        self.pending_key = None;
        self.pending_title.clear();
        self.error = None;
        self.picked = None;
        self.resolve.clear();
    }

    pub(super) fn close(&mut self) -> bool {
        if !self.open {
            return false;
        }

        self.open = false;
        self.phase = TrailersPhase::List;
        self.error = None;
        self.pending_key = None;
        self.resolve.clear();
        true
    }

    pub(super) fn take_play(&mut self) -> Option<PlayRequest> {
        self.pending_play.take()
    }

    pub(super) fn poll(&mut self) {
        if self.phase != TrailersPhase::Resolving {
            return;
        }

        let Some(outcome) = self.resolve.take() else {
            return;
        };

        match outcome {
            Ok(play) => self.finish_play(play),
            Err(error) => {
                warn!(
                    %error,
                    key = self.pending_key.as_deref(),
                    "trailer resolve failed"
                );
                self.phase = TrailersPhase::Failed;
                self.error = Some(UserError::from(&error));
            }
        }
    }

    /// Draws the modal; `Some` when the viewer chose "Open settings" on a failure, which also closes it.
    pub(super) fn show(&mut self, ctx: &egui::Context, svc: &Services, theme: &Theme) -> Option<NavAction> {
        if !self.open {
            return None;
        }

        if self.phase == TrailersPhase::Resolving {
            ctx.request_repaint();
        }

        let compact = platform::compact(ctx);
        let frame_margin = modal_margin(ctx, compact);
        let size = modal_size(ctx, compact, frame_margin);
        let radius = if compact.is_some() { 0.0 } else { theme.radius_dialog };
        let (pick, error_choice, should_close) = {
            let mut pick = None;
            let mut error_choice = None;

            let items = &self.items;
            let picked = self.picked;
            let backdrop_path = self.backdrop_path.as_deref();

            let phase = self.phase;
            let error = self.error.as_ref();

            let modal = Modal::new(Id::new("media-trailers"))
                .backdrop_color(theme.overlay)
                .frame(dialog::frame(theme, frame_margin, radius))
                .show(ctx, |ui| {
                    ui.set_min_size(size);
                    ui.set_max_size(size);
                    dialog::heading(ui, theme, t!("media.trailers").as_ref());

                    match phase {
                        TrailersPhase::List => {
                            let list = TrailerList { backdrop_path, items, picked, compact };
                            pick = trailer_list(ui, &list, svc, theme);
                        }
                        TrailersPhase::Resolving => widgets::page_spinner(ui, theme),
                        TrailersPhase::Failed => {
                            let fallback = UserError::new(t!("common.failed"));
                            let error = error.unwrap_or(&fallback);
                            error_choice = error_page(ui, theme, error);
                        }
                    }
                });

            // Not `should_close`: Escape is the app's Back, which closes this itself.
            (pick, error_choice, modal.backdrop_response.clicked())
        };

        if should_close {
            self.close();
            return None;
        }

        if error_choice == Some(ErrorChoice::Retry) {
            self.retry_resolve(svc);
            return None;
        }

        if let Some(action) = error_choice.and_then(ErrorChoice::nav) {
            self.close();
            return Some(action);
        }

        let index = pick?;
        let trailer = self.items.get(index)?;
        let key = trailer.youtube_key.clone();
        let title = trailer.name.clone();

        self.picked = Some(index);
        self.start_resolve(svc, key, title);

        None
    }

    fn retry_resolve(&mut self, svc: &Services) {
        let Some(key) = self.pending_key.clone() else {
            return;
        };

        let title = self.pending_title.clone();
        self.start_resolve(svc, key, title);
    }

    fn start_resolve(&mut self, svc: &Services, key: String, title: String) {
        self.pending_key = Some(key.clone());
        self.pending_title = title;
        self.phase = TrailersPhase::Resolving;
        self.error = None;

        let net = jobs::net_config(&svc.settings);
        self.resolve.abort();
        self.resolve.clear();
        self.resolve.request(jobs::resolve_youtube(Arc::clone(&svc.youtube), key, net));
    }

    fn finish_play(&mut self, play: cinebox_youtube::Playback) {
        let Some(card) = self.card.clone() else {
            let _ = self.close();
            return;
        };

        let title = if self.pending_title.is_empty() { card.title().to_owned() } else { self.pending_title.clone() };

        self.pending_play = Some(PlayRequest {
            card,
            title,
            backdrop_path: self.backdrop_path.clone(),
            source: PlaySource::Youtube {
                video_url: play.video_url,
                audio_url: play.audio_url,
                http_header_fields: play.http_header_fields,
            },
            origin: PlayOrigin::Page,
        });

        // Still open under the player, so Back returns to the list.
        self.phase = TrailersPhase::List;
        self.pending_key = None;
    }
}

struct TrailerList<'a> {
    backdrop_path: Option<&'a str>,
    items: &'a [Trailer],
    /// The trailer picked before, which gets the focus back.
    picked: Option<usize>,
    compact: Option<Compact>,
}

fn cover_size(theme: &Theme, compact: Option<Compact>) -> Vec2 {
    let width = dialog::still_size(theme, compact).x;

    Vec2::new(width, width / COVER_ASPECT)
}

/// The index of the trailer picked this frame.
fn trailer_list(ui: &mut egui::Ui, list: &TrailerList<'_>, svc: &Services, theme: &Theme) -> Option<usize> {
    let &TrailerList { backdrop_path, items, picked, compact } = list;

    if items.is_empty() {
        widgets::empty_page(ui, theme, t!("common.failed").as_ref(), None);
        return None;
    }

    let cover = cover_size(theme, compact);
    let backdrop_url = cinebox_core::tmdb_image_url(backdrop_path, "w300");
    let mut pick = None;

    scroll::vertical(ui, "media-trailers-list", |ui| {
        ui.spacing_mut().item_spacing.y = 8.0;

        for (index, trailer) in items.iter().enumerate() {
            let row_id = ui.id().with(("media-trailer", index));
            let look = media_row::Look { id: row_id, still: cover, fit: Fit::Stretch, is_selected: false };
            let still = || {
                let backdrop = || svc.images.slot(backdrop_url.as_deref());

                svc.images.slot(Some(trailer.thumbnail_url().as_str())).or_else(backdrop)
            };

            let response = media_row::show(ui, theme, look, still, |ui| {
                ui.label(text::plain(&trailer.name, theme.text_section, theme.title));
            });

            if picked == Some(index) {
                focus::prefer(&response);
            }

            if response.clicked() {
                pick = Some(index);
            }
        }
    });

    pick
}

/// On a phone the list fills the screen; its content keeps clear of the system bars and the cutout.
fn modal_margin(ctx: &egui::Context, compact: Option<Compact>) -> Margin {
    if compact.is_none() {
        return Margin::same(dialog::MARGIN);
    }

    platform::edge_inset(ctx) + COMPACT_PAD
}

fn modal_size(ctx: &egui::Context, compact: Option<Compact>, margin: Margin) -> Vec2 {
    let screen = ctx.content_rect().size();
    if compact.is_none() {
        return dialog::size(screen);
    }

    screen - margin.sum()
}

/// Around the full-screen list on a phone.
const COMPACT_PAD: i8 = 16;
const COVER_ASPECT: f32 = 16.0 / 9.0;

#[cfg(test)]
mod tests {
    use cinebox_core::{CatalogItem, MediaKind, Section, TmdbId};

    use super::*;

    #[test]
    fn open_ignores_empty_list() {
        let mut modal = TrailersModal::default();
        let item = CatalogItem {
            id: TmdbId::new(1),
            kind: MediaKind::Movie,
            title: String::from("Movie"),
            year: None,
            vote: None,
            poster_path: None,
        };
        modal.open(WatchCard::Tmdb { item, section: Section::Movies }, None, Vec::new());

        assert!(!modal.open);
    }
}
