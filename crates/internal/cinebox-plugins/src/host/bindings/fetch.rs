//! `fetch`. Its requests run on the app's own runtime.

use std::sync::Arc;

use rquickjs::function::{Async, Func};
use rquickjs::{Ctx, Exception, Object, Result};
use tokio::task::{JoinError, JoinHandle};

use super::bytes::Bytes;
use super::{from_lists, services, shared, thrown, to_lists};
use crate::host::Services;
use crate::host::web::{FetchAnswer, FetchRequest, RedirectMode};

struct Remote<T>(JoinHandle<T>);

impl<T> Remote<T> {
    async fn finish(mut self) -> std::result::Result<T, JoinError> {
        (&mut self.0).await
    }
}

impl<T> Drop for Remote<T> {
    fn drop(&mut self) {
        // The task is on another runtime and would go on after the last one who waits for it is gone.
        self.0.abort();
    }
}

fn redirect_mode(ctx: &Ctx<'_>, name: &str) -> Result<RedirectMode> {
    match name {
        "follow" => Ok(RedirectMode::Follow),
        "manual" => Ok(RedirectMode::Manual),
        "error" => Ok(RedirectMode::Refuse),
        _ => Err(Exception::throw_type(ctx, "redirect must be \"follow\", \"manual\" or \"error\"")),
    }
}

fn read_request<'js>(ctx: &Ctx<'js>, options: &Object<'js>, body: Option<Bytes>) -> Result<FetchRequest> {
    let redirect: String = options.get("redirect")?;
    let redirect = redirect_mode(ctx, &redirect)?;
    let headers: Vec<Vec<String>> = options.get("headers")?;

    Ok(FetchRequest {
        method: options.get("method")?,
        url: options.get("url")?,
        headers: from_lists(headers),
        body: body.map(|bytes| bytes.0),
        redirect,
        has_cookies: options.get("hasCookies")?,
    })
}

fn write_answer<'js>(ctx: &Ctx<'js>, answer: FetchAnswer) -> Result<Object<'js>> {
    let object = Object::new(ctx.clone())?;
    object.set("status", answer.status)?;
    object.set("statusText", answer.status_text)?;
    object.set("url", answer.url)?;
    object.set("redirected", answer.is_redirected)?;
    object.set("headers", to_lists(answer.headers))?;
    object.set("body", Bytes(answer.body))?;

    Ok(object)
}

async fn fetch<'js>(ctx: Ctx<'js>, id: i64, options: Object<'js>, body: Option<Bytes>) -> Result<Object<'js>> {
    let Services { runtime, web, .. } = services(&ctx)?;
    let host = Arc::clone(&shared(&ctx)?.host);
    let pending = shared(&ctx)?.pending.clone();
    let request = read_request(&ctx, &options, body)?;
    let task = Remote(runtime.spawn(async move { host.until_closed(web.fetch(request)).await }));

    let Some(joined) = pending.run(id, task.finish()).await else {
        return Err(Exception::throw_type(&ctx, "the request was cancelled"));
    };

    let answer = thrown(&ctx, joined)?;
    let answer = thrown(&ctx, answer.ok_or("the plugin is closed"))?;
    write_answer(&ctx, thrown(&ctx, answer)?)
}

pub(super) fn add(native: &Object<'_>) -> Result<()> {
    native.set("fetch", Func::from(Async(fetch)))
}
