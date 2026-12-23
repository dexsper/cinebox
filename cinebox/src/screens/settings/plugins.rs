//! Settings of plugins: the list, a page for each, and what the user agrees to before one is installed.

mod consent;
mod details;
mod list;
mod parts;

use std::mem;
use std::sync::Arc;
use std::time::Duration;

use cinebox_plugins::{Candidate, Language, MAX_ARCHIVE_BYTES, PluginId, Registry, SettingValue, UpdateCheck};
use egui::{Context, Id, Ui};
use egui_async::Bind;
use egui_material_icons::icons::ICON_EXTENSION;
use rust_i18n::t;

use super::catalog::CategoryId;
use super::category::{Category, Entry, page};
use crate::app::nav::NavAction;
use crate::i18n::errors::UserError;
use crate::platform::{self, FilePick, FileRequest};
use crate::services::Services;
use crate::services::jobs::JobError;
use crate::services::plugins::{self, Access, Addition, Change};
use crate::theme::Theme;
use consent::Consent;
use parts::Notice;

const ENTRY: Entry = Entry {
    id: CategoryId::Plugins,
    key: "plugins",
    title: "settings.plugins",
    subtitle: "settings.plugins_hint",
    icon: ICON_EXTENSION,
};
const FILE_EXTENSIONS: &[&str] = &["ts", "js", "zip"];
/// How long a change may take before the page says that it goes on.
const CHANGE_PATIENCE: Duration = Duration::from_millis(400);

/// Everything under Settings, Plugins.
pub(super) struct PluginPages {
    /// Pages opened over the list, the one on screen last.
    pages: Vec<Page>,
    /// The plugin whose page was left for the list; its row takes the D-pad back.
    left: Option<PluginId>,
    link: String,
    notice: Option<Notice>,
    is_file_awaited: bool,
    /// Waits for the plugins to open, or for what has begun before it.
    addition: Option<Addition>,
    look: Bind<Box<Candidate>, JobError>,
    change: Bind<Landing, JobError>,
    /// Whether the user is still on the page that asked for the change. If not, its end is nobody's business.
    is_change_awaited: bool,
    update: Bind<UpdateCheck, JobError>,
    action: Bind<(), JobError>,
}

#[derive(Debug)]
enum Page {
    Plugin(PluginId),
    Consent(Consent),
    Removal(PluginId),
}

/// What is on screen once a change is done.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Landing {
    Stay,
    List,
    Plugin(PluginId),
}

/// What the user asked for on a page.
#[derive(Debug)]
enum Step {
    Back,
    Open(Page),
    /// Open the plugins again after a failure.
    Reopen,
    Look(String),
    PickFile,
    /// The user agrees to what the page on top describes.
    Accept,
    Change(Change),
    CheckUpdate(PluginId),
    Set {
        plugin: PluginId,
        key: String,
        value: SettingValue,
    },
    Run {
        plugin: PluginId,
        setting: String,
    },
}

impl Default for PluginPages {
    fn default() -> Self {
        Self {
            pages: Vec::new(),
            left: None,
            link: String::new(),
            notice: None,
            is_file_awaited: false,
            addition: None,
            look: Bind::new(true),
            change: Bind::new(true),
            is_change_awaited: false,
            update: Bind::new(true),
            action: Bind::new(true),
        }
    }
}

impl Category for PluginPages {
    fn entry(&self) -> Entry {
        ENTRY
    }

    fn ui(&mut self, ui: &mut Ui, svc: &mut Services, theme: &Theme) -> Option<NavAction> {
        if let Some(pick) = svc.picked_file.take() {
            self.on_file(pick);
        }

        self.take_outcomes();
        self.leave_missing(svc);

        let language = plugins::language(svc.settings.general.language);
        let title = self.title(svc, language);

        page(ui, theme, self.page_id(), &title, |ui| {
            let steps = self.paint(ui, svc, theme, language);
            let action = self.act_on(steps, svc, ui.ctx());
            self.look_at_addition(svc);

            action
        })
    }

    fn on_back(&mut self) -> bool {
        let Some(page) = self.pages.pop() else {
            // What has begun is carried out, but nobody is told how it ended.
            *self = Self::default();
            return false;
        };

        if let Page::Plugin(plugin) = page {
            self.left = Some(plugin);
        }

        self.forget_outcomes();
        true
    }
}

impl PluginPages {
    fn on_file(&mut self, pick: FilePick) {
        // The user has left the plugins in the meantime.
        if !mem::take(&mut self.is_file_awaited) {
            return;
        }

        match pick {
            FilePick::Picked { name, contents } => self.add(Addition::File { name, contents }),
            FilePick::Cancelled => {}
            FilePick::TooBig => self.fail(UserError::new(t!("error.plugin_too_big"))),
            FilePick::Failed(reason) => {
                let error = UserError { detail: Some(reason), ..UserError::new(t!("error.plugin_file")) };
                self.fail(error);
            }
        }
    }

    fn page_id(&self) -> Id {
        match self.pages.last() {
            Some(Page::Plugin(plugin)) => Id::new(("plugin", plugin.as_str())),
            Some(Page::Consent(_)) => Id::new("plugin-consent"),
            Some(Page::Removal(_)) => Id::new("plugin-removal"),
            None => Id::new(ENTRY.key),
        }
    }

    fn title(&self, svc: &Services, language: Language) -> String {
        match self.pages.last() {
            Some(Page::Plugin(plugin)) => {
                let installed = svc.plugins.registry().and_then(|registry| registry.plugin(plugin));
                installed.map_or_else(String::new, |installed| installed.manifest().name.get(language).to_owned())
            }
            Some(Page::Consent(consent)) => consent.title(),
            Some(Page::Removal(_)) => t!("plugins.removal").into_owned(),
            None => t!("settings.plugins").into_owned(),
        }
    }

    fn paint(&mut self, ui: &mut Ui, svc: &Services, theme: &Theme, language: Language) -> Vec<Step> {
        let busy = self.busy(ui);
        let status = parts::Status { busy: busy.as_deref(), notice: self.notice.as_ref() };
        let installed = |plugin: &PluginId| svc.plugins.registry().and_then(|registry| registry.plugin(plugin));

        let step = match self.pages.last_mut() {
            Some(Page::Plugin(plugin)) => {
                let Some(installed) = installed(plugin) else { return Vec::new() };

                return details::ui(ui, theme, status, details::Shown { installed: &installed, language });
            }
            Some(Page::Consent(consent)) => consent::ui(ui, theme, status, consent, language),
            Some(Page::Removal(plugin)) => {
                let Some(installed) = installed(plugin) else { return Vec::new() };

                details::removal(ui, theme, status, details::Shown { installed: &installed, language })
            }
            None => {
                let left = self.left.as_ref();
                let access = svc.plugins.access();
                let is_adding = self.addition.is_some();
                list::ui(ui, theme, status, list::Shown { access, is_adding, link: &mut self.link, left, language })
            }
        };

        step.into_iter().collect()
    }

    /// Stops at the first step that fails, since the next one counts on it. Returns what is left for the app to do.
    fn act_on(&mut self, steps: Vec<Step>, svc: &mut Services, ctx: &Context) -> Option<NavAction> {
        let mut action = None;

        for step in steps {
            match self.act(step, svc, ctx) {
                Ok(next) => action = action.or(next),
                Err(error) => {
                    self.fail(error);
                    break;
                }
            }
        }

        action
    }

    fn act(&mut self, step: Step, svc: &mut Services, ctx: &Context) -> Result<Option<NavAction>, UserError> {
        match step {
            Step::Back => return Ok(Some(NavAction::GoBack)),
            Step::Open(page) => self.open(page),
            Step::Reopen => svc.plugins.open(&svc.settings),
            Step::PickFile => {
                self.forget_outcomes();
                self.is_file_awaited = true;
                platform::device(ctx).pick_file(&file_request());
            }
            Step::Set { plugin, key, value } => {
                self.notice = None;
                svc.plugins.set_setting(&plugin, &key, value).map_err(|error| UserError::from(&error))?;
            }
            Step::Look(link) => {
                if !self.is_working() {
                    self.add(Addition::Link(link));
                }
            }
            Step::Accept | Step::Change(_) | Step::CheckUpdate(_) | Step::Run { .. } => {
                if let Some(registry) = svc.plugins.registry() {
                    self.start(step, registry);
                }
            }
        }

        Ok(None)
    }

    fn add(&mut self, addition: Addition) {
        self.look.clear();
        self.notice = None;
        self.addition = Some(addition);
    }

    /// Begins to look at what the user wants to add once nothing else goes on. The first plugin opens the registry.
    fn look_at_addition(&mut self, svc: &mut Services) {
        if self.addition.is_none() || self.has_job() {
            return;
        }

        match svc.plugins.access() {
            Access::Closed => svc.plugins.open(&svc.settings),
            Access::Opening(_) => {}
            // The list says what is wrong, and the link is still in its field.
            Access::Failed(_) => self.addition = None,
            Access::Open(registry) => {
                if let Some(addition) = self.addition.take() {
                    self.look.refresh(plugins::look_at(Arc::clone(registry), addition));
                }
            }
        }
    }

    /// Begins what takes a while.
    fn start(&mut self, step: Step, registry: &Arc<Registry>) {
        // A button of the plugin may hang, and then the user has to be able to stop the plugin.
        if matches!(step, Step::Change(Change::TurnOff(_) | Change::Remove(_))) {
            self.action.clear();
        }

        // One thing at a time: a second change would meet a plugin that is not what the user saw.
        if self.is_working() {
            return;
        }

        self.notice = None;
        let registry = Arc::clone(registry);

        match step {
            Step::CheckUpdate(plugin) => self.update.refresh(plugins::check_update(registry, plugin)),
            Step::Run { plugin, setting } => self.action.refresh(plugins::run_action(registry, plugin, setting)),
            Step::Change(change) => self.begin_change(registry, change),
            Step::Accept => {
                if let Some(Page::Consent(consent)) = self.pages.pop() {
                    self.begin_change(registry, consent.into_change());
                }
            }
            Step::Back | Step::Open(_) | Step::Reopen | Step::Look(_) | Step::PickFile | Step::Set { .. } => {}
        }
    }

    fn begin_change(&mut self, registry: Arc<Registry>, change: Change) {
        let landing = Landing::after(&change);
        self.is_change_awaited = true;

        self.change.refresh(async move {
            plugins::change(registry, change).await?;

            Ok(landing)
        });
    }

    fn open(&mut self, page: Page) {
        self.forget_outcomes();
        self.pages.push(page);
    }

    fn fail(&mut self, error: UserError) {
        self.notice = Some(Notice::Failed(error));
    }

    /// What was said on one page does not follow the user to another.
    fn forget_outcomes(&mut self) {
        self.notice = None;
        self.addition = None;
        self.is_change_awaited = false;
        self.look.clear();
        self.update.clear();
        self.action.clear();
    }

    fn take_outcomes(&mut self) {
        match self.look.take() {
            Some(Ok(candidate)) => self.open(Page::Consent(Consent::to_install(candidate))),
            Some(Err(error)) => self.fail(UserError::from(&error)),
            None => {}
        }

        match self.change.take().filter(|_| self.is_change_awaited) {
            Some(Ok(landing)) => self.land(landing),
            Some(Err(error)) => self.fail(UserError::from(&error)),
            None => {}
        }

        match self.update.take() {
            Some(Ok(check)) => self.notice = Some(Notice::Checked(check)),
            Some(Err(error)) => self.fail(UserError::from(&error)),
            None => {}
        }

        match self.action.take() {
            Some(Ok(())) => self.notice = Some(Notice::Done),
            Some(Err(error)) => self.fail(UserError::from(&error)),
            None => {}
        }
    }

    fn land(&mut self, landing: Landing) {
        match landing {
            Landing::Stay => {}
            Landing::List => self.pages.clear(),
            Landing::Plugin(plugin) => {
                self.link.clear();
                self.pages = vec![Page::Plugin(plugin)];
            }
        }
    }

    /// Closes the pages of plugins that are not installed any more.
    fn leave_missing(&mut self, svc: &Services) {
        let Some(registry) = svc.plugins.registry() else {
            self.pages.clear();
            return;
        };

        self.pages.retain(|page| match page {
            Page::Plugin(plugin) | Page::Removal(plugin) => registry.plugin(plugin).is_some(),
            Page::Consent(_) => true,
        });
    }

    fn is_working(&mut self) -> bool {
        self.addition.is_some() || self.has_job()
    }

    fn has_job(&mut self) -> bool {
        let is_asking = self.look.is_pending() || self.update.is_pending();

        is_asking || self.change.is_pending() || self.action.is_pending()
    }

    /// What the user waits for.
    fn busy(&mut self, ui: &Ui) -> Option<String> {
        if self.addition.is_some() || self.look.is_pending() {
            return Some(t!("plugins.loading").into_owned());
        }

        if self.update.is_pending() {
            return Some(t!("plugins.checking").into_owned());
        }

        if self.action.is_pending() {
            return Some(t!("plugins.running").into_owned());
        }

        if !self.change.is_pending() {
            return None;
        }

        // Most changes take a moment, and a line that comes and goes would make the page jump.
        let waited = ui.input(|input| input.time) - self.change.get_start_time();
        let left = CHANGE_PATIENCE.as_secs_f64() - waited;

        if left > 0.0 {
            ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
            return None;
        }

        Some(t!("plugins.changing").into_owned())
    }
}

impl Landing {
    fn after(change: &Change) -> Self {
        match change {
            Change::TurnOn(_) | Change::TurnOff(_) => Self::Stay,
            Change::Remove(_) => Self::List,
            Change::Install { candidate, .. } => Self::Plugin(candidate.manifest().id.clone()),
            Change::Update { plugin, .. } => Self::Plugin(plugin.clone()),
        }
    }
}

fn file_request() -> FileRequest {
    let name = t!("plugins.file_kind").into_owned();

    FileRequest { name, extensions: FILE_EXTENSIONS, max_bytes: MAX_ARCHIVE_BYTES }
}
