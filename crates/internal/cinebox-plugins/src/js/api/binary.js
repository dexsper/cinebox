import { native } from "cinebox:native";
import { bytesOf } from "cinebox:web/bytes";

/** The encoder and decoder of hexadecimal text. */
export const hex = {
  encode: (data) => native.toHex(bytesOf(data)),
  decode: (text) => native.fromHex(String(text)),
};

/** The encoder and decoder of base64. It reads both alphabets, with padding or without. */
export const base64 = {
  encode: (data, { url = false } = {}) => {
    const bytes = bytesOf(data);
    return url ? native.toUrlBase64(bytes) : native.toBase64(bytes);
  },
  decode: (text) => native.fromBase64(String(text)),
};
