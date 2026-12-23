//! Settings, TorrServer: the server that streams torrents, whether it answers and how fast it is.

use egui::Ui;
use egui_async::Bind;
use egui_material_icons::icons::{ICON_CLOUD, ICON_NETWORK_PING};
use rust_i18n::t;

use super::catalog::CategoryId;
use super::category::{Entry, OnePage};
use super::controls::{Action, probe_row, speed_test_row};
use super::fields::{self, Field};
use super::speed::{self, SpeedMeter};
use crate::services::Services;
use crate::services::jobs::{self, JobError, TorrCtx};
use crate::services::settings_input::InputKind;
use crate::theme::Theme;

const FIELDS: &[Field] = &[
    Field::Text {
        label: "settings.url",
        hint: None,
        placeholder: "http://127.0.0.1:8090",
        kind: InputKind::Url,
        check: None,
        get: |settings| settings.torrserver.url.clone(),
        set: |settings, value| settings.torrserver.url = value,
    },
    Field::Text {
        label: "settings.username",
        hint: None,
        placeholder: "",
        kind: InputKind::Plain,
        check: None,
        get: |settings| settings.torrserver.username.clone(),
        set: |settings, value| settings.torrserver.username = value,
    },
    Field::Secret {
        label: "settings.password",
        hint: None,
        kind: InputKind::Raw,
        check: None,
        get: |settings| settings.torrserver.password.clone(),
        set: |settings, value| settings.torrserver.password = value,
    },
    Field::Toggle {
        label: "settings.save_torrents",
        hint: Some("settings.save_torrents_hint"),
        get: |settings| settings.torrserver.save_to_db,
        set: |settings, value| settings.torrserver.save_to_db = value,
        forced: None,
    },
    Field::Toggle {
        label: "settings.wait_preload",
        hint: Some("settings.wait_preload_hint"),
        get: |settings| settings.torrserver.wait_preload,
        set: |settings, value| settings.torrserver.wait_preload = value,
        forced: None,
    },
    Field::Toggle {
        label: "settings.save_position",
        hint: Some("settings.save_position_hint"),
        get: |settings| settings.torrserver.track_timecode,
        set: |settings, value| settings.torrserver.track_timecode = value,
        // Continuing elsewhere reads and writes positions on the server either way.
        forced: Some(|settings| settings.torrserver.sync_history),
    },
    Field::Toggle {
        label: "settings.continue_elsewhere",
        hint: Some("settings.continue_elsewhere_hint"),
        get: |settings| settings.torrserver.sync_history,
        set: |settings, value| settings.torrserver.sync_history = value,
        forced: None,
    },
];

pub(super) struct TorrServer {
    ping: Bind<String, JobError>,
    speed: Bind<(), JobError>,
    meter: SpeedMeter,
}

impl Default for TorrServer {
    fn default() -> Self {
        Self { ping: Bind::new(true), speed: Bind::new(true), meter: SpeedMeter::new() }
    }
}

impl OnePage for TorrServer {
    const ENTRY: Entry = Entry {
        id: CategoryId::TorrServer,
        key: "torrserver",
        title: "settings.torrserver",
        subtitle: "settings.torrserver_hint",
        icon: ICON_CLOUD,
    };

    fn body(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) {
        fields::show(ui, svc, theme, FIELDS);

        let torr = TorrCtx::from(&svc.settings);
        let action = Action { icon: ICON_NETWORK_PING, label: &t!("settings.ping") };
        probe_row(ui, theme, action, &mut self.ping, || jobs::ping_torrserver(torr));

        self.speed_row(ui, svc, theme);
    }
}

impl TorrServer {
    fn speed_row(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme) {
        let torr = TorrCtx::from(&svc.settings);
        let meter = self.meter.clone();
        let ctx = ui.ctx().clone();

        speed_test_row(ui, theme, &self.meter, &mut self.speed, move || speed::run(torr, meter, ctx));
    }
}
