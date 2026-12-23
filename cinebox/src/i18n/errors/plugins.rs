//! What goes wrong with plugins, worded for the viewer. Mistakes of a plugin's author stay in the small print.

use cinebox_plugins::{
    BuildError, CallError, LookError, ManifestError, PackageError, RecordsError, RegistryError, SettingError,
    StopReason,
};
use rust_i18n::t;

use super::{UserError, advised, brief};
use crate::app::nav::SettingsPage;

pub(super) fn registry(error: &RegistryError) -> UserError {
    match error {
        RegistryError::Look(error) => look(error),
        RegistryError::Setting(SettingError::NotAnAddress(_)) => brief("plugin_bad_address"),
        RegistryError::Records(RecordsError::Damaged { .. }) => brief("plugins_damaged"),
        RegistryError::Records(RecordsError::Newer { .. }) => advised("plugins_newer"),
        RegistryError::InUse(_) => advised("plugins_in_use"),
        RegistryError::Folder { .. } | RegistryError::Code(_) | RegistryError::Records(_) => brief("plugins_folder"),
        RegistryError::Store(_) => brief("store"),
        RegistryError::NotInstalled(_)
        | RegistryError::Outdated(_)
        | RegistryError::NoLink(_)
        | RegistryError::NoUpdate(_)
        | RegistryError::NeedsConsent(_)
        | RegistryError::Setting(_) => advised("plugin_outdated"),
        RegistryError::Interrupted(_) => brief("plugins_interrupted"),
        _ => UserError::new(t!("common.failed")),
    }
}

fn look(error: &LookError) -> UserError {
    match error {
        LookError::NotALink => brief("plugin_not_a_link"),
        LookError::Build(error) => build(error),
        LookError::DoesNotStart(reason) => brief("plugin_does_not_start").hint(obstacle(reason)),
        LookError::OtherPlugin(plugin) => UserError::new(t!("error.plugin_other", plugin = plugin)),
        _ => UserError::new(t!("common.failed")),
    }
}

fn build(error: &BuildError) -> UserError {
    match error {
        BuildError::Package(error) => package(error),
        BuildError::Manifest(ManifestError::NewerApi(_)) => advised("plugin_newer_api"),
        BuildError::TooBig => brief("plugin_too_big"),
        BuildError::Manifest(_) | BuildError::Compile(_) | BuildError::NotFound { .. } | BuildError::Foreign { .. } => {
            advised("plugin_mistake")
        }
        _ => UserError::new(t!("common.failed")),
    }
}

fn package(error: &PackageError) -> UserError {
    match error {
        PackageError::NotHttps => brief("plugin_not_https"),
        PackageError::Download(_) | PackageError::TimedOut | PackageError::TooManyRedirects => {
            advised("plugin_offline")
        }
        PackageError::Status { status, file } => {
            UserError::new(t!("error.plugin_status", status = status, file = file)).hint(t!("error.plugin_status_hint"))
        }
        PackageError::TooBig => brief("plugin_too_big"),
        PackageError::NotAPlugin
        | PackageError::NotText(_)
        | PackageError::Archive(_)
        | PackageError::Unpack(_)
        | PackageError::Escapes(_)
        | PackageError::NoIndex => advised("plugin_not_a_plugin"),
        _ => UserError::new(t!("common.failed")),
    }
}

fn login(message: &str) -> UserError {
    let user = brief("plugin_needs_login").fix(SettingsPage::Plugins);
    UserError { hint: said(message), ..user }
}

pub(super) fn call(error: &CallError) -> UserError {
    match error {
        CallError::NeedsLogin(message) => login(message),
        CallError::Failed(failure) => UserError { hint: said(&failure.message), ..brief("plugin_failed") },
        CallError::TimedOut => brief("plugin_timed_out"),
        CallError::WrongAnswer { .. } => brief("plugin_wrong_answer"),
        // These two go away on their own or with a restart of the app.
        CallError::Stopped(reason @ (StopReason::Closed | StopReason::NoRoom)) => stop(reason),
        CallError::Stopped(reason) => stop(reason).fix(SettingsPage::Plugins),
        CallError::Unavailable => brief("plugin_off").fix(SettingsPage::Plugins),
        _ => UserError::new(t!("common.failed")),
    }
}

pub(super) fn stop(reason: &StopReason) -> UserError {
    match reason {
        StopReason::Closed => brief("plugin_closed"),
        StopReason::Hung => brief("plugin_hung"),
        StopReason::OutOfMemory => brief("plugin_out_of_memory"),
        StopReason::Failed(failure) => UserError { hint: said(&failure.message), ..brief("plugin_start_failed") },
        StopReason::TooSlow => brief("plugin_too_slow"),
        StopReason::Crashed => brief("plugin_crashed"),
        StopReason::Changed => brief("plugin_changed"),
        StopReason::Damaged => brief("plugin_damaged"),
        StopReason::CannotCompile(_) => brief("plugin_cannot_compile"),
        StopReason::NoRoom => brief("plugin_no_room"),
        StopReason::AppCrashed => brief("plugin_app_crashed"),
        _ => UserError::new(t!("common.failed")),
    }
}

/// Why a plugin does not start, for a text that has said so already.
fn obstacle(reason: &StopReason) -> String {
    let error = stop(reason);

    // Only a failure of the plugin's own code has a hint: what the plugin said.
    error.hint.unwrap_or(error.title)
}

/// What the plugin itself said about its failure.
fn said(message: &str) -> Option<String> {
    let message = message.trim();

    (!message.is_empty()).then(|| message.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_message_of_a_plugin_is_no_hint() {
        assert_eq!(call(&CallError::NeedsLogin(" ".to_owned())).hint, None);
        assert_eq!(call(&CallError::NeedsLogin("No token".to_owned())).hint.as_deref(), Some("No token"));
    }

    #[test]
    fn a_plugin_that_needs_a_login_points_to_its_settings() {
        let error = CallError::NeedsLogin("No token".to_owned());

        let user = call(&error);

        assert_eq!(user.fix, Some(SettingsPage::Plugins));
    }

    #[test]
    fn a_plugin_that_stays_stopped_points_to_its_settings() {
        let user = call(&CallError::Stopped(StopReason::Hung));

        assert_eq!(user.fix, Some(SettingsPage::Plugins));
    }

    #[test]
    fn a_plugin_that_was_just_closed_can_be_asked_again() {
        let user = call(&CallError::Stopped(StopReason::Closed));

        assert_eq!(user.fix, None);
    }

    #[test]
    fn a_wrong_answer_of_a_plugin_has_its_own_text() {
        let _guard = crate::i18n::lock_locale();
        let error = CallError::WrongAnswer { what: "stream", reason: "no url".to_owned() };

        let user = call(&error);

        assert_eq!(user.title, t!("error.plugin_wrong_answer"));
    }

    #[test]
    fn a_plugin_that_does_not_start_says_why() {
        let error = RegistryError::Look(LookError::DoesNotStart(StopReason::Hung));

        assert_eq!(registry(&error).hint, Some(brief("plugin_hung").title));
    }
}
