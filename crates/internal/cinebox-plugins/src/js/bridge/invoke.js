import { definition } from "cinebox:api/definition";
import { calls } from "cinebox:calls";
import { stopRequestsOf } from "cinebox:web/fetch";

function findFunction(path) {
  let owner;
  let target = definition;

  for (const name of path) {
    owner = target;
    target = Object.hasOwn(Object(owner), name) ? owner[name] : undefined;
  }

  if (typeof target !== "function") throw new TypeError(`${path.join(".")} is not a function`);

  return { owner, target };
}

async function run(path, input, signal) {
  const { owner, target } = findFunction(path);
  const { subject, options } = JSON.parse(input);
  const given = { ...options, signal };

  return subject === undefined ? target.call(owner, given) : target.call(owner, subject, given);
}

function readError(error) {
  if (error instanceof Error) {
    const { name, message, stack } = error;
    return { name: String(name), message: String(message), stack: String(stack ?? "") };
  }

  // The engine throws `null` when there is no memory left even for an error.
  const message = error === null ? "null was thrown, or the memory ran out" : String(error);
  return { name: "Error", message, stack: "" };
}

function explain(error) {
  try {
    return readError(error);
  } catch {
    return { name: "Error", message: "an error that cannot be shown", stack: "" };
  }
}

/** Calls the function of the plugin at `path`. Returns `{ value }` or `{ error }` as JSON. */
export async function invoke(id, path, input) {
  const controller = new AbortController();
  calls.set(id, controller);

  try {
    const value = await run(path, input, controller.signal);
    return JSON.stringify({ value: value ?? null });
  } catch (error) {
    return JSON.stringify({ error: explain(error) });
  } finally {
    calls.delete(id);
  }
}

/** Tells a call to stop, and ends the requests nobody else waits for. */
export function cancel(id) {
  const controller = calls.get(id);

  if (controller === undefined) return;

  controller.abort();
  stopRequestsOf(id, controller.signal.reason);
}
