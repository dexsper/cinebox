//! Hit list, sort, and filters.

use std::sync::Arc;

use cinebox_core::{MediaKind, QualityBand};
use cinebox_indexer::{
    AudioLang, SortMode, TriChoice, VoiceFilter, hit_bitrate_mbps, season_options, voice_filter_options, year_options,
};
use egui::{
    Align, Color32, CornerRadius, Direction, FontId, Frame, Galley, Layout, Margin, Rect, Response, RichText, Sense,
    Stroke, StrokeKind, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};
use egui_material_icons::icons::{ICON_CLOSE, ICON_FILTER_LIST, ICON_REFRESH, ICON_RESTART_ALT};
use rust_i18n::t;

use super::state::{TorrentHits, TorrentState};
use crate::platform::{self, Compact};
use crate::theme::Theme;
use crate::widgets::button::{self, Opts};
use crate::widgets::combo::{Choices, Closed};
use crate::widgets::drawer::Overlay;
use crate::widgets::page_state::{ErrorChoice, error_page};
use crate::widgets::{self, chips, combo, focus, multiselect, scroll};

const FILTERS_BTN_W: f32 = 152.0;
const TOOLBAR_GAP: f32 = 8.0;
/// A button a finger hits.
const TOUCH_H: f32 = 44.0;

/// What the user did in the hit list this frame.
#[derive(Debug, Default)]
pub(super) struct ListOutcome {
    pub error_choice: Option<ErrorChoice>,

    /// Index of the picked hit in the unfiltered list.
    pub pick: Option<usize>,

    /// The refresh button asked the parser for the releases again.
    pub is_refresh_requested: bool,
}

/// Room left of the toolbar and the rows for the focus ring. A phone has no
/// ring, so there they line up with the poster above.
fn ring_inset(ctx: &egui::Context) -> i8 {
    if platform::compact(ctx).is_some() {
        return 0;
    }

    RING_INSET
}

/// `intro` is how far the page intro has run, from 0 to 1.
pub(super) fn list_pane(
    ui: &mut Ui,
    state: &mut TorrentState,
    theme: &Theme,
    intro: f32,
    filters: &mut Overlay,
) -> ListOutcome {
    let mut outcome = ListOutcome::default();

    if intro < 0.22 {
        return outcome;
    }

    outcome.is_refresh_requested = toolbar(ui, state, theme, filters);

    match &state.hits {
        TorrentHits::Loading => {
            widgets::page_spinner(ui, theme);
        }
        TorrentHits::Failed(error) => {
            outcome.error_choice = error_page(ui, theme, error);
        }
        TorrentHits::Ready(hits) => {
            let visible = &state.visible;
            let rows = &mut state.rows;

            if visible.is_empty() {
                widgets::page_message(ui, theme, t!("torrents.none").as_ref(), theme.muted);
                return outcome;
            }

            scroll::vertical(ui, "torrent-hits", |ui| {
                let ring_room = Margin { left: ring_inset(ui.ctx()), right: 0, top: RING_INSET, bottom: 0 };

                let context = RowContext { kind: state.kind, runtime: state.runtime_minutes, year: state.year };

                Frame::new().inner_margin(ring_room).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 10.0;
                    let focused = ui.memory(egui::Memory::focused);
                    let keep = visible.iter().position(|&index| {
                        let hit = hits.get(index);
                        hit.is_some_and(|hit| Some(hit_id(ui, hit)) == focused)
                    });

                    rows.show(ui, visible.len(), keep, |ui, row| {
                        let index = visible[row];
                        let Some(hit) = hits.get(index) else {
                            return;
                        };

                        if hit_row(ui, hit, context, theme) {
                            outcome.pick = Some(index);
                        }
                    });
                });

                ui.add_space(LIST_BOTTOM_PAD);
            });
        }
    }

    outcome
}

/// `true` when the refresh button was clicked. Also sorts and filters the hits, before the count it shows.
fn toolbar(ui: &mut Ui, state: &mut TorrentState, theme: &Theme, filters: &mut Overlay) -> bool {
    if platform::compact(ui.ctx()).is_some() {
        return compact_toolbar(ui, state, theme, filters);
    }

    let is_loading = matches!(state.hits, TorrentHits::Loading);
    let sort_labels = SortMode::ALL.iter().map(|&mode| sort_label(mode).into_owned());
    let sort_size = vec2(combo::fit_width(ui, sort_labels), combo::HEIGHT);
    let refresh_size = vec2(refresh_width(ui, theme), combo::HEIGHT);

    // The list's own insets, so the toolbar edges line up with the rows: focus ring room and scrollbar gutter.
    let edges = Margin { left: RING_INSET, right: scroll::SCROLL_GUTTER, ..Margin::ZERO };

    let frame = Frame::new().inner_margin(edges).show(ui, |ui| {
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = TOOLBAR_GAP;
            ui.allocate_ui_with_layout(sort_size, Layout::left_to_right(Align::Center), |ui| {
                let label = |mode| sort_label(mode).into_owned();
                let choices = Choices { options: SortMode::ALL, label };
                combo::show_with(ui, theme, "torrent-sort", &mut state.sort, choices);
            });

            filter_buttons(ui, state, theme, filters);
            state.apply_filter_sort();

            let count = hit_count(ui, state, theme);
            let count_w = count.as_ref().map_or(0.0, |galley| pill_width(galley) + TOOLBAR_GAP);

            // The cursor already stands one gap past the last button, so this puts the count and refresh flush
            // with the right edge.
            ui.add_space((ui.available_width() - count_w - refresh_size.x).max(0.0));

            if let Some(count) = count {
                count_pill(ui, theme, count, combo::HEIGHT);
            }

            // Justified, so the button takes exactly the width reserved for it above and centers its icon.
            let layout = Layout::centered_and_justified(Direction::LeftToRight);
            ui.allocate_ui_with_layout(refresh_size, layout, |ui| {
                if is_loading {
                    ui.disable();
                }

                refresh_button(ui, theme, combo::HEIGHT)
            })
            .inner
        });

        row.inner
    });

    frame.inner
}

/// On a phone: the sort, Filters as an icon with the count of active ones,
/// the release count while it fits, and refresh. The filters' reset is in their drawer.
fn compact_toolbar(ui: &mut Ui, state: &mut TorrentState, theme: &Theme, filters: &mut Overlay) -> bool {
    let is_loading = matches!(state.hits, TorrentHits::Loading);
    let sort_labels = SortMode::ALL.iter().map(|&mode| sort_label(mode).into_owned());
    let sort_size = vec2(combo::fit_width(ui, sort_labels), TOUCH_H);
    let touch = vec2(TOUCH_H, TOUCH_H);
    let edges = Margin { left: ring_inset(ui.ctx()), right: scroll::SCROLL_GUTTER, ..Margin::ZERO };

    let frame = Frame::new().inner_margin(edges).show(ui, |ui| {
        let row = ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = TOOLBAR_GAP;
            ui.allocate_ui_with_layout(sort_size, Layout::left_to_right(Align::Center), |ui| {
                let label = |mode| sort_label(mode).into_owned();
                let choices = Choices { options: SortMode::ALL, label };
                let closed = Closed { id: "torrent-sort", height: TOUCH_H };
                combo::show_sized(ui, theme, closed, &mut state.sort, choices);
            });

            let filters_response = filters_icon(ui, theme, filters.is_open(), state.filter.active_count());
            if filters_response.clicked() {
                filters.toggle(ui.input(|i| i.time));
            }

            state.apply_filter_sort();

            let count = hit_count(ui, state, theme);
            let count_w = count.as_ref().map_or(0.0, |galley| pill_width(galley) + TOOLBAR_GAP);
            let room = ui.available_width() - touch.x;
            let shown = count.filter(|_| count_w <= room);
            let shown_w = if shown.is_some() { count_w } else { 0.0 };
            ui.add_space((room - shown_w).max(0.0));

            if let Some(pill) = shown {
                count_pill(ui, theme, pill, TOUCH_H);
            }

            let layout = Layout::centered_and_justified(Direction::LeftToRight);
            ui.allocate_ui_with_layout(touch, layout, |ui| {
                if is_loading {
                    ui.disable();
                }

                refresh_button(ui, theme, TOUCH_H)
            })
            .inner
        });

        row.inner
    });

    frame.inner
}

/// The filter icon, with the number of active filters beside it.
fn filters_icon(ui: &mut Ui, theme: &Theme, open: bool, count: usize) -> Response {
    let title = t!("filter.filters");
    let icon = ICON_FILTER_LIST.rich_text().size(theme.text_icon).color(theme.title);
    let opts = Opts::secondary(vec2(TOUCH_H, TOUCH_H)).selected(open || count > 0);
    if count == 0 {
        return button::add_named(ui, theme, icon, opts, Some(&title));
    }

    let number = RichText::new(count.to_string()).size(theme.text_body).color(theme.title);
    button::add_named(ui, theme, (icon, number), opts, Some(&title))
}

/// How many releases were found, once they are in, at the size of the button labels next to it.
fn hit_count(ui: &Ui, state: &TorrentState, theme: &Theme) -> Option<Arc<Galley>> {
    let TorrentHits::Ready(hits) = &state.hits else { return None };

    let text = count_text(state.visible.len(), hits.len());

    Some(ui.painter().layout_no_wrap(text, theme.ui_font(theme.text_body), theme.label))
}

fn pill_width(text: &Galley) -> f32 {
    text.size().x + (2.0 * button::PAD_X)
}

/// The count on the fill and outline of the buttons beside it, so it stays readable over a light backdrop.
fn count_pill(ui: &mut Ui, theme: &Theme, text: Arc<Galley>, height: f32) {
    let size = vec2(pill_width(&text), height);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    let label = text.text().to_owned();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &label));

    let stroke = Stroke::new(1.0, theme.window_edge);
    let radius = theme.rounding(theme.radius_card);
    ui.painter().rect(rect, radius, theme.input_bg, stroke, StrokeKind::Inside);

    let pos = rect.center() - (text.size() * 0.5);
    ui.painter().galley(pos, text, theme.label);
}

fn count_text(shown: usize, total: usize) -> String {
    if shown == total {
        return crate::i18n::format_releases(total);
    }

    t!("torrents.shown", shown = shown, total = total).into_owned()
}

/// The icon and the button padding on both sides, which is never less than what the button needs.
fn refresh_width(ui: &Ui, theme: &Theme) -> f32 {
    let font = FontId::new(theme.text_icon, ICON_REFRESH.font_family());
    let icon = ui.painter().layout_no_wrap(ICON_REFRESH.codepoint.to_owned(), font, theme.title);

    icon.size().x + (2.0 * button::PAD_X)
}

fn refresh_button(ui: &mut Ui, theme: &Theme, height: f32) -> bool {
    let label = t!("torrents.refresh");
    let icon_font = FontId::new(theme.text_icon, ICON_REFRESH.font_family());
    let pad_y = button::fit_pad_y(ui, height, &[icon_font]);
    let opts = Opts::secondary(vec2(height, height)).pad_y(pad_y);
    let icon = ICON_REFRESH.rich_text().size(theme.text_icon).color(theme.title);

    let response = button::add_named(ui, theme, icon, opts, Some(&label));

    response.on_hover_text(label.as_ref()).clicked()
}

/// Filters with the count of active ones, as on the discover page, and a chip that clears them.
fn filter_buttons(ui: &mut Ui, state: &mut TorrentState, theme: &Theme, filters: &mut Overlay) {
    let count = state.filter.active_count();
    let open = filters.is_open();
    let filters_response = filters_button(ui, theme, open, count);
    if filters_response.clicked() {
        filters.toggle(ui.input(|i| i.time));
    }

    if count == 0 {
        return;
    }

    let reset = reset_chip(ui, theme);
    if !reset.clicked() {
        return;
    }

    // The chip goes away with the filters, so the remote's focus moves to Filters instead of getting lost.
    if reset.has_focus() {
        filters_response.request_focus();
    }

    state.filter = cinebox_indexer::TorrentFilter::default();
}

fn filters_button(ui: &mut Ui, theme: &Theme, open: bool, count: usize) -> Response {
    let title = t!("filter.filters");
    let label = if count > 0 { format!("{title} ({count})") } else { title.into_owned() };

    let size = vec2(FILTERS_BTN_W, combo::HEIGHT);
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_FILTER_LIST, combo::HEIGHT);
    let opts = Opts::secondary(size).selected(open || count > 0).pad_y(pad_y);

    button::icon_label_response(ui, theme, ICON_FILTER_LIST, &label, opts)
}

fn reset_chip(ui: &mut Ui, theme: &Theme) -> Response {
    let pad_y = button::icon_label_pad_y(ui, theme, ICON_CLOSE, combo::HEIGHT);
    let opts = Opts::chip(true).pad_y(pad_y);

    button::icon_label_response(ui, theme, ICON_CLOSE, t!("filter.reset").as_ref(), opts)
}

pub(super) fn filters_drawer(ui: &mut Ui, state: &mut TorrentState, theme: &Theme) {
    ui.label(
        RichText::new(t!("filter.filters").as_ref()).font(theme.title_font(theme.text_display)).color(theme.title),
    );

    ui.add_space(12.0);
    if reset_button(ui, theme) {
        state.filter = cinebox_indexer::TorrentFilter::default();
    }

    ui.add_space(8.0);
    scroll::vertical(ui, "torrent-filters", |ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        section_label(ui, theme, t!("filter.quality").as_ref());
        chips::multi_row(ui, theme, &mut state.filter.quality, QualityBand::ALL, |band| band.label().to_owned());

        section_label(ui, theme, t!("filter.hdr").as_ref());
        tri_row(ui, theme, &mut state.filter.hdr);
        section_label(ui, theme, t!("filter.dolby").as_ref());
        tri_row(ui, theme, &mut state.filter.dolby);
        section_label(ui, theme, t!("filter.subs").as_ref());
        tri_row(ui, theme, &mut state.filter.subs);

        let hits = match &state.hits {
            TorrentHits::Ready(hits) => hits.as_slice(),
            TorrentHits::Loading | TorrentHits::Failed(_) => &[],
        };

        let voices = voice_filter_options(hits, &state.filter.voice);
        let voice_choices = Choices { options: &voices, label: |voice| voice_label(voice).into_owned() };
        section_label(ui, theme, t!("filter.translation").as_ref());
        multiselect::show_with(ui, theme, "torrent-voice", &mut state.filter.voice, voice_choices);

        let lang_choices = Choices { options: AudioLang::ALL, label: |lang| audio_lang_label(lang).into_owned() };
        section_label(ui, theme, t!("filter.language").as_ref());
        multiselect::show_with(ui, theme, "torrent-lang", &mut state.filter.lang, lang_choices);

        let years = year_options(hits, state.year, &state.filter.year);
        if years.len() > 1 {
            let year_choices = Choices { options: &years, label: |year: u16| year.to_string() };
            section_label(ui, theme, t!("filter.year").as_ref());
            multiselect::show_with(ui, theme, "torrent-year", &mut state.filter.year, year_choices);
        }

        let seasons = if state.kind == MediaKind::Tv { season_options(hits) } else { Vec::new() };
        if !seasons.is_empty() {
            let season_label = |season| format!("{} {season}", t!("media.season"));
            let season_choices = Choices { options: &seasons, label: season_label };
            section_label(ui, theme, t!("media.season").as_ref());
            multiselect::show_with(ui, theme, "torrent-season", &mut state.filter.season, season_choices);
        }
    });

    state.apply_filter_sort();
}

fn section_label(ui: &mut Ui, theme: &Theme, label: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(label).size(theme.text_small).color(theme.muted_bright));
}

fn tri_row(ui: &mut Ui, theme: &Theme, value: &mut TriChoice) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        for choice in TriChoice::ALL {
            if chip(ui, theme, tri_label(*choice).as_ref(), *value == *choice) {
                *value = *choice;
            }
        }
    });
}

fn tri_label(choice: TriChoice) -> std::borrow::Cow<'static, str> {
    match choice {
        TriChoice::Any => t!("filter.any"),
        TriChoice::Yes => t!("common.yes"),
        TriChoice::No => t!("common.no"),
    }
}

fn sort_label(mode: SortMode) -> std::borrow::Cow<'static, str> {
    match mode {
        SortMode::Popular => t!("filter.sort_popular"),
        SortMode::Seeders => t!("filter.sort_seeders"),
        SortMode::Size => t!("filter.sort_size"),
    }
}

fn voice_label(filter: VoiceFilter) -> std::borrow::Cow<'static, str> {
    match filter {
        VoiceFilter::Dubbing => t!("filter.voice.dubbing"),
        VoiceFilter::Polyphonic => t!("filter.voice.polyphonic"),
        VoiceFilter::TwoVoice => t!("filter.voice.two_voice"),
        VoiceFilter::Amateur => t!("filter.voice.amateur"),
        VoiceFilter::Studio(name) => std::borrow::Cow::Borrowed(name),
    }
}

fn audio_lang_label(lang: AudioLang) -> std::borrow::Cow<'static, str> {
    match lang {
        AudioLang::Ru => t!("lang.ru"),
        AudioLang::En => t!("lang.en"),
        AudioLang::Uk => t!("lang.uk"),
        AudioLang::Ja => t!("lang.ja"),
        AudioLang::Ko => t!("lang.ko"),
        AudioLang::Zh => t!("lang.zh"),
        AudioLang::De => t!("lang.de"),
        AudioLang::Fr => t!("lang.fr"),
    }
}

fn chip(ui: &mut Ui, theme: &Theme, label: &str, active: bool) -> bool {
    button::label(ui, theme, label, Opts::chip(active))
}

fn reset_button(ui: &mut Ui, theme: &Theme) -> bool {
    let width = ui.available_width();
    let height = if platform::compact(ui.ctx()).is_some() { TOUCH_H } else { 36.0 };
    button::icon_label(ui, theme, ICON_RESTART_ALT, t!("filter.reset").as_ref(), Opts::secondary(vec2(width, height)))
}

/// What every row needs from the title the list is for.
#[derive(Clone, Copy)]
struct RowContext {
    kind: MediaKind,
    runtime: Option<u32>,
    year: Option<u16>,
}

/// The names, then a line of tags read from the title, then where and how
/// well it is shared. `true` when the hit was picked.
fn hit_row(ui: &mut Ui, hit: &cinebox_indexer::TorrentHit, context: RowContext, theme: &Theme) -> bool {
    let id = hit_id(ui, hit);
    let is_narrow = platform::compact(ui.ctx()) == Some(Compact::Narrow);
    let margin = if is_narrow { NARROW_ROW_MARGIN } else { 16 };
    let shown = Frame::new()
        .fill(theme.card)
        .corner_radius(theme.rounding(theme.radius_card))
        .inner_margin(Margin::symmetric(margin, margin))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let name = name_galley(ui, &hit.name, theme);
            ui.add(egui::Label::new(name).selectable(false));

            let tags = with_studios(ui, theme, row_tags(hit, context), &hit.voices);
            if !tags.is_empty() {
                ui.add_space(10.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(TAG_GAP, TAG_GAP);
                    for tag in &tags {
                        paint_tag(ui, theme, tag);
                    }
                });
            }

            ui.add_space(12.0);
            if is_narrow {
                narrow_meta(ui, hit, context, theme);
                return;
            }

            meta_line(ui, hit, context, theme);
        });

    let response = button::click_rect(ui, id, shown.response.rect);
    if focus::own_mark(&response) {
        hit_ring(ui, shown.response.rect, theme);
    }

    let response = response.on_hover_text(&hit.display_title);

    response.clicked() && !hit.magnet.is_empty()
}

/// Up to two lines; the full title has no place left that needs it.
fn name_galley(ui: &Ui, name: &str, theme: &Theme) -> Arc<Galley> {
    let font = theme.title_font(theme.text_subtitle);
    let width = ui.available_width();
    let mut job = egui::text::LayoutJob::simple(name.to_owned(), font, theme.title, width);
    job.wrap.max_rows = 2;
    job.wrap.overflow_character = Some('…');

    ui.painter().layout_job(job)
}

/// Date, tracker and the started mark on the left; sharing and size on the right.
fn meta_line(ui: &mut Ui, hit: &cinebox_indexer::TorrentHit, context: RowContext, theme: &Theme) {
    let bitrate = format_bitrate(context.kind, hit_bitrate_mbps(hit, context.runtime));

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let size_label = hit.size_label();
            pill(ui, theme, &size_label, theme.size_pill_bg, theme.size_pill_fg);
            metrics_bar(ui, theme, bitrate.as_deref(), &hit.seeders.to_string(), &hit.peers.to_string());

            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                source_line(ui, hit, theme);
            });
        });
    });
}

/// Date, the started mark and the trackers.
fn source_line(ui: &mut Ui, hit: &cinebox_indexer::TorrentHit, theme: &Theme) {
    ui.spacing_mut().item_spacing.x = 12.0;
    let date = crate::i18n::format_release_date(&hit.published);
    let date = if date.is_empty() { String::from("—") } else { date };

    ui.label(RichText::new(date).size(META_SIZE).color(theme.muted));

    if hit.local_rank.is_some() || hit.started {
        let started = RichText::new(t!("torrents.started").as_ref()).size(META_SIZE).color(theme.ok);
        ui.label(started);
    }

    // Aggregators list every tracker that has it; that list gives way first.
    let trackers = RichText::new(&hit.tracker).size(META_SIZE).color(theme.muted);
    ui.add(egui::Label::new(trackers).truncate());
}

/// A sharing figure on a phone: its label, then its value on a pill.
struct Metric {
    label: Option<String>,
    value: String,
    fill: Color32,
    text: Color32,
}

/// On a phone the figures flow over as many lines as they need, the size
/// first, and the date and trackers take a line of their own under them.
fn narrow_meta(ui: &mut Ui, hit: &cinebox_indexer::TorrentHit, context: RowContext, theme: &Theme) {
    let bitrate = format_bitrate(context.kind, hit_bitrate_mbps(hit, context.runtime));
    let figure = |label: std::borrow::Cow<'static, str>, value: String| Metric {
        label: Some(label.into_owned()),
        value,
        fill: theme.metric_bg,
        text: theme.title,
    };

    let mut metrics = vec![
        Metric { label: None, value: hit.size_label(), fill: theme.size_pill_bg, text: theme.size_pill_fg },
        figure(t!("torrents.seeds"), hit.seeders.to_string()),
        figure(t!("torrents.leechers"), hit.peers.to_string()),
    ];
    if let Some(bitrate) = bitrate {
        metrics.push(figure(t!("torrents.bitrate"), bitrate));
    }

    ui.spacing_mut().item_spacing.y = TAG_GAP;
    let widths: Vec<f32> = metrics.iter().map(|metric| metric_width(ui, theme, metric)).collect();
    let mut rest = metrics.as_slice();
    for length in line_lengths(&widths, ui.available_width()) {
        let (line, after) = rest.split_at(length);
        rest = after;
        ui.horizontal(|ui| {
            for metric in line {
                metric_ltr(ui, theme, metric);
            }
        });
    }

    ui.add_space(TAG_GAP);
    ui.horizontal(|ui| source_line(ui, hit, theme));
}

fn metric_ltr(ui: &mut Ui, theme: &Theme, metric: &Metric) {
    if let Some(label) = &metric.label {
        ui.spacing_mut().item_spacing.x = METRIC_LABEL_GAP;
        ui.label(RichText::new(label).size(META_SIZE).color(theme.muted));
    }

    ui.spacing_mut().item_spacing.x = METRIC_GAP;
    pill(ui, theme, &metric.value, metric.fill, metric.text);
}

fn metric_width(ui: &Ui, theme: &Theme, metric: &Metric) -> f32 {
    let painter = ui.painter();
    let measure = |text: &str, size: f32| painter.layout_no_wrap(text.to_owned(), theme.ui_font(size), theme.title);
    let pill_w = measure(&metric.value, META_SIZE).size().x + 2.0 * f32::from(PILL_PAD_X);
    let Some(label) = &metric.label else { return pill_w };

    measure(label, META_SIZE).size().x + METRIC_LABEL_GAP + pill_w
}

/// How many of `widths` go on each line of `width`, [`METRIC_GAP`] apart.
fn line_lengths(widths: &[f32], width: f32) -> Vec<usize> {
    let mut lengths = Vec::new();
    let mut count = 0;
    let mut x = 0.0;
    for w in widths {
        let fits = count == 0 || x + METRIC_GAP + w <= width;
        if !fits {
            lengths.push(count);
            count = 0;
            x = 0.0;
        }

        x += if count == 0 { *w } else { METRIC_GAP + w };
        count += 1;
    }

    if count > 0 {
        lengths.push(count);
    }

    lengths
}

/// How loud a tag is: what decides the picture first, then the sound, then who voiced it.
#[derive(Clone, Copy, PartialEq, Eq)]
enum TagTone {
    Picture,
    Sound,
    Studio,
}

struct Tag {
    text: String,
    tone: TagTone,
}

impl Tag {
    fn new(text: impl Into<String>, tone: TagTone) -> Self {
        Self { text: text.into(), tone }
    }
}

/// Rows of tags a release gets before its studios fold into a `+N`.
const TAG_LINES: usize = 2;
const TAG_GAP: f32 = 6.0;

fn row_tags(hit: &cinebox_indexer::TorrentHit, context: RowContext) -> Vec<Tag> {
    let info = &hit.info;
    let mut tags = Vec::new();

    if context.kind == MediaKind::Tv {
        if let Some(text) = season_tag(info) {
            tags.push(Tag::new(text, TagTone::Picture));
        }
    }

    let year = info.year.filter(|year| Some(*year) != context.year);
    if let Some(year) = year {
        tags.push(Tag::new(year.to_string(), TagTone::Picture));
    }

    let picture = [
        info.resolution.map(cinebox_indexer::Resolution::as_str),
        info.hdr.map(hdr_label),
        info.quality.map(cinebox_indexer::SourceQuality::as_str),
        info.codec.map(cinebox_indexer::Codec::as_str),
    ];
    for text in picture.into_iter().flatten() {
        tags.push(Tag::new(text, TagTone::Picture));
    }

    if let Some(edition) = info.edition {
        tags.push(Tag::new(edition_label(edition), TagTone::Picture));
    }

    for (kind, count) in &hit.audio.tracks {
        let label = voiceover_label(*kind);
        let text = if *count > 1 { format!("{label} ×{count}") } else { label.into_owned() };
        tags.push(Tag::new(text, TagTone::Sound));
    }

    if hit.audio.original {
        tags.push(Tag::new(t!("torrents.original"), TagTone::Sound));
    }

    if hit.audio.subtitles {
        tags.push(Tag::new(t!("torrents.subtitles"), TagTone::Sound));
    }

    tags
}

/// Every studio when the tags still fit in [`TAG_LINES`] rows; otherwise as
/// many as fit with a `+N` for the rest.
fn with_studios(ui: &Ui, theme: &Theme, mut tags: Vec<Tag>, studios: &[&'static str]) -> Vec<Tag> {
    let measure = |text: &str| {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), theme.ui_font(TAG_SIZE), theme.title);
        galley.size().x + 2.0 * TAG_PAD_X
    };

    let mut widths: Vec<f32> = tags.iter().map(|tag| measure(&tag.text)).collect();
    widths.extend(studios.iter().map(|studio| measure(studio)));
    let fixed = tags.len();
    let shown = studios_that_fit(&widths, fixed, |more| measure(&format!("+{more}")), ui.available_width());

    for studio in &studios[..shown] {
        tags.push(Tag::new(*studio, TagTone::Studio));
    }

    let more = studios.len() - shown;
    if more > 0 {
        tags.push(Tag::new(format!("+{more}"), TagTone::Studio));
    }

    tags
}

/// How many of the studio widths after `fixed` fit in [`TAG_LINES`] rows of
/// `width`, leaving room for the `+N` tag when some are left out.
fn studios_that_fit(widths: &[f32], fixed: usize, more_width: impl Fn(usize) -> f32, width: f32) -> usize {
    let studios = widths.len() - fixed;
    for shown in (1..=studios).rev() {
        let mut line: Vec<f32> = widths[..fixed + shown].to_vec();
        if shown < studios {
            line.push(more_width(studios - shown));
        }

        if rows(&line, width) <= TAG_LINES {
            return shown;
        }
    }

    0
}

fn rows(widths: &[f32], width: f32) -> usize {
    let mut rows = 1;
    let mut x = 0.0;
    for w in widths {
        let fits = x == 0.0 || x + TAG_GAP + w <= width;
        if fits {
            x += if x == 0.0 { *w } else { TAG_GAP + w };
            continue;
        }

        rows += 1;
        x = *w;
    }

    rows
}

/// `Season 2 · Episodes 1–8`, `Seasons 1–3`, or the episodes alone.
fn season_tag(info: &cinebox_indexer::TitleInfo) -> Option<String> {
    let seasons = info.seasons_named.then(|| {
        let word = if info.seasons.len() > 1 { t!("torrents.seasons") } else { t!("media.season") };
        format!("{word} {}", info.season_label().replace('-', "–"))
    });

    let episodes = info.episodes.map(|span| {
        if span.from == span.to {
            return format!("{} {}", t!("media.episode"), span.to);
        }

        format!("{} {}–{}", t!("torrents.episodes"), span.from, span.to)
    });

    match (seasons, episodes) {
        (Some(seasons), Some(episodes)) => Some(format!("{seasons}  ·  {episodes}")),
        (seasons, episodes) => seasons.or(episodes),
    }
}

fn hdr_label(hdr: cinebox_indexer::Hdr) -> &'static str {
    match hdr {
        cinebox_indexer::Hdr::Hdr => "HDR",
        cinebox_indexer::Hdr::DolbyVision => "Dolby Vision",
    }
}

fn edition_label(edition: cinebox_indexer::Edition) -> std::borrow::Cow<'static, str> {
    match edition {
        cinebox_indexer::Edition::Imax => t!("torrents.edition.imax"),
        cinebox_indexer::Edition::Extended => t!("torrents.edition.extended"),
        cinebox_indexer::Edition::DirectorsCut => t!("torrents.edition.directors"),
    }
}

fn voiceover_label(kind: cinebox_indexer::Voiceover) -> std::borrow::Cow<'static, str> {
    match kind {
        cinebox_indexer::Voiceover::Dubbing => t!("torrents.track.dubbing"),
        cinebox_indexer::Voiceover::Polyphonic => t!("torrents.track.polyphonic"),
        cinebox_indexer::Voiceover::TwoVoice => t!("torrents.track.two_voice"),
        cinebox_indexer::Voiceover::Author => t!("torrents.track.author"),
        cinebox_indexer::Voiceover::OneVoice => t!("torrents.track.one_voice"),
    }
}

/// One allocation per tag, not a `Frame`: a child `Ui` cannot move to the
/// next row, so a long line of tags would overflow the row instead of wrapping.
fn paint_tag(ui: &mut Ui, theme: &Theme, tag: &Tag) {
    let (fill, stroke, text) = match tag.tone {
        TagTone::Picture => (theme.metric_bg, Stroke::NONE, theme.title),
        TagTone::Sound => (theme.size_pill_bg, Stroke::NONE, theme.label),
        TagTone::Studio => (Color32::TRANSPARENT, Stroke::new(1.0, theme.window_edge), theme.muted_bright),
    };

    let font = theme.ui_font(TAG_SIZE);
    let galley = ui.painter().layout_no_wrap(tag.text.clone(), font, text);
    let size = vec2(galley.size().x + 2.0 * TAG_PAD_X, TAG_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());

    ui.painter().rect(rect, CornerRadius::same(4), fill, stroke, StrokeKind::Inside);
    let pos = pos2(rect.left() + TAG_PAD_X, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(pos, galley, text);
}

/// Not by position: a release just watched moves up the list, and focus
/// coming back to it must follow.
fn hit_id(ui: &Ui, hit: &cinebox_indexer::TorrentHit) -> egui::Id {
    ui.id().with(("torrent-hit", &hit.tracker, &hit.title, hit.size_bytes))
}

/// Same ring as the poster hover, with a tighter gap to the row.
fn hit_ring(ui: &Ui, rect: Rect, theme: &Theme) {
    let pad = theme.ring_w + HIT_RING_GAP;
    let ring = rect.expand(pad);
    let radius = theme.radius_card + pad;

    ui.painter().rect_stroke(ring, theme.rounding(radius), Stroke::new(theme.ring_w, theme.ring), StrokeKind::Inside);
}

const HIT_RING_GAP: f32 = 2.0;
/// Left/top margin inside the scroll viewport so the hover ring is not clipped.
const RING_INSET: i8 = 6;
const LIST_BOTTOM_PAD: f32 = 24.0;

const METRIC_VAL_H: f32 = 18.0;
const METRIC_GAP: f32 = 14.0;
const METRIC_LABEL_GAP: f32 = 6.0;
/// Date, tracker and the metric labels.
const META_SIZE: f32 = 14.0;
const TAG_SIZE: f32 = 13.0;
const TAG_H: f32 = 24.0;
const TAG_PAD_X: f32 = 8.0;
/// Inside a metric pill, on either side of its value.
const PILL_PAD_X: i8 = 9;
/// Inside a release card on an upright phone.
const NARROW_ROW_MARGIN: i8 = 12;

pub(super) fn format_bitrate(kind: MediaKind, mbps: Option<f64>) -> Option<String> {
    if kind != MediaKind::Movie {
        return None;
    }

    Some(mbps.map_or_else(|| String::from("—"), |mbps| format!("{mbps:.1}")))
}

/// Pairs go straight into the right-to-left row (a nested `horizontal` breaks
/// vertical centering), so on screen this reads Bitrate, Seeds, Leechers.
fn metrics_bar(ui: &mut Ui, theme: &Theme, bitrate: Option<&str>, seeds: &str, leechers: &str) {
    metric_pair(ui, t!("torrents.leechers").as_ref(), leechers, theme);
    metric_pair(ui, t!("torrents.seeds").as_ref(), seeds, theme);

    let Some(bitrate) = bitrate else {
        return;
    };

    metric_pair(ui, t!("torrents.bitrate").as_ref(), bitrate, theme);
}

/// `item_spacing` applies after a widget, so each widget sets the gap that follows it.
fn metric_pair(ui: &mut Ui, label: &str, value: &str, theme: &Theme) {
    ui.spacing_mut().item_spacing.x = METRIC_LABEL_GAP;
    pill(ui, theme, value, theme.metric_bg, theme.title);

    ui.spacing_mut().item_spacing.x = METRIC_GAP;
    ui.label(RichText::new(label).size(META_SIZE).color(theme.muted));
}

/// Fixed `METRIC_VAL_H` content height keeps every pill in the row the same height.
fn pill(ui: &mut Ui, theme: &Theme, text: &str, bg: Color32, fg: Color32) {
    Frame::new().fill(bg).corner_radius(4).inner_margin(Margin::symmetric(PILL_PAD_X, 4)).show(ui, |ui| {
        let font = theme.ui_font(META_SIZE);
        let galley = ui.painter().layout_no_wrap(text.to_owned(), font, fg);
        let size = Vec2::new(galley.size().x, METRIC_VAL_H);
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let pos = pos2(rect.left(), rect.center().y - galley.size().y * 0.5);

        ui.painter().galley(pos, galley, fg);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn studios_all_show_when_they_fit_in_two_rows() {
        let widths = [40.0, 40.0, 30.0, 30.0];

        assert_eq!(studios_that_fit(&widths, 2, |_| 20.0, 100.0), 2);
    }

    #[test]
    fn studios_fold_only_past_the_second_row() {
        // Row one: two fixed tags. Row two: one studio and `+N`, not a third row.
        let widths = [40.0, 40.0, 50.0, 50.0, 50.0];

        assert_eq!(studios_that_fit(&widths, 2, |_| 20.0, 100.0), 1);
    }

    #[test]
    fn bitrate_only_for_movies() {
        assert_eq!(format_bitrate(MediaKind::Movie, Some(8.2)).as_deref(), Some("8.2"));

        assert_eq!(format_bitrate(MediaKind::Movie, None).as_deref(), Some("—"));
        assert_eq!(format_bitrate(MediaKind::Tv, Some(8.2)), None);
        assert_eq!(format_bitrate(MediaKind::Tv, None), None);
    }
}
