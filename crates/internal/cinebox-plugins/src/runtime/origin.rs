//! Turns what the engine throws into errors about the author's files.

use std::sync::Arc;

use rquickjs::{CaughtError, Exception};
use serde::Deserialize;
use serde_json::Value;

use super::ticks::Watchdog;
use super::{CallError, Failure, StopReason};
use crate::bundle::Bundle;
use crate::compile::trace;
use crate::host::Host;

const NEEDS_LOGIN: &str = "NeedsLogin";
const ENGINE_ERROR: &str = "InternalError";
const OUT_OF_MEMORY: &str = "out of memory";
const MAX_NAME_BYTES: usize = 64;

/// The plugin whose code runs.
#[derive(Clone)]
pub(super) struct Origin {
    pub(super) bundle: Arc<Bundle>,
    pub(super) host: Arc<Host>,
    pub(super) watchdog: Watchdog,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Answer {
    Value(Value),
    Error(Thrown),
}

#[derive(Deserialize)]
struct Thrown {
    name: String,
    message: String,
    stack: String,
}

impl Origin {
    /// What a call gives to the app, from the JSON the bridge answered with.
    pub(super) fn outcome(&self, answer: Result<String, CaughtError<'_>>) -> Result<Value, CallError> {
        // Calls go on until the tick with the verdict is over, and an engine that was interrupted can answer anything.
        if let Some(reason) = self.watchdog.verdict() {
            return Err(CallError::Stopped(reason));
        }

        let json = answer.map_err(|error| self.call_error(&Thrown::from(&error)))?;

        match serde_json::from_str(&json) {
            Ok(Answer::Value(value)) => Ok(value),
            Ok(Answer::Error(thrown)) => Err(self.call_error(&thrown)),
            Err(error) => {
                let message = format!("the answer cannot be read: {error}");
                Err(CallError::Failed(self.failure(&Thrown::without_stack("Error", message))))
            }
        }
    }

    pub(super) fn stop_reason(&self, error: &CaughtError<'_>) -> StopReason {
        let thrown = Thrown::from(error);
        self.fatal(&thrown).unwrap_or_else(|| StopReason::Failed(self.failure(&thrown)))
    }

    fn call_error(&self, thrown: &Thrown) -> CallError {
        if let Some(reason) = self.fatal(thrown) {
            return CallError::Stopped(reason);
        }

        let failure = self.failure(thrown);

        if failure.name == NEEDS_LOGIN {
            return CallError::NeedsLogin(failure.message);
        }

        CallError::Failed(failure)
    }

    fn fatal(&self, thrown: &Thrown) -> Option<StopReason> {
        let is_out_of_memory = thrown.name == ENGINE_ERROR && thrown.message == OUT_OF_MEMORY;
        self.watchdog.verdict().or_else(|| is_out_of_memory.then_some(StopReason::OutOfMemory))
    }

    fn failure(&self, thrown: &Thrown) -> Failure {
        let stack = trace::restore(&thrown.stack, |file| self.bundle.source_map(file));
        let at = trace::first_place(&stack, |file| self.bundle.code(file).is_some());
        let mut name = self.host.redacted(&thrown.name);
        name.truncate(name.floor_char_boundary(MAX_NAME_BYTES));

        Failure { name, message: self.host.redacted(&thrown.message), at, stack: self.host.redacted(&stack) }
    }
}

impl Thrown {
    fn without_stack(name: &str, message: String) -> Self {
        Self { name: name.to_owned(), message, stack: String::new() }
    }
}

impl From<&Exception<'_>> for Thrown {
    fn from(exception: &Exception<'_>) -> Self {
        Self {
            name: exception.as_object().get("name").unwrap_or_else(|_| "Error".to_owned()),
            message: exception.message().unwrap_or_default(),
            stack: exception.stack().unwrap_or_default(),
        }
    }
}

impl From<&CaughtError<'_>> for Thrown {
    fn from(error: &CaughtError<'_>) -> Self {
        match error {
            CaughtError::Exception(exception) => Self::from(exception),
            // What the engine throws when there is no memory left even for an error.
            CaughtError::Value(value) if value.is_null() => Self::without_stack(ENGINE_ERROR, OUT_OF_MEMORY.to_owned()),
            CaughtError::Value(value) => {
                let message = value.as_string().and_then(|text| text.to_string().ok());
                Self::without_stack("Error", message.unwrap_or_else(|| "an unusual value was thrown".to_owned()))
            }
            CaughtError::Error(error) => Self::without_stack("Error", error.to_string()),
        }
    }
}
