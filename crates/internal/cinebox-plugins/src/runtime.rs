//! A running plugin: one thread with its own JavaScript engine, and the way to call into it.

mod call;
mod engine;
mod modules;
mod origin;
mod permit;
#[cfg(test)]
mod tests;
mod thread;
mod ticks;

use std::pin::pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::thread::Builder;
use std::time::Duration;

use futures_util::future::{Either, select};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio::time::timeout;
use zeroize::Zeroizing;

use crate::MEBIBYTE;
use crate::bundle::Bundle;
use crate::compile::Location;
use crate::host::Host;
use thread::{Ending, PluginThread};

pub use call::{Call, Target};
pub(crate) use permit::{LostThreads, Permit};

/// Holds the engine's own limit below and leaves the rest to the parsers the plugin calls.
pub(crate) const STACK_BYTES: usize = 4 * MEBIBYTE;
const START_TIMEOUT: Duration = Duration::from_secs(20);

/// How long a thread that was told to stop may take before it is given up.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// What a plugin may use up before it is stopped.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// JavaScript that runs without a pause. Waiting for the network does not count.
    pub(crate) busy: Duration,

    pub(crate) memory_bytes: usize,
}

/// An error thrown by the plugin's code. Secrets from its settings are cut out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{name}: {message}{}", place(.at.as_ref()))]
#[non_exhaustive]
pub struct Failure {
    pub name: String,

    pub message: String,

    /// The place in the plugin's own files.
    pub at: Option<Location>,

    pub stack: String,
}

/// Why a plugin does not run any more.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StopReason {
    #[error("the plugin was closed")]
    Closed,

    #[error("the plugin hung")]
    Hung,

    #[error("the plugin used up its memory")]
    OutOfMemory,

    #[error("the plugin cannot start: {0}")]
    Failed(Failure),

    #[error("the plugin takes too long to start")]
    TooSlow,

    #[error("the plugin crashed")]
    Crashed,

    /// The code says another id or other hosts than the ones the user agreed to.
    #[error("the plugin is not the one that was installed")]
    Changed,

    #[error("the files of the plugin are missing or damaged")]
    Damaged,

    /// The code was compiled by another version of Cinebox, and this one refuses its source.
    #[error("this version of Cinebox cannot compile the plugin: {0}")]
    CannotCompile(String),

    /// No thread or no memory for an engine, or too many plugins hung in a way that nothing could end them.
    #[error("there is no room to run the plugin, Cinebox has to be restarted")]
    NoRoom,

    #[error("Cinebox went down while the plugin was starting")]
    AppCrashed,
}

/// Why a call gave no answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CallError {
    /// The plugin wants the user to look into its settings.
    #[error("the plugin needs a login: {0}")]
    NeedsLogin(String),

    #[error(transparent)]
    Failed(Failure),

    #[error("the plugin takes too long to answer")]
    TimedOut,

    #[error(transparent)]
    Stopped(StopReason),

    #[error("the plugin is turned off or not installed")]
    Unavailable,

    /// The plugin answered with something the app cannot use. `reason` names the field and never shows its value.
    #[error("the plugin gave a wrong {what}: {reason}")]
    WrongAnswer { what: &'static str, reason: String },
}

/// Everything a plugin's thread starts with.
pub(crate) struct Start {
    pub(crate) bundle: Arc<Bundle>,

    pub(crate) host: Arc<Host>,

    /// Language and settings, as [`Runner::configure`] takes them.
    pub(crate) config: Zeroizing<String>,

    pub(crate) limits: Limits,
}

/// The app's end of a running plugin. Dropping it stops the plugin.
#[derive(Debug)]
pub(crate) struct Runner {
    commands: mpsc::UnboundedSender<Command>,

    thread: Arc<PluginThread>,

    // Only has to give every call another number, so `Relaxed` is enough.
    next_call: AtomicI64,
}

enum Command {
    Call(Request),
    Cancel(i64),
    Configure(Zeroizing<String>),
    Stop,
}

/// A call on its way to the thread of the plugin.
struct Request {
    id: i64,

    /// Names that lead to the function, as [`Target::path`] gives them.
    path: Vec<String>,

    input: String,

    reply: oneshot::Sender<Result<Value, CallError>>,
}

struct CancelOnDrop<'runner> {
    commands: &'runner mpsc::UnboundedSender<Command>,

    // `None` once there is nothing to cancel.
    id: Option<i64>,
}

/// Where the plugin's author should look, as the end of an error message.
fn place(at: Option<&Location>) -> String {
    at.map(|at| format!(" ({at})")).unwrap_or_default()
}

impl Default for Limits {
    fn default() -> Self {
        Self { busy: Duration::from_secs(5), memory_bytes: 64 * MEBIBYTE }
    }
}

impl StopReason {
    /// Whether the code is to blame, so that it would fail again on any other day.
    pub(crate) fn is_fault_of_code(&self) -> bool {
        match self {
            Self::Hung
            | Self::OutOfMemory
            | Self::Failed(_)
            | Self::TooSlow
            | Self::Crashed
            | Self::Changed
            | Self::CannotCompile(_)
            | Self::AppCrashed => true,
            Self::Closed | Self::Damaged | Self::NoRoom => false,
        }
    }
}

impl Runner {
    /// Also gives what the plugin passed to `definePlugin`, as JSON.
    ///
    /// Nothing here waits longer than [`START_TIMEOUT`], even if the thread never answers.
    pub(crate) async fn start(start: Start, permit: Permit) -> Result<(Self, String), StopReason> {
        let (ready, description) = oneshot::channel();
        let runner = Self::spawn(start, permit, ready)?;

        // Dropping the runner is what ends the thread when the start fails.
        let description = timeout(START_TIMEOUT, runner.description(description)).await;
        let description = description.unwrap_or(Err(StopReason::TooSlow))?;

        Ok((runner, description))
    }

    fn spawn(start: Start, permit: Permit, ready: oneshot::Sender<String>) -> Result<Self, StopReason> {
        let (commands, received) = mpsc::unbounded_channel();
        let thread = Arc::new(PluginThread::new(permit, start.limits.busy));

        let ending = Ending::new(Arc::clone(&thread));
        let pulse = Arc::clone(&thread.pulse);
        let builder = Builder::new().name("plugin".to_owned()).stack_size(STACK_BYTES);
        let spawned = builder.spawn(move || ending.tell(engine::run(start, received, ready, pulse)));

        if let Err(error) = spawned {
            tracing::warn!(%error, "cannot start the thread of a plugin");
            return Err(StopReason::NoRoom);
        }

        Ok(Self { commands, thread, next_call: AtomicI64::new(1) })
    }

    async fn description(&self, description: oneshot::Receiver<String>) -> Result<String, StopReason> {
        match select(description, pin!(self.ended())).await {
            Either::Left((Ok(description), _)) => Ok(description),
            Either::Left((Err(_), ended)) => Err(ended.await),
            Either::Right((reason, _)) => Err(reason),
        }
    }

    /// Dropping the future, or running out of time, cancels the call and its requests.
    ///
    /// After [`CallError::Stopped`] nothing more comes from the plugin, and [`Self::stop_reason`] gives the same
    /// reason.
    pub(crate) async fn call(&self, call: &Call) -> Result<Value, CallError> {
        let id = self.next_call.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        let request = Request { id, path: call.target.path(), input: call.input(), reply };

        if self.commands.send(Command::Call(request)).is_err() {
            return Err(CallError::Stopped(self.ended().await));
        }

        let mut cancel = CancelOnDrop { commands: &self.commands, id: Some(id) };
        let end = pin!(self.ended());
        let answered = select(answer, end);

        let Ok(answered) = timeout(call.timeout, answered).await else { return Err(CallError::TimedOut) };

        cancel.id = None;

        match answered {
            // The thread says this a moment before it ends, and `stop_reason` knows nothing until it does.
            Either::Left((Ok(Err(CallError::Stopped(_))) | Err(_), ended)) => Err(CallError::Stopped(ended.await)),
            Either::Left((Ok(outcome), _)) => outcome,
            // The thread hung in a place where it cannot even say that it is stopped.
            Either::Right((reason, _)) => Err(CallError::Stopped(reason)),
        }
    }

    /// `config` is JSON with the `language` and the `settings` that take the place of the current ones.
    pub(crate) fn configure(&self, config: Zeroizing<String>) {
        if self.commands.send(Command::Configure(config)).is_err() {
            tracing::debug!("the plugin stopped before it got its new settings");
        }
    }

    /// Calls that wait for an answer get [`StopReason::Closed`]. A thread that does not end within [`STOP_TIMEOUT`] is
    /// given up.
    pub(crate) async fn end(&self) {
        // The code that runs is interrupted by the flag, and a thread that waits is woken by the command.
        self.thread.pulse.stop();

        if self.commands.send(Command::Stop).is_err() {
            tracing::debug!("the plugin had stopped before it was told to");
        }

        if timeout(STOP_TIMEOUT, self.ended()).await.is_err() {
            tracing::warn!("a plugin does not stop, its thread goes on alone");
            self.thread.give_up(StopReason::Closed);
        }
    }

    /// `None` while the plugin runs.
    pub(crate) fn stop_reason(&self) -> Option<StopReason> {
        self.thread.stop_reason()
    }

    /// Waits until the thread is gone, or hangs in a place where nothing can end it and is given up.
    ///
    /// Somebody has to wait here as long as the plugin runs, or such a hang goes unnoticed.
    pub(crate) async fn ended(&self) -> StopReason {
        self.thread.ended().await
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        // The thread sees its commands end too, but only once the code it runs comes to a pause.
        self.thread.give_up(StopReason::Closed);
    }
}

impl Drop for CancelOnDrop<'_> {
    fn drop(&mut self) {
        let Some(id) = self.id else { return };

        if self.commands.send(Command::Cancel(id)).is_err() {
            tracing::debug!("the plugin stopped before its call was cancelled");
        }
    }
}
