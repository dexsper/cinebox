//! What the menu lists: the app's own entries, then the sections of plugins. The side rail and the phone's Sections menu
//! show the same rows.
//!
//! egui keeps the list, as it keeps the focus and the scroll offsets: besides the two menus, Back asks for it. The rows
//! of plugins are made anew of `Plugins::sections` whenever those change.

mod row;

use std::borrow::Cow;
use std::sync::Arc;

use cinebox_core::Section;
use egui::{Color32, Context, Id, Rangef, Rect, Sense, Ui, UiBuilder, vec2};
use egui_material_icons::icons::{ICON_AUTO_AWESOME, ICON_BOOKMARKS, ICON_HOME, ICON_LIVE_TV, ICON_MOVIE, ICON_TOYS};
use rust_i18n::t;

use crate::app::nav::RailEntry;
use crate::app::pages::{PageId, Pages};
use crate::services::plugins::SectionEntry;
use crate::widgets::icon::{Icon, PLUGIN_ICON};
use crate::widgets::scroll;

pub(crate) use row::{ACCENT_LEN, ACCENT_W, Button, Look, item_fill, paint, paint_button};

/// Between two rows. A rule takes three of these more.
pub(crate) const GAP: f32 = 4.0;
/// With fewer sections than this a plugin needs no group.
const GROUP_FROM: usize = 2;

/// A line of the menu: an entry, or the header of a plugin's group.
#[derive(Debug)]
pub(crate) struct Row {
    pub id: Id,

    /// A rule sets it apart from the rows above.
    pub has_rule: bool,

    content: Content,

    /// The header that hides the row while its group is closed.
    header: Option<Id>,
}

#[derive(Debug)]
enum Content {
    Home,

    Section(Section),

    Library,

    PluginSection {
        page: PageId,
        title: String,
        icon: Option<String>,
    },

    /// The header of a plugin with several sections.
    Plugin {
        name: String,
    },
}

/// The menu as it is now. Cheap to clone.
#[derive(Debug, Clone)]
pub(crate) struct Menu {
    rows: Arc<[Row]>,

    /// The headers of the open groups.
    open: Vec<Id>,

    /// The header of the group that a press has opened since the menu was shown last.
    just_opened: Option<Id>,

    /// The entry on screen that its group was opened for, with the header. The user may have closed the group since.
    followed: Option<(Id, Id)>,
}

/// Where a row goes: see [`place`].
#[derive(Debug, Clone, Copy)]
pub(crate) struct Placed<'menu> {
    pub row: &'menu Row,

    pub top: f32,

    /// The y of the rule above the row.
    pub rule: Option<f32>,
}

/// Where the row of an entry is: see [`uncover`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Uncovered {
    InView(Id),

    /// Its group was closed until now: the row is there from the next frame on.
    NextFrame(Id),
}

impl Row {
    fn own(content: Content) -> Self {
        let entry = content.entry();

        Self { id: row_id(entry), has_rule: entry == Some(RailEntry::Library), content, header: None }
    }

    /// `None` for the header of a group.
    #[must_use]
    pub(crate) fn entry(&self) -> Option<RailEntry> {
        self.content.entry()
    }

    #[must_use]
    pub(crate) fn title(&self) -> Cow<'_, str> {
        match &self.content {
            Content::Home => t!("rail.home"),
            Content::Section(section) => crate::i18n::section_title(*section),
            Content::Library => t!("rail.library"),
            Content::PluginSection { title, .. } => Cow::Borrowed(title),
            Content::Plugin { name } => Cow::Borrowed(name),
        }
    }

    #[must_use]
    pub(crate) fn icon(&self) -> Icon<'_> {
        match &self.content {
            Content::Home => Icon::Known(ICON_HOME),
            Content::Section(Section::Movies) => Icon::Known(ICON_MOVIE),
            Content::Section(Section::Cartoons) => Icon::Known(ICON_TOYS),
            Content::Section(Section::Tv) => Icon::Known(ICON_LIVE_TV),
            Content::Section(Section::Anime) => Icon::Known(ICON_AUTO_AWESOME),
            Content::Library => Icon::Known(ICON_BOOKMARKS),
            Content::PluginSection { icon, .. } => icon.as_deref().map_or(Icon::Known(PLUGIN_ICON), Icon::Named),
            Content::Plugin { .. } => Icon::Known(PLUGIN_ICON),
        }
    }

    #[must_use]
    pub(crate) fn is_header(&self) -> bool {
        self.entry().is_none()
    }

    /// Not one of the app's own, which are always there and above those of plugins.
    #[must_use]
    pub(crate) fn is_of_plugin(&self) -> bool {
        matches!(self.content, Content::PluginSection { .. } | Content::Plugin { .. })
    }

    #[must_use]
    pub(crate) fn is_nested(&self) -> bool {
        self.header.is_some()
    }
}

impl Content {
    fn entry(&self) -> Option<RailEntry> {
        match self {
            Self::Home => Some(RailEntry::Home),
            Self::Section(section) => Some(RailEntry::Section(*section)),
            Self::Library => Some(RailEntry::Library),
            Self::PluginSection { page, .. } => Some(RailEntry::Plugin(*page)),
            Self::Plugin { .. } => None,
        }
    }
}

impl Menu {
    /// Every row that no closed group hides, from top to bottom.
    pub(crate) fn rows(&self) -> impl Iterator<Item = &Row> {
        self.rows.iter().filter(|row| self.hiding(row).is_none())
    }

    #[must_use]
    pub(crate) fn is_open(&self, header: Id) -> bool {
        self.open.contains(&header)
    }

    /// Also a row in a closed group. `None` for an entry the menu does not have, such as the section of a plugin that
    /// was turned off.
    #[must_use]
    pub(crate) fn row(&self, entry: RailEntry) -> Option<&Row> {
        self.rows.iter().find(|row| row.entry() == Some(entry))
    }

    /// Whether `id` is a row, one in a closed group included.
    #[must_use]
    pub(crate) fn has(&self, id: Id) -> bool {
        self.rows.iter().any(|row| row.id == id)
    }

    /// The row to mark while `active` is on screen: its own, or the header of the closed group it is in.
    #[must_use]
    pub(crate) fn current(&self, active: Option<RailEntry>) -> Option<Id> {
        let row = self.row(active?)?;

        Some(self.hiding(row).unwrap_or(row.id))
    }

    /// The header of the closed group that hides the row `id`.
    #[must_use]
    pub(crate) fn header_hiding(&self, id: Id) -> Option<Id> {
        let row = self.rows.iter().find(|row| row.id == id)?;

        self.hiding(row)
    }

    fn hiding(&self, row: &Row) -> Option<Id> {
        row.header.filter(|header| !self.is_open(*header))
    }

    fn open(&mut self, header: Id) {
        if !self.is_open(header) {
            self.open.push(header);
        }
    }

    fn toggle(&mut self, header: Id) {
        if self.is_open(header) {
            self.open.retain(|open| *open != header);
            self.just_opened = None;
            return;
        }

        self.open.push(header);
        self.just_opened = Some(header);
    }

    /// Opens the group of `active` once it comes on screen, or once it gets into a group.
    fn follow(&mut self, active: Option<RailEntry>) {
        let row = active.and_then(|entry| self.row(entry));
        let followed = row.and_then(|row| Some((row.id, row.header?)));

        if self.followed == followed {
            return;
        }

        self.followed = followed;

        if let Some((_, header)) = followed {
            self.open(header);
        }
    }
}

impl Default for Menu {
    /// Without plugins.
    fn default() -> Self {
        Self { rows: own_rows().collect(), open: Vec::new(), just_opened: None, followed: None }
    }
}

fn own_rows() -> impl Iterator<Item = Row> {
    let sections = Section::ALL.into_iter().map(Content::Section);
    let contents = std::iter::once(Content::Home).chain(sections).chain([Content::Library]);

    contents.map(Row::own)
}

/// The rows of one plugin. `sections` has at least one.
fn plugin_rows(sections: &[SectionEntry], pages: &mut Pages) -> Vec<Row> {
    let mut rows = Vec::with_capacity(sections.len() + 1);
    let grouped = sections.first().filter(|_| sections.len() >= GROUP_FROM);

    if let Some(first) = grouped {
        let id = Id::new(("cinebox-menu-group", first.id.plugin.as_str()));
        rows.push(Row {
            id,
            has_rule: false,
            content: Content::Plugin { name: first.plugin_name.clone() },
            header: None,
        });
    }

    let header = rows.first().map(|row| row.id);

    for section in sections {
        let page = pages.number(&section.id);
        let content = Content::PluginSection { page, title: section.title.clone(), icon: section.icon.clone() };
        rows.push(Row { header, ..Row::own(content) });
    }

    rows
}

fn with_menu<R>(ctx: &Context, use_it: impl FnOnce(&mut Menu) -> R) -> R {
    let id = Id::new("cinebox-menu-state");

    ctx.data_mut(|data| use_it(data.get_temp_mut_or_default::<Menu>(id)))
}

/// Puts the sections of plugins below the app's own entries. Those of one plugin stand side by side in `sections`. An
/// open group stays open.
pub(crate) fn list_plugins(ctx: &Context, sections: &[SectionEntry], pages: &mut Pages) {
    let by_plugin = sections.chunk_by(|left, right| left.id.plugin == right.id.plugin);
    let mut added: Vec<_> = by_plugin.flat_map(|own| plugin_rows(own, pages)).collect();

    // Below My lists, so that nothing the user knows moves.
    if let Some(first) = added.first_mut() {
        first.has_rule = true;
    }

    let rows = own_rows().chain(added).collect();

    with_menu(ctx, |menu| menu.rows = rows);
}

/// The menu while `active` is on screen. Its group opens when it gets there.
#[must_use]
pub(crate) fn follow(ctx: &Context, active: Option<RailEntry>) -> Menu {
    with_menu(ctx, |menu| {
        menu.follow(active);
        let shown = menu.clone();
        menu.just_opened = None;

        shown
    })
}

/// Opens the group `entry` is in. `None` when the menu has no such entry.
pub(crate) fn uncover(ctx: &Context, entry: RailEntry) -> Option<Uncovered> {
    with_menu(ctx, |menu| {
        let row = menu.row(entry)?;
        let id = row.id;

        let Some(header) = menu.hiding(row) else { return Some(Uncovered::InView(id)) };

        menu.open(header);

        Some(Uncovered::NextFrame(id))
    })
}

/// The row that leads to `entry`, whether the menu has it now or not.
#[must_use]
pub(crate) fn row_id(entry: Option<RailEntry>) -> Id {
    Id::new(("cinebox-menu", entry))
}

/// [`Menu::has`] for who does not hold the menu.
#[must_use]
pub(crate) fn has_row(ctx: &Context, id: Id) -> bool {
    with_menu(ctx, |menu| menu.has(id))
}

/// What a press on `row` asks for: the entry to go to. A header opens or closes its group instead.
pub(crate) fn press(ctx: &Context, row: &Row) -> Option<RailEntry> {
    let entry = row.entry();

    if entry.is_none() {
        with_menu(ctx, |menu| menu.toggle(row.id));
        ctx.request_repaint();
    }

    entry
}

/// Puts rows `row_h` tall one below another, the first at `top`.
pub(crate) fn place<'menu>(
    rows: impl Iterator<Item = &'menu Row>,
    top: f32,
    row_h: f32,
) -> impl Iterator<Item = Placed<'menu>> {
    let mut next = top;

    rows.map(move |row| {
        let rule = row.has_rule.then_some(next + GAP);

        if row.has_rule {
            next += GAP * 3.0;
        }

        let placed = Placed { row, top: next, rule };
        next += row_h + GAP;

        placed
    })
}

/// How tall the rows are together.
#[must_use]
pub(crate) fn height<'menu>(rows: impl Iterator<Item = &'menu Row>, row_h: f32) -> f32 {
    place(rows, 0.0, row_h).last().map_or(0.0, |last| last.top + row_h)
}

/// Scrolls to the rows of the group that was just opened, for its header may have been the last thing in view. `rows`
/// are all of the menu.
pub(crate) fn reveal_opened<'menu>(ui: &Ui, menu: &Menu, rows: impl Iterator<Item = Placed<'menu>>, row_h: f32) {
    let Some(header) = menu.just_opened else { return };

    let group = rows.filter(|placed| placed.row.id == header || placed.row.header == Some(header));
    let spans = group.map(|placed| Rangef::new(placed.top, placed.top + row_h));
    let Some(span) = spans.reduce(|first, last| Rangef::new(first.min, last.max)) else { return };

    ui.scroll_to_rect(Rect::from_x_y_ranges(ui.max_rect().x_range(), span), None);
}

/// Shows content `height` tall in `room`. Only what does not fit there scrolls. `add` gets the place of the content.
/// `fill` is what the menu is painted on, for the fade at the end of the room.
pub(crate) fn fit<R>(
    ui: &mut Ui,
    room: Rect,
    height: f32,
    fill: Color32,
    add: impl FnOnce(&Ui, Rect) -> Option<R>,
) -> Option<R> {
    if height <= room.height() {
        return add(ui, room);
    }

    let mut out = None;

    ui.scope_builder(UiBuilder::new().id_salt("cinebox-menu-scroll").max_rect(room), |ui| {
        ui.visuals_mut().panel_fill = fill;

        scroll::vertical(ui, "rows", |ui| {
            let (content, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            out = add(ui, content);
        });
    });

    out
}

#[cfg(test)]
mod tests {
    use cinebox_plugins::{PluginId, SectionId};

    use super::*;

    fn section(plugin: &str, title: &str) -> SectionEntry {
        let plugin_id = PluginId::parse(&format!("com.example.{plugin}")).unwrap();

        SectionEntry {
            id: SectionId { plugin: plugin_id, section: title.to_owned() },
            title: title.to_owned(),
            icon: None,
            plugin_name: plugin.to_owned(),
        }
    }

    fn titles(menu: &Menu) -> Vec<String> {
        menu.rows().map(|row| row.title().into_owned()).skip(own_rows().count()).collect()
    }

    fn entry_of(menu: &Menu, title: &str) -> Option<RailEntry> {
        menu.rows.iter().find(|row| row.title() == title)?.entry()
    }

    #[test]
    fn a_plugin_with_several_sections_is_a_closed_group() {
        let ctx = Context::default();
        let sections = [section("tele", "Channels"), section("cinema", "Films"), section("cinema", "Shows")];

        list_plugins(&ctx, &sections, &mut Pages::default());

        assert_eq!(titles(&follow(&ctx, None)), ["Channels", "cinema"]);
    }

    #[test]
    fn the_group_of_the_section_on_screen_opens_once() {
        let ctx = Context::default();
        list_plugins(&ctx, &[section("cinema", "Films"), section("cinema", "Shows")], &mut Pages::default());
        let shows = entry_of(&follow(&ctx, None), "Shows");

        let opened = follow(&ctx, shows);
        let header = opened.rows().find(|row| row.is_header()).unwrap();
        press(&ctx, header);
        let closed = follow(&ctx, shows);

        assert_eq!(titles(&opened), ["cinema", "Films", "Shows"]);
        assert_eq!(titles(&closed), ["cinema"], "the user closed it");
        assert_eq!(closed.current(shows), Some(header.id), "the header stands for the section");
    }

    #[test]
    fn an_open_group_stays_open_when_another_plugin_is_added() {
        let ctx = Context::default();
        let mut pages = Pages::default();
        let films = [section("cinema", "Films"), section("cinema", "Shows")];
        list_plugins(&ctx, &films, &mut pages);
        let shown = follow(&ctx, entry_of(&follow(&ctx, None), "Films"));
        let [first, second] = films;

        list_plugins(&ctx, &[section("anime", "New"), first, second], &mut pages);

        let menu = follow(&ctx, entry_of(&shown, "Films"));
        assert_eq!(titles(&menu), ["New", "cinema", "Films", "Shows"]);
    }

    #[test]
    fn an_entry_that_is_not_listed_is_not_uncovered() {
        let ctx = Context::default();
        let mut pages = Pages::default();
        list_plugins(&ctx, &[section("tele", "Channels")], &mut pages);
        let channels = entry_of(&follow(&ctx, None), "Channels").unwrap();

        list_plugins(&ctx, &[], &mut pages);

        assert_eq!(uncover(&ctx, channels), None);
    }
}
