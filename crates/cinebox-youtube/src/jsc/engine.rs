//! A `QuickJS` runtime that has run one preprocessed player and holds its `n` and `sig` solvers.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Context, Function, Object, Persistent, Runtime};

use super::JsError;

const KIBIBYTE: usize = 1_024;
const MEMORY_LIMIT_BYTES: usize = 256 * KIBIBYTE * KIBIBYTE;
const STACK_LIMIT_BYTES: usize = 4 * KIBIBYTE * KIBIBYTE;
/// Running the whole player takes about half a second on a PC; a slow TV box gets ten times that.
const LOAD_BUDGET: Duration = Duration::from_secs(10);
/// One challenge takes milliseconds; anything longer is a loop the player set up against us.
const SOLVE_BUDGET: Duration = Duration::from_secs(2);

/// Which url parameter a challenge comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Challenge {
    N,
    Sig,
}

impl Challenge {
    const fn field(self) -> &'static str {
        match self {
            Self::N => "n",
            Self::Sig => "sig",
        }
    }
}

pub(crate) struct Engine {
    context: Context,
    solvers: Persistent<Object<'static>>,
    deadline: Arc<Deadline>,
    // Dropped after `context` and `solvers`, which must not outlive it.
    _runtime: Runtime,
}

impl Engine {
    /// Run a preprocessed player and keep the runtime with its solvers.
    pub(crate) fn load(preprocessed: &str) -> Result<Self, JsError> {
        let runtime = Runtime::new().map_err(eval_error)?;
        let deadline = Arc::new(Deadline::new());
        let handler_deadline = Arc::clone(&deadline);

        runtime.set_memory_limit(MEMORY_LIMIT_BYTES);
        runtime.set_max_stack_size(STACK_LIMIT_BYTES);
        runtime.set_interrupt_handler(Some(Box::new(move || handler_deadline.is_past())));

        let context = Context::full(&runtime).map_err(eval_error)?;
        let source = wrap(preprocessed);

        deadline.arm(LOAD_BUDGET);

        let solvers = context.with(|ctx| {
            let run: Function<'_> = ctx.eval(source).catch(&ctx).map_err(eval_error)?;
            let result = Object::new(ctx.clone()).map_err(eval_error)?;

            run.call::<_, ()>((result.clone(),)).catch(&ctx).map_err(eval_error)?;

            Ok::<_, JsError>(Persistent::save(&ctx, result))
        })?;

        Ok(Self { context, solvers, deadline, _runtime: runtime })
    }

    /// Solve one challenge with the player's own code.
    pub(crate) fn solve(&self, challenge: Challenge, input: &str) -> Result<String, JsError> {
        self.deadline.arm(SOLVE_BUDGET);

        self.context.with(|ctx| {
            let solvers = self.solvers.clone().restore(&ctx).map_err(eval_error)?;
            let solver: Function<'_> = solvers.get(challenge.field()).catch(&ctx).map_err(eval_error)?;

            solver.call::<_, String>((input,)).catch(&ctx).map_err(eval_error)
        })
    }
}

/// When the running script must stop, in milliseconds since `start`.
struct Deadline {
    start: Instant,
    at_millis: AtomicU64,
}

impl Deadline {
    fn new() -> Self {
        Self { start: Instant::now(), at_millis: AtomicU64::new(u64::MAX) }
    }

    fn arm(&self, budget: Duration) {
        let at = self.start.elapsed().saturating_add(budget);
        let at_millis = u64::try_from(at.as_millis()).unwrap_or(u64::MAX);

        // Relaxed is enough: the handler runs on the thread that armed it, inside the same `with` call.
        self.at_millis.store(at_millis, Ordering::Relaxed);
    }

    fn is_past(&self) -> bool {
        let now_millis = u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX);

        now_millis > self.at_millis.load(Ordering::Relaxed)
    }
}

/// `Function("_result", code)` as EJS `getFromPrepared` builds it.
fn wrap(preprocessed: &str) -> String {
    const HEAD: &str = "(function (_result) {\n";
    const TAIL: &str = "\n})";

    let mut source = String::with_capacity(HEAD.len() + preprocessed.len() + TAIL.len());
    source.push_str(HEAD);
    source.push_str(preprocessed);
    source.push_str(TAIL);
    source
}

fn eval_error(error: impl fmt::Display) -> JsError {
    JsError::Eval(error.to_string())
}
