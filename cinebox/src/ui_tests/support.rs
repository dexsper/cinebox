//! What the tests of single pages and of the whole app share.

use std::sync::Arc;

use cinebox_core::{CacheKey, CatalogItem, KIND_CARD, Store, StoreError, UiLanguage, media_cache_id};
use cinebox_plugins::Registry;
use egui::{Ui, Vec2, vec2};
use egui_kittest::Harness;

use super::dpad::Tv;
use super::sources::wait_until;
use crate::platform::{self, FontFiles, Host, NoDevice, Profile};
use crate::services::{Services, db_block_on};
use crate::theme::Theme;

/// What the app runs on.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Device {
    pub name: &'static str,

    pub profile: Profile,

    /// Of the screen, or of the window.
    pub size: Vec2,
}

pub(crate) const TV: Device = Device { name: "tv", profile: Profile::tv(), size: vec2(1_280.0, 720.0) };

pub(crate) const DESKTOP: Device = Device { name: "desktop", profile: Profile::desktop(), size: vec2(1_280.0, 800.0) };

pub(crate) const PHONE: Device = Device { name: "phone", profile: Profile::handheld(), size: vec2(390.0, 844.0) };

pub(crate) const PHONE_ON_ITS_SIDE: Device = Device { name: "phone on its side", size: vec2(844.0, 390.0), ..PHONE };

const SMALL_PHONE: Device = Device { name: "small phone", size: vec2(320.0, 568.0), ..PHONE };

/// Every kind of screen that a page is laid out for.
pub(crate) const DEVICES: [Device; 5] = [DESKTOP, TV, PHONE, SMALL_PHONE, PHONE_ON_ITS_SIDE];

/// The page that `show` draws, after its first frames.
pub(crate) fn page<S: 'static>(
    device: Device,
    state: S,
    mut show: impl FnMut(&mut Ui, &Theme, &mut S) + 'static,
) -> Harness<'static, S> {
    let Device { profile, size, .. } = device;
    let theme = Theme::dark().for_profile(profile);
    // The texts are looked up in the language that other tests change.
    let locale = crate::i18n::lock_locale();
    let mut has_fonts = false;

    let mut harness = Harness::builder().with_size(size).build_ui_state(
        move |ui, state| {
            let _held = &locale;

            // They only paint from the next frame on.
            if !has_fonts {
                let fonts = FontFiles::embedded();
                crate::theme::fonts::install(ui.ctx(), &fonts);
                platform::install(ui.ctx(), Host { profile, device: Arc::new(NoDevice), player: None, fonts });
                theme.apply(ui.ctx());
                has_fonts = true;
                return;
            }

            show(ui, &theme, state);
        },
        state,
    );

    harness.run_steps(3);
    harness
}

/// With an empty database and without a network.
pub(crate) fn offline_services() -> Services {
    Services::offline(Arc::new(db_block_on(Store::memory()).unwrap()))
}

/// Keeps what TMDB says of a title in `language`, as after it was asked.
pub(super) fn put_tmdb_card(db: &Store, language: UiLanguage, item: &CatalogItem) -> Result<(), StoreError> {
    let id = media_cache_id(item.kind, item.id);
    let key = CacheKey { language: language.tmdb_code(), kind: KIND_CARD, id: &id };

    db_block_on(db.put_json(key, item, &[]))
}

/// Opens the plugins of the app.
pub(super) fn open_plugins(tv: &mut Tv) -> Arc<Registry> {
    wait_until(tv, "the plugins", |tv| {
        let services = tv.app().services_mut();
        // The run before may still have the folder for a moment, and then this fails.
        services.plugins.open(&services.settings);

        services.plugins.registry().is_some()
    });

    Arc::clone(tv.app().services_mut().plugins.registry().unwrap())
}
