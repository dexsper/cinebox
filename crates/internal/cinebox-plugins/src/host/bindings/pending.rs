//! Timers, and the way to give up on them and on requests.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use futures_util::future::{AbortHandle, Abortable};
use rquickjs::function::{Async, Func};
use rquickjs::{Ctx, Object, Result};

use super::shared;

/// Timers and requests JavaScript may give up on, by the number it gave them.
#[derive(Debug, Clone, Default)]
pub(super) struct Pending(Rc<RefCell<HashMap<i64, AbortHandle>>>);

impl Pending {
    /// `None` when `cancel(id)` came before the end of `future`.
    pub(super) async fn run<T>(&self, id: i64, future: impl Future<Output = T>) -> Option<T> {
        let (handle, registration) = AbortHandle::new_pair();
        self.0.borrow_mut().insert(id, handle);
        let outcome = Abortable::new(future, registration).await;
        self.0.borrow_mut().remove(&id);

        outcome.ok()
    }

    fn cancel(&self, id: i64) {
        if let Some(handle) = self.0.borrow_mut().remove(&id) {
            handle.abort();
        }
    }
}

async fn sleep(ctx: Ctx<'_>, id: i64, milliseconds: u32) -> Result<()> {
    let pending = shared(&ctx)?.pending.clone();

    // A cancelled timer ends early like any other: JavaScript itself knows which ones it cancelled.
    pending.run(id, tokio::time::sleep(Duration::from_millis(milliseconds.into()))).await;

    Ok(())
}

fn cancel(ctx: &Ctx<'_>, id: i64) -> Result<()> {
    shared(ctx)?.pending.cancel(id);

    Ok(())
}

pub(super) fn add<'js>(native: &Object<'js>) -> Result<()> {
    native.set("sleep", Func::from(Async(sleep)))?;
    native.set("cancel", Func::from(|ctx: Ctx<'js>, id: i64| cancel(&ctx, id)))?;

    Ok(())
}
