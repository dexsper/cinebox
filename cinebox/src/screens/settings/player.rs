//! Settings, Player: how a video is decoded and sounds, and what plays or is skipped by itself.

use std::borrow::Cow;

use cinebox_core::{DecodingMode, Settings};
use egui::Ui;
use egui_material_icons::icons::ICON_PLAY_CIRCLE;
use rust_i18n::t;

use super::catalog::CategoryId;
use super::category::{Entry, OnePage};
use super::controls::{Labeled, select_row_with};
use super::fields::{self, Field};
use crate::services::Services;
use crate::services::settings_input::InputKind;
use crate::theme::Theme;
use crate::widgets::combo::Choices;

const FIELDS: &[Field] = &[
    Field::When {
        visible: has_decoder_choice,
        field: &Field::Choice {
            id: "decoding",
            label: "settings.hardware_decoding",
            hint: Some("settings.hardware_decoding_hint"),
            choose: choose_decoding,
        },
    },
    Field::When {
        visible: is_decoding_custom,
        field: &Field::Text {
            label: "settings.hwdec",
            hint: Some("settings.hwdec_hint"),
            placeholder: "v4l2request",
            kind: InputKind::Key,
            check: None,
            get: |settings| settings.player.hwdec.clone(),
            set: |settings, value| settings.player.hwdec = value,
        },
    },
    Field::When {
        visible: is_decoding_custom,
        field: &Field::Text {
            label: "settings.hwdec_codecs",
            hint: Some("settings.hwdec_codecs_hint"),
            placeholder: "h264",
            kind: InputKind::Key,
            check: None,
            get: |settings| settings.player.hwdec_codecs.clone(),
            set: |settings, value| settings.player.hwdec_codecs = value,
        },
    },
    Field::When {
        visible: |svc| svc.player_features().loudnorm,
        field: &Field::Toggle {
            label: "settings.loudnorm",
            hint: Some("settings.loudnorm_hint"),
            get: |settings| settings.player.loudnorm,
            set: |settings, value| settings.player.loudnorm = value,
            forced: None,
        },
    },
    Field::Toggle {
        label: "settings.play_next",
        hint: None,
        get: |settings| settings.player.auto_next,
        set: |settings, value| settings.player.auto_next = value,
        forced: None,
    },
    Field::Toggle {
        label: "settings.skip_intro",
        hint: None,
        get: |settings| settings.player.skip_segments.intro,
        set: |settings, value| settings.player.skip_segments.intro = value,
        forced: None,
    },
    Field::Toggle {
        label: "settings.skip_recap",
        hint: None,
        get: |settings| settings.player.skip_segments.recap,
        set: |settings, value| settings.player.skip_segments.recap = value,
        forced: None,
    },
    Field::Toggle {
        label: "settings.skip_credits",
        hint: None,
        get: |settings| settings.player.skip_segments.credits,
        set: |settings, value| settings.player.skip_segments.credits = value,
        forced: None,
    },
    Field::Toggle {
        label: "settings.skip_preview",
        hint: None,
        get: |settings| settings.player.skip_segments.preview,
        set: |settings, value| settings.player.skip_segments.preview = value,
        forced: None,
    },
];

#[derive(Default)]
pub(super) struct Player;

impl OnePage for Player {
    const ENTRY: Entry = Entry {
        id: CategoryId::Player,
        key: "player",
        title: "settings.player",
        subtitle: "settings.player_hint",
        icon: ICON_PLAY_CIRCLE,
    };

    fn body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) {
        fields::show(ui, svc, theme, FIELDS);
    }
}

fn has_decoder_choice(svc: &Services) -> bool {
    svc.player_features().decoder_choice
}

fn is_decoding_custom(svc: &Services) -> bool {
    has_decoder_choice(svc) && svc.settings.player.decoding_mode() == DecodingMode::Custom
}

fn choose_decoding(ui: &mut Ui, theme: &Theme, field: Labeled<'_>, settings: &mut Settings) -> bool {
    let choices = Choices { options: DecodingMode::ALL, label: |mode| decoding_label(mode).into_owned() };
    let mut mode = settings.player.decoding_mode();

    if !select_row_with(ui, theme, field, &mut mode, choices) {
        return false;
    }

    settings.player.set_decoding_mode(mode);
    true
}

fn decoding_label(mode: DecodingMode) -> Cow<'static, str> {
    match mode {
        DecodingMode::Off => t!("settings.decoding_off"),
        DecodingMode::Auto => t!("settings.decoding_auto"),
        DecodingMode::Custom => t!("settings.decoding_custom"),
    }
}
