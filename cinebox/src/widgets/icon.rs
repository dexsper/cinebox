//! Icons drawn by hand: the app's own and those that plugins ask for by name.

use std::sync::Arc;

use egui::{Color32, FontFamily, FontId, Galley, Ui};
use egui_material_icons::icons::ICON_EXTENSION;
use egui_material_icons::{FONT_FAMILY, MaterialIcon};

/// Stands for a plugin, and for an icon nobody knows.
pub(crate) const PLUGIN_ICON: MaterialIcon = ICON_EXTENSION;

#[derive(Debug, Clone, Copy)]
pub(crate) enum Icon<'name> {
    Known(MaterialIcon),
    /// A Material icon by its name, such as `live_tv`.
    Named(&'name str),
}

/// The icon as text to paint. [`PLUGIN_ICON`] for a name without an icon.
#[must_use]
pub(crate) fn layout(ui: &Ui, icon: Icon<'_>, size: f32, color: Color32) -> Arc<Galley> {
    let icon = match icon {
        Icon::Known(icon) => icon,
        Icon::Named(name) => {
            let family = FontFamily::Name(FONT_FAMILY.into());
            let named = ui.painter().layout_no_wrap(name.to_owned(), FontId::new(size, family), color);

            if is_one_icon(&named) {
                return named;
            }

            PLUGIN_ICON
        }
    };

    ui.painter().layout_no_wrap(icon.codepoint.to_owned(), FontId::new(size, icon.font_family()), color)
}

/// The icon font has a ligature for every name, and egui gives its width to the first letter. Letters that are left
/// over have a width of their own.
fn is_one_icon(name: &Galley) -> bool {
    let Some(row) = name.rows.first() else { return false };

    let Some((_, rest)) = row.glyphs.split_first() else { return false };

    !rest.is_empty() && rest.iter().all(|glyph| glyph.advance_width == 0.0)
}

#[cfg(test)]
mod tests {
    use egui_material_icons::icons::{ICON_DNS, ICON_LIVE_TV};

    use super::*;
    use crate::platform::FontFiles;
    use crate::theme::fonts;

    const SIZE: f32 = 20.0;

    /// Where in the font texture the icon is drawn from.
    fn drawn(icon: Icon<'_>) -> Vec<String> {
        let ctx = egui::Context::default();
        fonts::install(&ctx, &FontFiles::embedded());
        // Fonts are added on the next pass.
        ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();

        let mut glyphs = Vec::new();
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let known = [ICON_LIVE_TV, ICON_DNS, PLUGIN_ICON];
            // In the same order every time, so that the same icon gets the same place.
            let _warm = known.map(|known| layout(ui, Icon::Known(known), SIZE, Color32::WHITE));

            let galley = layout(ui, icon, SIZE, Color32::WHITE);
            let shown = galley.rows[0].glyphs.iter().filter(|glyph| glyph.advance_width > 0.0);
            glyphs = shown.map(|glyph| format!("{:?}", glyph.uv_rect)).collect();
        });
        output.textures_delta.clear();

        glyphs
    }

    #[test]
    fn a_name_gives_its_icon() {
        assert_eq!(drawn(Icon::Named("live_tv")), drawn(Icon::Known(ICON_LIVE_TV)));
        assert_eq!(drawn(Icon::Named("dns")), drawn(Icon::Known(ICON_DNS)));
    }

    #[test]
    fn an_unknown_name_gives_the_plugin_icon() {
        for name in ["no_such_icon", "live_tv_x", "a", "_"] {
            assert_eq!(drawn(Icon::Named(name)), drawn(Icon::Known(PLUGIN_ICON)), "{name}");
        }
    }
}
