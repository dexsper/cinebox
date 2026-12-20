//! IBM Plex Sans, with the Plex scripts it lacks as fallbacks. OFL see `assets/fonts/license.txt`.

use std::fmt;
use std::sync::Arc;

use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
use egui::{Context, FontData, FontFamily, FontId};

macro_rules! latin_file {
    ($weight:literal) => {
        concat!("IBMPlexSans-", $weight, ".ttf")
    };
}

macro_rules! script_file {
    ($script:literal, $weight:literal) => {
        concat!("IBMPlexSans", $script, "-", $weight, ".otf")
    };
}

const REGULAR: &str = latin_file!("Regular");
const MEDIUM: &str = latin_file!("Medium");
const BOLD: &str = latin_file!("Bold");

const FAMILY_REGULAR: &str = "ibm_plex_sans";
const FAMILY_MEDIUM: &str = "ibm_plex_medium";
const FAMILY_BOLD: &str = "ibm_plex_bold";

/// A Plex font for a script Plex Sans lacks.
struct Script {
    name: &'static str,

    file: &'static str,

    /// Fraction of the font size that moves the glyphs down onto Plex's
    /// baseline: egui centres a fallback's line box instead.
    baseline: f32,
}

type OpenFile = dyn Fn(&str) -> Option<&'static [u8]> + Send + Sync;

/// The files of `cinebox/assets/fonts` by file name; Android reads them from the APK assets.
#[derive(Clone)]
pub struct FontFiles(Arc<OpenFile>);

impl FontFiles {
    #[must_use]
    pub fn new(open: impl Fn(&str) -> Option<&'static [u8]> + Send + Sync + 'static) -> Self {
        Self(Arc::new(open))
    }

    #[cfg(not(target_os = "android"))]
    #[must_use]
    pub fn embedded() -> Self {
        Self::new(embedded::open)
    }

    fn open(&self, file: &str) -> Option<FontData> {
        let Some(bytes) = (self.0)(file) else {
            tracing::error!(file, "font file is missing");
            return None;
        };

        Some(FontData::from_static(bytes))
    }
}

impl fmt::Debug for FontFiles {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.debug_struct("FontFiles").finish_non_exhaustive()
    }
}

/// In fallback order: a Han character comes from the first font that has it,
/// so Japanese kanji take the Simplified Chinese forms.
macro_rules! scripts {
    ($each:ident, $weight:literal) => {
        [
            $each!("Arabic", $weight, 0.04),
            $each!("Hebrew", $weight, 0.0),
            $each!("Devanagari", $weight, 0.07),
            $each!("Thai", $weight, 0.084),
            $each!("SC", $weight, 0.495),
            $each!("TC", $weight, 0.495),
            $each!("JP", $weight, 0.495),
            $each!("KR", $weight, 0.04),
        ]
    };
}

macro_rules! script {
    ($script:literal, $weight:literal, $baseline:literal) => {
        Script {
            name: concat!("ibm_plex_", $script, "_", $weight),
            file: script_file!($script, $weight),
            baseline: $baseline,
        }
    };
}

const SCRIPTS_REGULAR: [Script; 8] = scripts!(script, "Regular");
const SCRIPTS_MEDIUM: [Script; 8] = scripts!(script, "Medium");
const SCRIPTS_BOLD: [Script; 8] = scripts!(script, "Bold");

/// Register Plex ahead of the default proportional stack (emoji / icons stay fallbacks).
/// The other scripts go after the icons, so a CJK font cannot take an icon's code point.
pub(crate) fn install(ctx: &Context, files: &FontFiles) {
    if let Some(regular) = files.open(REGULAR) {
        let ui = InsertFontFamily { family: FontFamily::Proportional, priority: FontPriority::Highest };
        ctx.add_font(FontInsert::new(FAMILY_REGULAR, regular, vec![ui]));
    }

    install_named(ctx, files, FAMILY_MEDIUM, MEDIUM);
    install_named(ctx, files, FAMILY_BOLD, BOLD);
    egui_material_icons::initialize(ctx);

    install_fallbacks(ctx, files, &FontFamily::Proportional, &SCRIPTS_REGULAR);
    install_fallbacks(ctx, files, &FontFamily::Name(FAMILY_MEDIUM.into()), &SCRIPTS_MEDIUM);
    install_fallbacks(ctx, files, &FontFamily::Name(FAMILY_BOLD.into()), &SCRIPTS_BOLD);
}

/// Display / headings (Medium).
#[must_use]
pub(crate) fn title(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_MEDIUM.into()))
}

/// Primary actions (Bold).
#[must_use]
pub(crate) fn emphasis(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(FAMILY_BOLD.into()))
}

fn install_named(ctx: &Context, files: &FontFiles, name: &'static str, file: &str) {
    let Some(data) = files.open(file) else { return };

    let family = InsertFontFamily { family: FontFamily::Name(name.into()), priority: FontPriority::Highest };
    ctx.add_font(FontInsert::new(name, data, vec![family]));
}

fn install_fallbacks(ctx: &Context, files: &FontFiles, family: &FontFamily, scripts: &[Script]) {
    for script in scripts {
        let Some(data) = script_data(files, script) else { continue };

        let fallback = InsertFontFamily { family: family.clone(), priority: FontPriority::Lowest };
        ctx.add_font(FontInsert::new(script.name, data, vec![fallback]));
    }
}

fn script_data(files: &FontFiles, script: &Script) -> Option<FontData> {
    let mut data = files.open(script.file)?;
    data.tweak.y_offset_factor = script.baseline;

    Some(data)
}

#[cfg(not(target_os = "android"))]
mod embedded {
    macro_rules! embed {
        ($($file:tt)+) => {
            ($($file)+, include_bytes!(concat!("../../assets/fonts/", $($file)+)) as &[u8])
        };
    }

    macro_rules! embed_script {
        ($script:literal, $weight:literal, $baseline:literal) => {
            embed!(script_file!($script, $weight))
        };
    }

    type File = (&'static str, &'static [u8]);

    #[rustfmt::skip]
    const LATIN: [File; 3] = [
        embed!(latin_file!("Regular")),
        embed!(latin_file!("Medium")),
        embed!(latin_file!("Bold")),
    ];

    #[rustfmt::skip]
    const SCRIPTS: [[File; 8]; 3] = [
        scripts!(embed_script, "Regular"),
        scripts!(embed_script, "Medium"),
        scripts!(embed_script, "Bold"),
    ];

    pub(super) fn open(file: &str) -> Option<&'static [u8]> {
        let mut all = LATIN.iter().chain(SCRIPTS.as_flattened());
        all.find(|(name, _)| *name == file).map(|(_, bytes)| *bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_weight_draws_titles_in_other_scripts() {
        let ctx = Context::default();
        install(&ctx, &FontFiles::embedded());

        // Fonts are added on the next pass.
        let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
        output.textures_delta.clear();

        let east_asian = ["仙逆剧场版：弑仙之战", "進擊的巨人", "すずめの戸締まり", "기생충"];
        let other_scripts = ["مرحبا", "שלום", "नमस्ते", "สวัสดี"];
        let fonts = [FontId::proportional(14.0), title(14.0), emphasis(14.0)];

        for font in &fonts {
            for text in east_asian.into_iter().chain(other_scripts) {
                let drawn = ctx.fonts_mut(|f| f.has_glyphs(font, text));
                assert!(drawn, "{font:?} has no glyphs for {text}");
            }
        }
    }

    /// One font per context: in the shared stack a character that several
    /// fonts have would only test the first of them.
    #[test]
    fn every_script_shares_the_latin_baseline() {
        const SIZE: f32 = 1000.0;
        let files = FontFiles::embedded();
        let weights = [(REGULAR, &SCRIPTS_REGULAR), (MEDIUM, &SCRIPTS_MEDIUM), (BOLD, &SCRIPTS_BOLD)];

        let samples = ['م', 'ש', 'न', 'ส', '仙', '擊', 'す', '기'];
        for (plex, scripts) in weights {
            for (script, sample) in scripts.iter().zip(samples) {
                let ctx = Context::default();
                let family = FontFamily::Proportional;
                let mut fonts = egui::FontDefinitions::empty();

                fonts.font_data.insert("plex".into(), files.open(plex).unwrap().into());

                fonts.font_data.insert(script.name.into(), script_data(&files, script).unwrap().into());

                let stack = vec!["plex".to_owned(), script.name.to_owned()];
                fonts.families.insert(family.clone(), stack);
                ctx.set_fonts(fonts);

                let mut output = ctx.run_ui(egui::RawInput::default(), |_| {});
                output.textures_delta.clear();

                let font = FontId::new(SIZE, family);
                let text = format!("A{sample}");

                let galley = ctx.fonts_mut(|f| f.layout_no_wrap(text, font, egui::Color32::WHITE));
                let glyphs = &galley.rows[0].row.glyphs;
                let shown = glyphs[1].pos.y + script.baseline * SIZE;
                let off = (shown - glyphs[0].pos.y) / SIZE;

                assert!(off.abs() < 0.002, "{} is {off:.4} em off the baseline", script.name);
            }
        }
    }
}
