//! What happens on the thread of a plugin.

use std::pin::pin;
use std::rc::Rc;
use std::sync::Arc;

use futures_util::future::{Either, select};
use rquickjs::module::{Declared, Evaluated};
use rquickjs::{
    AsyncContext, AsyncRuntime, CatchResultExt, CaughtError, Ctx, Exception, Function, JobError, Module, Promise,
    Result,
};
use tokio::sync::{Notify, mpsc, oneshot};

use super::modules::{self, BRIDGE_MODULE, Modules, WEB_MODULE};
use super::origin::Origin;
use super::ticks::{Pulse, Ticked, Watchdog};
use super::{CallError, Command, Request, Start, StopReason};
use crate::MEBIBYTE;
use crate::bundle::API_MODULE;
use crate::host;

const JS_STACK_BYTES: usize = MEBIBYTE;

struct Bridge<'js> {
    invoke: Function<'js>,

    cancel: Function<'js>,

    configure: Function<'js>,

    // What the plugin passed to `definePlugin`, as JSON.
    description: String,
}

impl<'js> Bridge<'js> {
    async fn load(ctx: &Ctx<'js>, origin: &Origin, config: &str) -> Result<Self> {
        host::install(ctx, Arc::clone(&origin.host))?;
        evaluate(modules::declare_built_in(ctx, WEB_MODULE)?).await?;
        evaluate(modules::declare_built_in(ctx, API_MODULE)?).await?;

        let bridge = evaluate(modules::declare_built_in(ctx, BRIDGE_MODULE)?).await?.namespace()?;
        let configure: Function<'js> = bridge.get("configure")?;
        configure.call::<_, ()>((config,))?;

        let entry = origin.bundle.entry();
        let code = origin.bundle.code(entry).unwrap_or_default();
        evaluate(Module::declare(ctx.clone(), entry, code)?).await?;

        let describe: Function<'js> = bridge.get("describe")?;
        let description = describe.call(())?;

        Ok(Self { invoke: bridge.get("invoke")?, cancel: bridge.get("cancel")?, configure, description })
    }
}

async fn evaluate(module: Module<'_, Declared>) -> Result<Module<'_, Evaluated>> {
    let (module, done) = module.eval()?;
    done.into_future::<()>().await?;

    Ok(module)
}

async fn answer<'js>(
    ctx: Ctx<'js>,
    invoke: Function<'js>,
    request: Request,
    origin: Origin,
    out_of_memory: Rc<Notify>,
) {
    let Request { id, path, input, reply } = request;
    let answer = async { invoke.call::<_, Promise<'js>>((id, path, input))?.into_future().await };
    let outcome = origin.outcome(answer.await.catch(&ctx));

    if outcome == Err(CallError::Stopped(StopReason::OutOfMemory)) {
        out_of_memory.notify_one();
    }

    if reply.send(outcome).is_err() {
        tracing::debug!("a plugin answered too late");
    }
}

async fn serve<'js>(
    ctx: &Ctx<'js>,
    origin: &Origin,
    bridge: Bridge<'js>,
    mut commands: mpsc::UnboundedReceiver<Command>,
    ready: oneshot::Sender<String>,
) -> StopReason {
    let Bridge { invoke, cancel, configure, description } = bridge;

    if ready.send(description).is_err() {
        return StopReason::Closed;
    }

    let out_of_memory = Rc::new(Notify::new());

    loop {
        let command = match select(pin!(commands.recv()), pin!(out_of_memory.notified())).await {
            Either::Left((Some(command), _)) => command,
            Either::Left((None, _)) => return StopReason::Closed,
            Either::Right(_) => return StopReason::OutOfMemory,
        };

        let told = match command {
            Command::Call(request) => {
                ctx.spawn(answer(ctx.clone(), invoke.clone(), request, origin.clone(), Rc::clone(&out_of_memory)));

                Ok(())
            }
            Command::Cancel(id) => cancel.call::<_, ()>((id,)),
            Command::Configure(config) => configure.call::<_, ()>((config.as_str(),)),
            Command::Stop => return StopReason::Closed,
        };

        if let Err(error) = told.catch(ctx) {
            return origin.stop_reason(&error);
        }
    }
}

fn caught(value: rquickjs::Value<'_>) -> CaughtError<'_> {
    let exception = value.as_object().and_then(|object| Exception::from_object(object.clone()));
    exception.map_or(CaughtError::Value(value), CaughtError::Exception)
}

async fn uncaught(context: &AsyncContext, origin: &Origin, error: JobError) -> StopReason {
    let reason = context.async_with(async |ctx| match error.into_value(&ctx) {
        Ok(value) => origin.stop_reason(&caught(value)),
        Err(error) => origin.stop_reason(&CaughtError::Error(error)),
    });
    reason.await.unwrap_or(StopReason::Crashed)
}

async fn live(
    start: Start,
    commands: mpsc::UnboundedReceiver<Command>,
    mut ready: oneshot::Sender<String>,
    watchdog: Watchdog,
) -> StopReason {
    let Start { bundle, host, config, limits } = start;
    let origin = Origin { bundle: Arc::clone(&bundle), host, watchdog: watchdog.clone() };

    let Ok(engine) = AsyncRuntime::new() else { return StopReason::NoRoom };

    engine.set_memory_limit(limits.memory_bytes).await;
    engine.set_max_stack_size(JS_STACK_BYTES).await;
    engine.set_interrupt_handler(Some(Box::new(move || watchdog.must_interrupt()))).await;
    engine.set_loader(Modules(Arc::clone(&bundle)), Modules(bundle)).await;

    let Ok(context) = AsyncContext::full(&engine).await else { return StopReason::NoRoom };

    let life = context.async_with(async |ctx| {
        let loading = async { Bridge::load(&ctx, &origin, &config).await.catch(&ctx) };

        // The app gives up on a start by dropping its end of `ready`. If the plugin waits for something that never
        // comes, nothing else wakes this thread.
        let bridge = match select(pin!(loading), pin!(ready.closed())).await {
            Either::Left((Ok(bridge), _)) => bridge,
            Either::Left((Err(error), _)) => return origin.stop_reason(&error),
            Either::Right(_) => return StopReason::Closed,
        };

        serve(&ctx, &origin, bridge, commands, ready).await
    });

    match life.await {
        Ok(reason) => reason,
        // In practice memory ran out between two calls, where nothing of the plugin could catch the error.
        Err(error) => uncaught(&context, &origin, error).await,
    }
}

/// Returns only when the app closes the plugin or something breaks.
pub(super) fn run(
    start: Start,
    commands: mpsc::UnboundedReceiver<Command>,
    ready: oneshot::Sender<String>,
    pulse: Arc<Pulse>,
) -> StopReason {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_time().build() else {
        return StopReason::NoRoom;
    };

    let watchdog = Watchdog::new(start.limits.busy, pulse);
    let life = Box::pin(live(start, commands, ready, watchdog.clone()));

    runtime.block_on(Ticked { life, watchdog })
}
