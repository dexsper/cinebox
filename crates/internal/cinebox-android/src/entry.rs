//! Where Android enters the library: `JNI_OnLoad` as `System.loadLibrary` loads
//! it, then `android_main` on the thread android-activity starts.

use std::ffi::{CStr, c_void};
use std::sync::Arc;

use cinebox::platform::{Host, Profile};
use eframe::UserEvent;
use jni::JavaVM;
use jni::sys::{JNI_ERR, JNI_VERSION_1_6, jint};
use paranoid_android::Buffer;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use winit::event_loop::EventLoop;
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::platform::android::activity::AndroidApp;

use crate::device::{self, AndroidDevice};
use crate::keys::KeyRouter;
use crate::paused::PausedPainter;
use crate::player::ExoPlayer;
use crate::{fonts, jvm, natives, property};

/// Replaces `cinebox::LOG_FILTER` when set, as in
/// `adb shell setprop debug.cinebox.log debug`. Read once as the library loads,
/// so a change applies from the next start; a value holds at most 91 bytes.
const LOG_FILTER_PROPERTY: &CStr = c"debug.cinebox.log";

/// Registers the methods of `Natives`. An error fails `System.loadLibrary`, so
/// the app stops at once instead of when Java first calls in.
#[expect(unsafe_code, reason = "the JVM looks up `JNI_OnLoad` by its symbol name and hands over its pointer")]
#[unsafe(no_mangle)]
extern "system" fn JNI_OnLoad(vm: *mut jni::sys::JavaVM, _reserved: *mut c_void) -> jint {
    init_logging();

    // SAFETY: the JVM passes its own, valid JavaVM pointer.
    let vm = unsafe { JavaVM::from_raw(vm) };
    match vm.attach_current_thread(natives::register) {
        Ok(()) => JNI_VERSION_1_6,
        Err(error) => {
            tracing::error!(%error, "registering the native methods failed");
            JNI_ERR
        }
    }
}

#[expect(unsafe_code, reason = "android-activity looks up `android_main` by its symbol name")]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let Some(root) = app.internal_data_path() else {
        tracing::error!("Android gave no internal data path; cannot store settings");
        return;
    };

    cinebox_core::paths::set_android_root(root);

    let java = jvm::init(&app);
    let profile = device::profile(java.as_ref());

    let player = java.as_ref().and_then(ExoPlayer::attach);
    let device = AndroidDevice::new(java, profile);

    if let Err(error) = run(app, profile, device, player) {
        tracing::error!(%error, "running eframe application");
    }

    // winit allows one event loop per process, and Android may start the
    // activity again in this same process: only a fresh process starts clean.
    std::process::exit(0);
}

fn run(app: AndroidApp, profile: Profile, device: AndroidDevice, player: Option<ExoPlayer>) -> eframe::Result {
    let android = app.clone();
    let fonts = fonts::files(&app);
    let event_loop = EventLoop::<UserEvent>::with_user_event().with_android_app(app).build()?;

    let player = player.map(|player| Arc::new(player) as Arc<dyn cinebox_player::Player>);
    let host = Host { profile, device: Arc::new(device), player, fonts };

    let mut options = cinebox::native_options();
    // The video plays in a layer below the window and shows through where the app
    // leaves the window clear, which needs an alpha channel.
    options.viewport = options.viewport.with_transparent(true);
    let creator = cinebox::app_creator(host);
    let eframe_app = eframe::create_native(&cinebox::app_name(), options, creator, &event_loop);

    event_loop.run_app(&mut PausedPainter::new(KeyRouter::new(eframe_app), android))?;
    Ok(())
}

fn init_logging() {
    let directives = property::read(LOG_FILTER_PROPERTY);
    let filter = EnvFilter::new(directives.as_deref().unwrap_or(cinebox::LOG_FILTER));

    // The default buffer is LOG_ID_DEFAULT, which liblog before Android 11
    // drops without a word. logcat shows color codes as text.
    let layer = paranoid_android::with_buffer("cinebox", Buffer::Main).with_ansi(false);
    let _ = tracing_subscriber::registry().with(filter).with(layer).try_init();
}
