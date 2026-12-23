//! Settings, Parser: where torrents are searched, and a check of it.

use cinebox_core::{ParserKind, QualityBand, Settings};
use egui::Ui;
use egui_async::Bind;
use egui_material_icons::icons::ICON_SEARCH;
use rust_i18n::t;

use super::catalog::CategoryId;
use super::category::{Entry, OnePage};
use super::controls::{Action, Labeled, multiselect_chip_row, probe_row, select_row};
use super::fields::{self, Field};
use crate::services::Services;
use crate::services::jobs::{self, JobError, ParserCtx};
use crate::services::settings_input::InputKind;
use crate::theme::Theme;
use crate::widgets::combo::Choices;

const FIELDS: &[Field] = &[
    Field::Choice { id: "parser-kind", label: "settings.parser_type", hint: None, choose: choose_kind },
    Field::Text {
        label: "settings.url",
        hint: None,
        placeholder: "http://127.0.0.1:9117",
        kind: InputKind::Url,
        check: None,
        get: |settings| settings.parser.url.clone(),
        set: |settings, value| settings.parser.url = value,
    },
    Field::Secret {
        label: "settings.api_key",
        hint: None,
        kind: InputKind::Key,
        check: None,
        get: |settings| settings.parser.api_key.clone(),
        set: |settings, value| settings.parser.api_key = value,
    },
    Field::Choice { id: "parser-quality", label: "settings.default_quality", hint: None, choose: choose_quality },
];

pub(super) struct Parser {
    check: Bind<String, JobError>,
}

impl Default for Parser {
    fn default() -> Self {
        Self { check: Bind::new(true) }
    }
}

impl OnePage for Parser {
    const ENTRY: Entry = Entry {
        id: CategoryId::Parser,
        key: "parser",
        title: "settings.parser",
        subtitle: "settings.parser_hint",
        icon: ICON_SEARCH,
    };

    fn body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) {
        fields::show(ui, svc, theme, FIELDS);

        let parser = ParserCtx::from(&svc.settings);
        let action = Action { icon: ICON_SEARCH, label: &t!("settings.test_parser") };
        probe_row(ui, theme, action, &mut self.check, || jobs::ping_parser(parser));
    }
}

fn choose_kind(ui: &mut Ui, theme: &Theme, field: Labeled<'_>, settings: &mut Settings) -> bool {
    select_row(ui, theme, field, &mut settings.parser.kind, ParserKind::ALL)
}

fn choose_quality(ui: &mut Ui, theme: &Theme, field: Labeled<'_>, settings: &mut Settings) -> bool {
    let choices = Choices { options: QualityBand::ALL, label: |band: QualityBand| band.label().to_owned() };
    multiselect_chip_row(ui, theme, field, &mut settings.parser.default_quality, choices)
}
