//! Android entry point, for TVs and handhelds. Everything else is the shared `cinebox` app.
//!
//! `CineboxActivity` (a `NativeActivity`) loads this library and calls [`android_main`].

#![cfg(target_os = "android")]

mod device;
mod events;
mod fonts;
mod jvm;
mod keys;
mod natives;
mod paused;
mod player;

use std::sync::Arc;

use cinebox::platform::{Host, Profile};
use eframe::UserEvent;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use winit::event_loop::EventLoop;
use winit::platform::android::EventLoopBuilderExtAndroid;
use winit::platform::android::activity::AndroidApp;

use device::AndroidDevice;
use keys::KeyRouter;
use paused::PausedPainter;
use player::ExoPlayer;

#[expect(unsafe_code, reason = "android-activity looks up `android_main` by its symbol name")]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    init_logging();

    let Some(root) = app.internal_data_path() else {
        tracing::error!("Android gave no internal data path; cannot store settings");
        return;
    };
    cinebox_core::paths::set_android_root(root);

    let java = jvm::init(&app);
    let profile = device::profile(java.as_ref());
    let player = java.as_ref().and_then(ExoPlayer::attach);
    let device = AndroidDevice::new(java);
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
    let filter = EnvFilter::new("cinebox=info,cinebox_android=info");
    let _ = tracing_subscriber::registry().with(filter).with(paranoid_android::layer("cinebox")).try_init();
}
