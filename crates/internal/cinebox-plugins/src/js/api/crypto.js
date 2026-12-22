import { native } from "cinebox:native";
import { bytesOf } from "cinebox:web/bytes";

/** Returns the hash of `data` by `md5`, `sha1`, `sha256` or `sha512`. */
export function hash(algorithm, data) {
  return native.hash(String(algorithm), bytesOf(data));
}

/** Returns the HMAC of `data` with the same algorithms as `hash`. */
export function hmac(algorithm, key, data) {
  return native.hmac(String(algorithm), bytesOf(key), bytesOf(data));
}

function readAesCall(data, options) {
  const { mode = "cbc", key, iv, padding = true } = options;
  return {
    mode: String(mode),
    isPadded: Boolean(padding),
    key: bytesOf(key),
    iv: bytesOf(iv),
    data: bytesOf(data),
  };
}

/** AES in the modes `cbc`, the default, and `ctr`. The length of the key picks the variant. */
export const aes = {
  encrypt: (data, options) => native.aes({ ...readAesCall(data, options), isEncrypting: true }),
  decrypt: (data, options) => native.aes({ ...readAesCall(data, options), isEncrypting: false }),
};
