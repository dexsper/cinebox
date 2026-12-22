import { storage } from "cinebox";
import { currentTexts } from "./texts";
import type { VideoFile } from "./types";

const MINUTE_SECONDS = 60;

interface ProgressOptions {
  readonly positionSeconds: number;
}

interface LastStop {
  title: string;
  minutes: number;
}

/** Keeps the position of a file that is being played, for the note on the card of its video. */
export async function keepPosition(file: VideoFile, options: ProgressOptions): Promise<void> {
  const [videoId] = file.id.split("/");
  const minutes = Math.floor(options.positionSeconds / MINUTE_SECONDS);

  await storage.set(videoId, { title: file.title, minutes });
}

/**
 * Returns where the user stopped, in the language of the app, or `undefined` for a video that was
 * never played.
 */
export async function describeLastStop(videoId: string): Promise<string | undefined> {
  const stop: LastStop | undefined = await storage.get(videoId);

  if (stop === undefined) return undefined;

  return `${stop.title}, ${stop.minutes} ${currentTexts().minutes}`;
}
