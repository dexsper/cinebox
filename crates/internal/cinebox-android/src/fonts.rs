//! The app's fonts from the APK's `assets/fonts`, which `scripts/android-build.sh` fills.

use std::ffi::CString;

use cinebox::platform::FontFiles;
use winit::platform::android::activity::AndroidApp;
use winit::platform::android::activity::ndk::asset::AssetManager;

pub(crate) fn files(app: &AndroidApp) -> FontFiles {
    let assets = app.asset_manager();
    FontFiles::new(move |file| open(&assets, file))
}

/// Leaked, since egui keeps the fonts until the process exits. The fonts are stored
/// uncompressed, so the buffer maps the APK instead of inflating a copy.
fn open(assets: &AssetManager, file: &str) -> Option<&'static [u8]> {
    let path = CString::new(format!("fonts/{file}")).ok()?;
    let asset = assets.open(&path)?;

    match Box::leak(Box::new(asset)).buffer() {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            tracing::error!(%error, file, "mapping a font asset");
            None
        }
    }
}
