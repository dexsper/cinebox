//! Values the plugin keeps between runs.

use std::sync::Arc;

use rquickjs::function::{Async, Func};
use rquickjs::{Ctx, Object, Result};

use super::{services, shared, thrown};
use crate::host::Services;
use crate::manifest::PluginId;
use crate::store::{Store, StoreError};

async fn on_store<T, F>(ctx: &Ctx<'_>, work: impl FnOnce(Store, PluginId) -> F) -> Result<T>
where
    T: Send + 'static,
    F: Future<Output = std::result::Result<T, StoreError>> + Send + 'static,
{
    let Services { runtime, store, .. } = services(ctx)?;
    let host = Arc::clone(&shared(ctx)?.host);
    let work = work(store, host.plugin.clone());

    // On the runtime of the app the work is finished even when JavaScript stops waiting for it.
    let done = thrown(ctx, runtime.spawn(async move { host.while_open(work).await }).await)?;
    let done = thrown(ctx, done.ok_or("the plugin is closed"))?;

    thrown(ctx, done)
}

async fn get(ctx: Ctx<'_>, key: String) -> Result<Option<String>> {
    on_store(&ctx, |store, plugin| async move { store.get(&plugin, &key).await }).await
}

async fn set(ctx: Ctx<'_>, key: String, value: String) -> Result<()> {
    on_store(&ctx, |store, plugin| async move { store.set(&plugin, &key, &value).await }).await
}

async fn remove(ctx: Ctx<'_>, key: String) -> Result<()> {
    on_store(&ctx, |store, plugin| async move { store.remove(&plugin, &key).await }).await
}

async fn keys(ctx: Ctx<'_>) -> Result<Vec<String>> {
    on_store(&ctx, |store, plugin| async move { store.keys(&plugin).await }).await
}

pub(super) fn add(native: &Object<'_>) -> Result<()> {
    let storage = Object::new(native.ctx().clone())?;
    storage.set("get", Func::from(Async(get)))?;
    storage.set("set", Func::from(Async(set)))?;
    storage.set("remove", Func::from(Async(remove)))?;
    storage.set("keys", Func::from(Async(keys)))?;

    native.set("storage", storage)
}
