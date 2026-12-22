/** What a video of the catalog is. The section can be filtered by it. */
export type VideoKind = "film" | "series" | "live";

/** How a link is played. The app cannot know HLS by a link that does not end in `.m3u8`. */
export type StreamType = "hls" | "file";

/** The same video in another size. */
export interface Quality {
  id: string;
  title: string;
  url: string;
}

/** A file with subtitles. */
export interface Subtitle {
  url: string;
  lang: string;
  title: string;
  format: string;
}

/** Everything the player has to know about a file. */
export interface Stream {
  url: string;

  type: StreamType;

  qualities?: Quality[];

  subtitles?: Subtitle[];

  /** The stream has no end, so there is no position to come back to. */
  live?: boolean;
}

/** One film or one episode. The app gives the whole object back when it is played. */
export interface VideoFile {
  /** Starts with the id of the video. The app keeps the position under it, so it never changes. */
  id: string;

  title: string;

  season?: number;

  episode?: number;

  stream: Stream;

  /** The link leads to a list of qualities, which is read right before the file is played. */
  hasQualityList?: boolean;

  /** The first link has expired already, to see how the app asks for another one. */
  isShortLived?: boolean;
}

/** One variant of a video: a voice-over, a quality or a server. */
export interface Release {
  id: string;
  title: string;
  files: VideoFile[];
}

/** One entry of the catalog. */
export interface Video {
  id: string;

  title: string;

  kind: VideoKind;

  note: string;

  /** The app loads it only from the hosts of the plugin and from the addresses in its settings. */
  poster?: string;

  tmdbId?: number;

  imdbId?: string;

  releases: Release[];
}
