//! Shared buttons and clickable-row helpers.
//!
//! Never call [`egui::Button::fill`]: it freezes the background and kills hover.

use egui::{
    Atom, AtomExt as _, Color32, CursorIcon, FontId, Id, IntoAtoms, Response, RichText, Sense, Stroke, Ui, Vec2,
    WidgetInfo, WidgetType, vec2,
};
use egui_material_icons::MaterialIcon;

use crate::theme::Theme;
use crate::widgets::focus;
use crate::widgets::text;

pub(crate) const PAD_X: f32 = 14.0;
pub(crate) const PAD_Y: f32 = 8.0;
pub(crate) const CHIP_MIN_W: f32 = 88.0;

pub(crate) const CONTROL_H: f32 = 32.0;
pub(crate) const CHIP_H: f32 = CONTROL_H;
/// Between a chip's icon and its label, on or off.
const CHIP_GAP: f32 = 6.0;
/// A control or row a finger hits on a phone.
pub(crate) const TOUCH_H: f32 = 44.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tone {
    Primary,
    Secondary,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Opts {
    pub tone: Tone,
    pub min_size: Vec2,
    pub selected: bool,
    pub gap: f32,
    pub pad_y: f32,
    /// [`glyph_label`] and what is made of it cut a longer label. For one that the app does not choose.
    pub max_label_w: f32,
}

/// Fills of a button in each interaction state, and its outline.
#[derive(Clone, Copy)]
struct Palette {
    idle: Color32,
    hover: Color32,
    active: Color32,
    stroke: Stroke,
}

impl Opts {
    #[must_use]
    pub(crate) fn primary(min_size: Vec2) -> Self {
        Self { tone: Tone::Primary, min_size, selected: false, gap: 8.0, pad_y: PAD_Y, max_label_w: f32::INFINITY }
    }

    #[must_use]
    pub(crate) fn secondary(min_size: Vec2) -> Self {
        Self { tone: Tone::Secondary, gap: 6.0, ..Self::primary(min_size) }
    }

    #[must_use]
    pub(crate) fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Cap vertical padding so tall glyphs (material icons) cannot outgrow `min_size.y`.
    #[must_use]
    pub(crate) fn pad_y(mut self, pad_y: f32) -> Self {
        self.pad_y = pad_y;
        self
    }

    #[must_use]
    pub(crate) fn chip(active: bool) -> Self {
        let size = vec2(CHIP_MIN_W, CHIP_H);
        let opts = if active { Self::primary(size) } else { Self::secondary(size) };

        // An icon chip keeps its icon in place as it turns on.
        Self { gap: CHIP_GAP, ..opts }
    }
}

/// Every clickable passes through here, so it also joins D-pad focus handling.
pub(crate) fn pointing(response: Response) -> Response {
    focus::track(&response);
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// Vertical padding that keeps content set in `fonts` exactly `target_h` tall.
///
/// Font row heights exceed their point size (material icons especially), so
/// the default `PAD_Y` lets a control outgrow its intended height.
#[must_use]
pub(crate) fn fit_pad_y(ui: &Ui, target_h: f32, fonts: &[FontId]) -> f32 {
    let content_h = ui.ctx().fonts_mut(|f| {
        let mut tallest = 0.0_f32;
        for font in fonts {
            tallest = tallest.max(f.row_height(font));
        }
        tallest
    });

    ((target_h - content_h) / 2.0).clamp(0.0, PAD_Y)
}

/// [`fit_pad_y`] for an [`icon_label`] button: icon at `text_icon`, label at `text_body`.
#[must_use]
pub(crate) fn icon_label_pad_y(ui: &Ui, theme: &Theme, icon: MaterialIcon, target_h: f32) -> f32 {
    let icon_font = FontId::new(theme.text_icon, icon.font_family());
    let label_font = theme.ui_font(theme.text_body);

    fit_pad_y(ui, target_h, &[icon_font, label_font])
}

/// What a list row is filled with at rest and while it is the chosen one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct RowFills {
    pub idle: Color32,
    /// `Some` while the row is the selected one.
    pub selected: Option<Color32>,
}

/// A list row's fill this frame: the selected row keeps its own under the
/// pointer and the D-pad, any other lights up while [`focus::lit`].
#[must_use]
pub(crate) fn row_fill(theme: &Theme, response: &Response, fills: RowFills) -> Color32 {
    if let Some(selected) = fills.selected {
        return selected;
    }

    if focus::lit(response) {
        return theme.widget_hover;
    }

    fills.idle
}

pub(crate) fn click_rect(ui: &Ui, id: Id, rect: egui::Rect) -> Response {
    pointing(ui.interact(rect, id, Sense::click()))
}

pub(crate) fn add<'a>(ui: &mut Ui, theme: &Theme, atoms: impl IntoAtoms<'a>, opts: Opts) -> Response {
    add_named(ui, theme, atoms, opts, None)
}

pub(crate) fn add_named<'a>(
    ui: &mut Ui,
    theme: &Theme,
    atoms: impl IntoAtoms<'a>,
    opts: Opts,
    name: Option<&str>,
) -> Response {
    let palette = palette(theme, &opts);

    // Styled in place rather than in `ui.scope`: a child Ui cannot move to the parent's
    // next row, so chips in `horizontal_wrapped` would overflow instead of wrapping.
    let style = ui.style().clone();
    paint_visuals(ui, theme, palette, &opts);
    let response = pointing(
        ui.add(
            egui::Button::new(atoms)
                .stroke(palette.stroke)
                .gap(opts.gap)
                .corner_radius(theme.rounding(theme.radius_card))
                .min_size(opts.min_size)
                .wrap_mode(egui::TextWrapMode::Extend),
        ),
    );
    ui.set_style(style);

    let Some(name) = name else {
        return response;
    };

    announce(response, name)
}

fn announce(response: Response, label: &str) -> Response {
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));
    response
}

/// Width of a button with nothing but an icon: the icon and both paddings.
#[must_use]
pub(crate) fn icon_width(ui: &Ui, theme: &Theme, icon: MaterialIcon) -> f32 {
    let font = FontId::new(theme.text_icon, icon.font_family());
    let glyph = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), font, Color32::WHITE);

    glyph.size().x + PAD_X * 2.0
}

/// What [`label`] takes before it is laid out. Its line and both paddings may outgrow `min_size.y`.
#[must_use]
pub(crate) fn label_size(ui: &Ui, theme: &Theme, label: &str, opts: Opts) -> Vec2 {
    let text = ui.painter().layout_no_wrap(label.to_owned(), theme.ui_font(theme.text_body), Color32::WHITE);

    (text.size() + 2.0 * vec2(PAD_X, opts.pad_y)).max(opts.min_size)
}

/// Width [`icon_label`] takes before it is laid out: both paddings, the icon,
/// the label, and the gaps between its four atoms (two of them empty fillers).
#[must_use]
pub(crate) fn icon_label_width(ui: &Ui, theme: &Theme, icon: MaterialIcon, label: &str, opts: Opts) -> f32 {
    const GAPS: f32 = 3.0;

    let icon_font = FontId::new(theme.text_icon, icon.font_family());
    let icon_w = ui.painter().layout_no_wrap(icon.codepoint.to_owned(), icon_font, Color32::WHITE).size().x;
    let label_font = theme.ui_font(theme.text_body);
    let label_w = ui.painter().layout_no_wrap(label.to_owned(), label_font, Color32::WHITE).size().x;
    let content_w = icon_w + label_w + GAPS * opts.gap;

    (content_w + PAD_X * 2.0).max(opts.min_size.x)
}

pub(crate) fn icon_label(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, label: &str, opts: Opts) -> bool {
    icon_label_response(ui, theme, icon, label, opts).clicked()
}

pub(crate) fn icon_label_response(ui: &mut Ui, theme: &Theme, icon: MaterialIcon, label: &str, opts: Opts) -> Response {
    let glyph = icon.rich_text().size(theme.text_icon).color(foreground(theme, opts.tone));

    glyph_label(ui, theme, glyph, label, opts)
}

/// [`icon_label_response`] with an icon styled by the caller, like a larger or tinted one.
pub(crate) fn glyph_label(ui: &mut Ui, theme: &Theme, glyph: RichText, label: &str, opts: Opts) -> Response {
    let fg = foreground(theme, opts.tone);
    let shown = text::plain(label, theme.text_body, fg).atom_max_width(opts.max_label_w);
    let atoms = (Atom::grow(), glyph, shown, Atom::grow());

    add_named(ui, theme, atoms, opts, Some(label))
}

/// A borderless icon button with no fill until it is hovered: the player's
/// transport and the desktop title bar.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ghost<'a> {
    pub icon: MaterialIcon,
    pub icon_size: f32,
    /// Its tooltip and accessible name.
    pub hint: &'a str,
    pub size: Vec2,
    pub radius: f32,
    pub idle: Color32,
    pub hover: Color32,
    pub is_enabled: bool,
}

/// The caller decides whether it joins D-pad focus through [`pointing`].
pub(crate) fn ghost(ui: &mut Ui, theme: &Theme, ghost: &Ghost<'_>) -> Response {
    let &Ghost { icon, icon_size, hint, size, radius, idle, hover, is_enabled } = ghost;

    let response = ui
        .scope(|ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            widgets.inactive.bg_fill = idle;
            widgets.inactive.weak_bg_fill = idle;
            widgets.hovered.bg_fill = hover;
            widgets.hovered.weak_bg_fill = hover;
            widgets.active.bg_fill = hover;
            widgets.active.weak_bg_fill = hover;

            let glyph = icon.rich_text().size(icon_size).color(theme.title);
            let button = egui::Button::new(glyph).stroke(Stroke::NONE).corner_radius(theme.rounding(radius));
            ui.add_enabled(is_enabled, button.min_size(size))
        })
        .inner;

    // A disabled parent turns the button off even when `is_enabled` asks for it.
    let is_response_enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, is_response_enabled, hint));
    response.on_hover_text(hint)
}

/// How long [`expanding_icon`] takes to open or close.
const EXPAND_SECS: f32 = 0.15;

/// A square icon button that widens to reveal its label while hovered.
pub(crate) struct ExpandingIcon<'a> {
    /// Keeps the animation stable when `label` changes (e.g. a list status).
    pub id_salt: &'a str,
    pub icon: MaterialIcon,
    pub label: &'a str,
    pub height: f32,
    pub tint: Color32,
    pub selected: bool,
}

pub(crate) fn expanding_icon(ui: &mut Ui, theme: &Theme, button: &ExpandingIcon<'_>) -> Response {
    let &ExpandingIcon { id_salt, icon, label, height, tint, selected } = button;

    let id = ui.id().with(("expanding-icon", id_salt));
    let last_frame = ui.ctx().read_response(id);
    let hovered = last_frame.is_some_and(|response| response.contains_pointer() || focus::lit(&response));

    let t = ui.ctx().animate_bool_with_time(id.with("expand"), hovered, EXPAND_SECS);

    let label_font = theme.emphasis_font(theme.text_subtitle);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), label_font, theme.title);

    let expanded_w = height + galley.size().x + PAD_X;
    let width = egui::lerp(height..=expanded_w, t);

    let (rect, _) = ui.allocate_exact_size(vec2(width, height), Sense::hover());
    let response = click_rect(ui, id, rect);
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, label));

    let opts = Opts::secondary(Vec2::ZERO).selected(selected);
    let palette = palette(theme, &opts);
    let fill = if response.is_pointer_button_down_on() {
        palette.active
    } else if focus::lit(&response) {
        palette.hover
    } else {
        palette.idle
    };

    let radius = theme.rounding(theme.radius_card);
    let painter = ui.painter();
    painter.rect(rect, radius, fill, palette.stroke, egui::StrokeKind::Inside);
    painter.text(
        egui::pos2(rect.left() + height * 0.5, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon.codepoint,
        FontId::new(theme.text_cta_icon, icon.font_family()),
        tint,
    );

    if t > 0.0 {
        let text_pos = egui::pos2(rect.left() + height - PAD_X * 0.25, rect.center().y - galley.size().y * 0.5);
        painter.with_clip_rect(rect.shrink(1.0)).galley(text_pos, galley, theme.title.gamma_multiply(t));
    }

    response
}

pub(crate) fn label(ui: &mut Ui, theme: &Theme, text: &str, opts: Opts) -> bool {
    label_response(ui, theme, text, opts).clicked()
}

pub(crate) fn label_response(ui: &mut Ui, theme: &Theme, text: &str, opts: Opts) -> Response {
    let fg = foreground(theme, opts.tone);
    add_named(ui, theme, text::plain(text, theme.text_body, fg), opts, Some(text))
}

fn foreground(theme: &Theme, tone: Tone) -> Color32 {
    match tone {
        Tone::Primary => theme.btn_primary_fg,
        Tone::Secondary => theme.title,
    }
}

fn palette(theme: &Theme, opts: &Opts) -> Palette {
    match opts.tone {
        Tone::Primary => primary_palette(theme, opts.selected),
        Tone::Secondary => secondary_palette(theme, opts.selected),
    }
}

fn primary_palette(theme: &Theme, selected: bool) -> Palette {
    let idle = if selected { theme.btn_primary_hover } else { theme.btn_primary_bg };

    Palette { idle, hover: theme.btn_primary_hover, active: theme.btn_primary_hover, stroke: Stroke::NONE }
}

fn secondary_palette(theme: &Theme, selected: bool) -> Palette {
    let stroke = theme.edge();
    if selected {
        return Palette { idle: theme.widget_hover, hover: theme.widget_active, active: theme.widget_active, stroke };
    }

    Palette { idle: theme.input_bg, hover: theme.widget_hover, active: theme.widget_active, stroke }
}

fn paint_visuals(ui: &mut Ui, theme: &Theme, palette: Palette, opts: &Opts) {
    let Palette { idle, hover, active, stroke } = palette;

    ui.spacing_mut().button_padding = vec2(PAD_X, opts.pad_y);
    if opts.min_size.y > 0.0 {
        ui.spacing_mut().interact_size.y = opts.min_size.y;
    }

    let radius = theme.rounding(theme.radius_card);
    let widgets = &mut ui.visuals_mut().widgets;

    widgets.inactive.weak_bg_fill = idle;
    widgets.inactive.bg_fill = idle;
    widgets.inactive.bg_stroke = stroke;
    widgets.inactive.corner_radius = radius;
    widgets.inactive.expansion = 0.0;
    widgets.hovered.weak_bg_fill = hover;
    widgets.hovered.bg_fill = hover;
    widgets.hovered.bg_stroke = stroke;
    widgets.hovered.corner_radius = radius;
    widgets.hovered.expansion = 0.0;
    widgets.active.weak_bg_fill = active;
    widgets.active.bg_fill = active;
    widgets.active.bg_stroke = stroke;
    widgets.active.corner_radius = radius;
    widgets.active.expansion = 0.0;
    widgets.open.weak_bg_fill = idle;
    widgets.open.bg_fill = idle;
    widgets.open.bg_stroke = stroke;
    widgets.open.corner_radius = radius;
}
