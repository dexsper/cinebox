import { native } from "cinebox:native";

function show(value) {
  if (typeof value === "string") return value;

  if (value instanceof Error) return `${value}\n${value.stack ?? ""}`.trimEnd();

  try {
    return JSON.stringify(value) ?? String(value);
  } catch {
    return String(value);
  }
}

function writeAs(level) {
  return (...values) => {
    const line = values.map(show).join(" ");
    native.log(level, line.toWellFormed());
  };
}

/** The `console` of browsers. It writes to the log of the app. */
export const console = {
  debug: writeAs("debug"),
  error: writeAs("error"),
  info: writeAs("info"),
  log: writeAs("info"),
  warn: writeAs("warn"),
};

/** Logs an error that no code of the plugin is there to catch. */
export function report(error) {
  console.error(error);
}
