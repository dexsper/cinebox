//! Settings, General: the language, the shelves of Home and how the app reaches the network.

use std::borrow::Cow;

use cinebox_core::{HomeRowId, Settings, UiLanguage};
use egui::Ui;
use egui_material_icons::icons::ICON_TUNE;
use rust_i18n::t;

use super::catalog::CategoryId;
use super::category::{Entry, OnePage};
use super::controls::{Labeled, select_row_with, visibility_chip_row};
use super::fields::{self, Field};
use crate::i18n::home_row_title;
use crate::services::Services;
use crate::services::settings_input::{InputKind, doh_url_ok};
use crate::theme::Theme;
use crate::widgets::combo::Choices;

const FIELDS: &[Field] = &[
    Field::Choice { id: "language", label: "filter.language", hint: None, choose: choose_language },
    Field::Choice { id: "home-rows", label: "settings.home_shelves", hint: None, choose: choose_home_rows },
    Field::Toggle {
        label: "settings.use_system_proxy",
        hint: Some("settings.use_system_proxy_hint"),
        get: |settings| settings.general.use_system_proxy,
        set: |settings, value| settings.general.use_system_proxy = value,
        forced: None,
    },
    Field::Toggle {
        label: "settings.dns_bypass",
        hint: Some("settings.dns_bypass_hint"),
        get: |settings| settings.general.dns_bypass,
        set: |settings, value| settings.general.dns_bypass = value,
        forced: None,
    },
    Field::Text {
        label: "settings.custom_doh_url",
        hint: Some("settings.custom_doh_url_hint"),
        placeholder: "https://dns.example.com/dns-query",
        kind: InputKind::Url,
        check: Some(check_doh_url),
        get: |settings| settings.general.custom_doh_url.clone(),
        set: |settings, value| settings.general.custom_doh_url = value,
    },
];

#[derive(Default)]
pub(super) struct General;

impl OnePage for General {
    const ENTRY: Entry = Entry {
        id: CategoryId::General,
        key: "general",
        title: "settings.general",
        subtitle: "settings.general_hint",
        icon: ICON_TUNE,
    };

    fn body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) {
        fields::show(ui, svc, theme, FIELDS);
    }
}

fn choose_language(ui: &mut Ui, theme: &Theme, field: Labeled<'_>, settings: &mut Settings) -> bool {
    let choices = Choices { options: UiLanguage::ALL, label: |language| language_label(language).into_owned() };
    select_row_with(ui, theme, field, &mut settings.general.language, choices)
}

fn language_label(language: UiLanguage) -> Cow<'static, str> {
    match language {
        UiLanguage::English => t!("lang.en"),
        UiLanguage::Russian => t!("lang.ru"),
        UiLanguage::Ukrainian => t!("lang.uk"),
    }
}

fn choose_home_rows(ui: &mut Ui, theme: &Theme, field: Labeled<'_>, settings: &mut Settings) -> bool {
    let choices = Choices { options: &HomeRowId::ALL, label: |row| home_row_title(row).into_owned() };
    visibility_chip_row(ui, theme, field, &mut settings.general.hidden_home_rows, choices)
}

fn check_doh_url(url: &str) -> Option<&'static str> {
    (!doh_url_ok(url)).then_some("settings.doh_needs_https")
}
