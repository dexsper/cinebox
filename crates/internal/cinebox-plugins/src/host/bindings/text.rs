//! Encodings, urls, and bytes written as text.

use rquickjs::function::Func;
use rquickjs::{Ctx, Object, Result};
use url::Url;

use super::bytes::Bytes;
use super::{OrNull, from_lists, thrown, to_lists};
use crate::host::binary;
use crate::host::encoding::{self, DecodeOptions};
use crate::host::urls::{self, UrlPart};

fn decode(ctx: &Ctx<'_>, label: &str, data: &Bytes, options: DecodeOptions) -> Result<String> {
    let text = encoding::decode(label, &data.0, options);
    thrown(ctx, text.ok_or("the data is not a text in this encoding"))
}

fn add_encodings<'js>(native: &Object<'js>) -> Result<()> {
    let decode = |ctx: Ctx<'js>, name: String, data: Bytes, options: DecodeOptions| decode(&ctx, &name, &data, options);

    native.set("decode", Func::from(decode))?;
    native.set("encode", Func::from(|text: String| Bytes(text.into_bytes())))?;
    native.set("encodingName", Func::from(|label: String| OrNull(encoding::encoding_name(&label))))?;

    Ok(())
}

fn write_url<'js>(ctx: &Ctx<'js>, url: Option<&Url>) -> Result<OrNull<Object<'js>>> {
    let Some(url) = url else { return Ok(OrNull(None)) };

    let parts = Object::new(ctx.clone())?;

    for (name, value) in urls::url_parts(url) {
        parts.set(name, value)?;
    }

    Ok(OrNull(Some(parts)))
}

fn change_url<'js>(ctx: &Ctx<'js>, url: &str, part: Option<UrlPart>, value: &str) -> Result<OrNull<Object<'js>>> {
    let changed = part.and_then(|known| urls::change_url(Url::parse(url).ok()?, known, value));
    write_url(ctx, changed.as_ref())
}

fn add_urls<'js>(native: &Object<'js>) -> Result<()> {
    let parse_url = |ctx: Ctx<'js>, url: String, base: Option<String>| {
        write_url(&ctx, urls::parse_url(&url, base.as_deref()).as_ref())
    };
    native.set("parseUrl", Func::from(parse_url))?;

    let change_url = |ctx: Ctx<'js>, url: String, name: String, value: String| {
        let part = UrlPart::parse(&name);
        change_url(&ctx, &url, part, &value)
    };
    native.set("changeUrl", Func::from(change_url))?;

    native.set("parseQuery", Func::from(|query: String| to_lists(urls::parse_query(&query))))?;
    native.set("formatQuery", Func::from(|pairs: Vec<Vec<String>>| urls::format_query(&from_lists(pairs))))?;

    Ok(())
}

fn from_base64(ctx: &Ctx<'_>, text: &str) -> Result<Bytes> {
    thrown(ctx, binary::from_base64(text).ok_or("this is not base64")).map(Bytes)
}

fn from_hex(ctx: &Ctx<'_>, text: &str) -> Result<Bytes> {
    thrown(ctx, binary::from_hex(text).ok_or("this is not a hexadecimal text")).map(Bytes)
}

fn add_binary<'js>(native: &Object<'js>) -> Result<()> {
    native.set("fromBase64", Func::from(|ctx: Ctx<'js>, text: String| from_base64(&ctx, &text)))?;
    native.set("fromHex", Func::from(|ctx: Ctx<'js>, text: String| from_hex(&ctx, &text)))?;
    native.set("toBase64", Func::from(|data: Bytes| binary::to_base64(&data.0)))?;
    native.set("toUrlBase64", Func::from(|data: Bytes| binary::to_url_base64(&data.0)))?;
    native.set("toHex", Func::from(|data: Bytes| binary::to_hex(&data.0)))?;

    Ok(())
}

pub(super) fn add(native: &Object<'_>) -> Result<()> {
    add_encodings(native)?;
    add_urls(native)?;
    add_binary(native)?;

    Ok(())
}
