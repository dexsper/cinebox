//! The only place where the memory of a JavaScript array is read.

#![expect(unsafe_code, reason = "this module exists to copy the bytes of an array behind a safe API")]

use rquickjs::{Ctx, FromJs, IntoJs, Result, TypedArray, Value};

/// Bytes that cross the border. They are copied both ways: JavaScript memory may move, and what plugins hold has to
/// count towards their memory limit.
pub(super) struct Bytes(pub(super) Vec<u8>);

impl<'js> FromJs<'js> for Bytes {
    fn from_js(_ctx: &Ctx<'js>, value: Value<'js>) -> Result<Self> {
        let array = TypedArray::<u8>::from_value(value)?;

        // SAFETY: the slice is copied right here, and no JavaScript runs in between that could move or free it.
        let copy = unsafe { array.as_bytes() }.map(<[u8]>::to_vec);

        Ok(Self(copy.unwrap_or_default()))
    }
}

impl<'js> IntoJs<'js> for Bytes {
    fn into_js(self, ctx: &Ctx<'js>) -> Result<Value<'js>> {
        Ok(TypedArray::new_copy(ctx.clone(), self.0)?.into_value())
    }
}
