import { calls } from "cinebox:calls";
import { native } from "cinebox:native";
import { bytesOf } from "cinebox:web/bytes";
import { Headers } from "cinebox:web/headers";
import { Response } from "cinebox:web/response";
import { URLSearchParams } from "cinebox:web/search-params";
import { URL } from "cinebox:web/url";

const FORM_TYPE = "application/x-www-form-urlencoded;charset=UTF-8";
const TEXT_TYPE = "text/plain;charset=UTF-8";

const requests = new Set();
let lastRequest = 0;

function defaultType(body) {
  if (body instanceof URLSearchParams) return FORM_TYPE;

  if (typeof body === "string") return TEXT_TYPE;

  return null;
}

function readBody(body, headers) {
  if (body === undefined || body === null) return null;

  const type = defaultType(body);

  if (type !== null && !headers.has("content-type")) headers.set("content-type", type);

  return bytesOf(body instanceof URLSearchParams ? body.toString() : body);
}

function openRequest() {
  lastRequest += 1;

  // Shares the numbers with timers, which count up from zero.
  const id = -lastRequest;
  const { promise: answer, resolve, reject } = Promise.withResolvers();

  return {
    answer,

    // Whoever may be waiting for it. A call that ends well stays here, so its request goes on.
    owners: new Set(calls.keys()),

    send(options, body) {
      native.fetch(id, options, body).then(resolve, reject);
    },

    stop(reason) {
      native.cancel(id);
      reject(reason);
    },
  };
}

/** Answers like the `fetch` of browsers. Cookies are sent unless `credentials` is `omit`. */
export async function fetch(input, init = {}) {
  const url = new URL(input);
  const { signal, redirect = "follow", credentials = "include" } = init;
  signal?.throwIfAborted();

  const headers = new Headers(init.headers);
  const method = String(init.method ?? "GET").toUpperCase();
  const body = readBody(init.body, headers);

  if (body !== null && (method === "GET" || method === "HEAD")) {
    throw new TypeError(`a ${method} request cannot have a body`);
  }

  const request = openRequest();
  const onAbort = () => request.stop(signal.reason);
  signal?.addEventListener("abort", onAbort);
  requests.add(request);

  try {
    // Only here, because converting them can run code of the plugin that aborts the signal.
    const options = {
      method,
      url: url.href,
      headers: [...headers],
      redirect: String(redirect),
      hasCookies: credentials !== "omit",
    };

    request.send(options, body);
    const { body: bytes, ...answer } = await request.answer;

    return new Response(bytes, answer);
  } finally {
    requests.delete(request);
    signal?.removeEventListener("abort", onAbort);
  }
}

/** Stops the requests nobody but the call `id` waits for. */
export function stopRequestsOf(id, reason) {
  for (const request of [...requests]) {
    const isOwner = request.owners.delete(id);

    if (isOwner && request.owners.size === 0) request.stop(reason);
  }
}
