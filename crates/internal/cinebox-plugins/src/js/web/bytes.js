import { native } from "cinebox:native";

/** Returns the bytes of a buffer or an array without a copy, or those of a text in UTF-8. */
export function bytesOf(data) {
  if (typeof data === "string") return native.encode(data.toWellFormed());

  if (data instanceof ArrayBuffer) return new Uint8Array(data);

  if (ArrayBuffer.isView(data)) {
    return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
  }

  throw new TypeError("expected a string, an ArrayBuffer or a typed array");
}
