//! What the player finds out by itself about a title that was started from its card.

use egui_async::Bind;
use tracing::warn;

use super::{PlayerPhase, PlayerScreen};
use crate::screens::play::WatchCard;
use crate::services::settings_input::tmdb_key_problem;
use crate::services::{Services, jobs};

impl PlayerScreen {
    /// Call it once the link is asked for: nothing here holds that up.
    pub(super) fn look_up_card(&mut self, svc: &Services) {
        let Some(PlayerPhase::Preparing(preparing)) = &mut self.phase else { return };

        preparing.look_up_place(svc);

        let Some(media) = preparing.card.id().tmdb() else { return };

        let tmdb = tmdb_key_problem(&svc.settings).is_none().then(|| svc.tmdb_ctx());
        let language = svc.settings.general.language.tmdb_code();
        let mut details = Bind::new(true);
        details.request(jobs::known_media(tmdb, language, media, svc.db.clone()));

        self.details = Some(details);
    }

    /// The history and the lists get the title as TMDB has it, in place of what the card told.
    pub(super) fn poll_details(&mut self) {
        let Some(answer) = self.details.as_mut().and_then(Bind::take) else { return };

        self.details = None;

        let details = match answer {
            Ok(Some(details)) => details,
            Ok(None) => return,
            Err(error) => {
                warn!(%error, "no details of a title that was started from its card");
                return;
            }
        };

        let known = match &mut self.phase {
            Some(PlayerPhase::Preparing(preparing)) => &mut preparing.card,
            Some(PlayerPhase::Playing(state)) => &mut state.card,
            Some(PlayerPhase::Buffering(_)) | None => return,
        };

        *known = WatchCard::from_details(&details);
        self.session.forget_artwork();
    }
}
