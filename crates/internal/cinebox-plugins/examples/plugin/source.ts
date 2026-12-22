import { settings } from "cinebox";
import { VIDEOS } from "./catalog";
import { loadOwnVideos } from "./own-list";
import { readQualities } from "./playlist";
import type { Quality, Stream, Video, VideoFile } from "./types";

const EXPIRED_URL = "https://httpbin.org/status/403";

interface CallOptions {
  readonly signal: AbortSignal;
}

interface StreamOptions extends CallOptions {
  /** Why the app needs another link. It is not there when the file is played for the first time. */
  readonly reason?: string;
}

/** What the app knows about the film or the series the user wants to watch. */
export interface Title {
  /** The id of the card, when the title comes from this plugin. */
  id?: string;

  imdbId?: string;

  /** Only series have it. */
  seasons?: unknown[];
}

/** The answer of a source that has the title. `releases` gets `data` back. */
export interface Match {
  data: Video;
}

/** What `match` answers, `false` when the source does not have the title. */
export type MatchResult = Match | false;

function isVideoOf(title: Title, { id, imdbId }: Video): boolean {
  if (id === title.id) return true;

  // An id of TMDB is not enough: a film and a series may have the same one.
  return imdbId !== undefined && imdbId === title.imdbId;
}

async function findOwnVideo(title: Title, signal: AbortSignal): Promise<Video | undefined> {
  if (settings.server === undefined) return undefined;

  const videos = await loadOwnVideos(signal);
  return videos.find((video) => isVideoOf(title, video));
}

function findStandIn(title: Title): Video | undefined {
  if (!settings.isForAnyTitle) return undefined;

  const kind = title.seasons === undefined ? "film" : "series";
  return VIDEOS.find((video) => video.kind === kind);
}

/** Returns the video of a title. With the setting `isForAnyTitle` every title gets some video. */
export async function matchTitle(title: Title, { signal }: CallOptions): Promise<MatchResult> {
  const known = VIDEOS.find((video) => isVideoOf(title, video));
  const video = known ?? (await findOwnVideo(title, signal)) ?? findStandIn(title);

  return video === undefined ? false : { data: video };
}

async function qualitiesOf(file: VideoFile, signal: AbortSignal): Promise<Quality[]> {
  const { stream, hasQualityList } = file;

  if (hasQualityList) return readQualities(stream.url, signal);

  return stream.qualities ?? [];
}

/** Returns the link of a file, in the quality from the settings when there is one. */
export async function openStream(file: VideoFile, options: StreamOptions): Promise<Stream> {
  const { stream, isShortLived } = file;

  if (isShortLived && options.reason === undefined) return { ...stream, url: EXPIRED_URL };

  const qualities = await qualitiesOf(file, options.signal);
  const chosen = qualities.find((quality) => quality.id === settings.quality);
  const { url } = chosen ?? stream;

  return { ...stream, url, qualities };
}
