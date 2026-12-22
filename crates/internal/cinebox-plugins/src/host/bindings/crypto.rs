//! Hashes and ciphers.

use rquickjs::function::Func;
use rquickjs::{Ctx, Object, Result};

use super::bytes::Bytes;
use super::thrown;
use crate::host::crypto::{self, Aes, Direction, Key};

fn hash(ctx: &Ctx<'_>, algorithm: &str, data: &Bytes) -> Result<Bytes> {
    thrown(ctx, crypto::hash(algorithm, &data.0)).map(Bytes)
}

fn aes(ctx: &Ctx<'_>, call: &Object<'_>) -> Result<Bytes> {
    let mode: String = call.get("mode")?;
    let key: Bytes = call.get("key")?;
    let iv: Bytes = call.get("iv")?;
    let data: Bytes = call.get("data")?;

    let cipher = Aes { mode: &mode, key: &key.0, iv: &iv.0, is_padded: call.get("isPadded")? };
    let direction = if call.get("isEncrypting")? { Direction::Encrypt } else { Direction::Decrypt };

    thrown(ctx, cipher.run(direction, &data.0)).map(Bytes)
}

pub(super) fn add<'js>(native: &Object<'js>) -> Result<()> {
    let hmac = |ctx: Ctx<'js>, algorithm: String, key: Bytes, data: Bytes| {
        thrown(&ctx, crypto::hmac(&algorithm, Key(&key.0), &data.0)).map(Bytes)
    };

    native.set("hash", Func::from(|ctx: Ctx<'js>, algorithm: String, data: Bytes| hash(&ctx, &algorithm, &data)))?;
    native.set("hmac", Func::from(hmac))?;
    native.set("aes", Func::from(|ctx: Ctx<'js>, call: Object<'js>| aes(&ctx, &call)))?;

    Ok(())
}
