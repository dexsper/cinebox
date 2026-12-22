//! Android entry point, for TVs and handhelds. Everything else is the shared `cinebox` app.
//!
//! `CineboxActivity` (a `NativeActivity`) loads this library and calls `android_main`.
//! The JNI contract with the Java side and the native methods also build on the host,
//! where their tests check them against android/jni-contract.json.

#[cfg_attr(not(target_os = "android"), expect(dead_code, reason = "only Android calls the Java methods"))]
mod contract;
#[cfg_attr(not(target_os = "android"), expect(dead_code, reason = "only Android reads the events back"))]
mod events;
#[cfg_attr(not(target_os = "android"), expect(dead_code, reason = "only Android registers the natives"))]
mod natives;

#[cfg(target_os = "android")]
mod device;
#[cfg(target_os = "android")]
mod entry;
#[cfg(target_os = "android")]
mod fonts;
#[cfg(target_os = "android")]
mod jvm;
#[cfg(target_os = "android")]
mod keys;
#[cfg(target_os = "android")]
mod paused;
#[cfg(target_os = "android")]
mod player;
#[cfg(target_os = "android")]
mod property;
