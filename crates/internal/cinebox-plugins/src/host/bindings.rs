//! The functions the built-in JavaScript modules call. Plugins never see them directly.
//!
//! The engine passes arguments by value, so the closures below only lend them to functions that borrow.

mod bytes;
mod crypto;
mod documents;
mod fetch;
mod pending;
mod storage;
mod text;

use std::fmt::Display;
use std::sync::Arc;

use rquickjs::convert::List;
use rquickjs::function::Func;
use rquickjs::module::{Declarations, Exports, ModuleDef};
use rquickjs::runtime::UserDataGuard;
use rquickjs::{Ctx, Error, Exception, IntoJs, JsLifetime, Object, Result, Value};
use tracing::Level;

use super::html::LiveBytes;
use super::{Host, Services};
use pending::Pending;

const EXPORT: &str = "native";

#[derive(JsLifetime)]
struct Shared {
    host: Arc<Host>,
    pending: Pending,
    live: LiveBytes,
}

/// The module with everything the app does for JavaScript, as one object. It works only after [`install`].
pub(crate) struct NativeModule;

/// `null` when there is nothing. A bare `Option` would become `undefined`.
struct OrNull<T>(Option<T>);

impl ModuleDef for NativeModule {
    fn declare(declarations: &Declarations<'_>) -> Result<()> {
        declarations.declare(EXPORT)?;

        Ok(())
    }

    fn evaluate<'js>(ctx: &Ctx<'js>, exports: &Exports<'js>) -> Result<()> {
        let native = Object::new(ctx.clone())?;
        add_log(&native)?;
        text::add(&native)?;
        pending::add(&native)?;
        fetch::add(&native)?;
        storage::add(&native)?;
        documents::add(&native)?;
        crypto::add(&native)?;
        exports.export(EXPORT, native)?;

        Ok(())
    }
}

impl<'js, T: IntoJs<'js>> IntoJs<'js> for OrNull<T> {
    fn into_js(self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
        self.0.map_or_else(|| Ok(Value::new_null(ctx.clone())), |value| value.into_js(ctx))
    }
}

/// Tuples as arrays of a name and a value.
fn to_lists(pairs: Vec<(String, String)>) -> Vec<List<(String, String)>> {
    pairs.into_iter().map(List).collect()
}

/// Leaves out what is no pair: a plugin that changes the prototypes of the web platform can put anything there.
fn from_lists(lists: Vec<Vec<String>>) -> Vec<(String, String)> {
    let pairs = lists.into_iter().filter_map(|list| <[String; 2]>::try_from(list).ok());
    pairs.map(|[name, value]| (name, value)).collect()
}

/// Shows the text of an error to JavaScript as a `TypeError`.
fn thrown<T>(ctx: &Ctx<'_>, result: std::result::Result<T, impl Display>) -> Result<T> {
    result.map_err(|error| Exception::throw_type(ctx, &error.to_string()))
}

fn shared<'a>(ctx: &'a Ctx<'_>) -> Result<UserDataGuard<'a, Shared>> {
    ctx.userdata().ok_or(Error::Unknown)
}

/// Fails while the plugin only describes itself.
fn services(ctx: &Ctx<'_>) -> Result<Services> {
    let services = shared(ctx)?.host.services();
    thrown(ctx, services.ok_or("the network and the storage cannot be used while the plugin is only loading"))
}

fn log(ctx: &Ctx<'_>, level: Level, line: &str) -> Result<()> {
    shared(ctx)?.host.log(level, line);

    Ok(())
}

fn add_log<'js>(native: &Object<'js>) -> Result<()> {
    let log = |ctx: Ctx<'js>, level: String, line: String| log(&ctx, level.parse().unwrap_or(Level::INFO), &line);
    native.set("log", Func::from(log))
}

/// Connects [`NativeModule`] to `host`.
pub(crate) fn install(ctx: &Ctx<'_>, host: Arc<Host>) -> Result<()> {
    let shared = Shared { host, pending: Pending::default(), live: LiveBytes::default() };
    ctx.store_userdata(shared).map_err(|_| Error::Unknown)?;

    Ok(())
}
