import { base64 } from "cinebox";
import type { Release, Stream, Video, VideoFile } from "./types";

const BLENDER_FILES = "https://video.blender.org/object-storage/web_videos";
const BLENDER_POSTERS = "https://video.blender.org/lazy-static/thumbnails";
const BLENDER_HEIGHTS = ["720", "480", "240"];
const SINTEL_SUBTITLES = "https://download.blender.org/durian/subs";
const MUX_BUNNY = "https://test-streams.mux.dev/x36xhzz";

function blenderPoster(uuid: string): string {
  return `${BLENDER_POSTERS}/${uuid}.jpg`;
}

function blenderStream(uuid: string): Stream {
  const qualities = BLENDER_HEIGHTS.map((height) => {
    return { id: height, title: `${height}p`, url: `${BLENDER_FILES}/${uuid}-${height}.mp4` };
  });

  return { url: qualities[0].url, type: "file", qualities };
}

function linkWithoutExtension(playlistUrl: string): string {
  const list = `#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=2149280\n${playlistUrl}\n`;

  // This server answers with the text that is written in the link.
  return `https://httpbin.org/base64/${base64.encode(list, { url: true })}`;
}

function singleFile(file: VideoFile): Release {
  return { id: file.id, title: file.title, files: [file] };
}

/**
 * The videos of the plugin. All of them are free to use: the films of Blender are published under
 * CC BY, and the rest are test streams that their owners keep open.
 */
export const VIDEOS: Video[] = [
  {
    id: "big-buck-bunny",
    title: "Big Buck Bunny",
    kind: "film",
    note: "2008",
    poster: blenderPoster("bf1f3fb5-b119-4f9f-9930-8e20e892b898"),
    tmdbId: 10378,
    imdbId: "tt1254207",
    releases: [
      singleFile({
        id: "big-buck-bunny/hls",
        title: "HLS",
        stream: { url: `${MUX_BUNNY}/x36xhzz.m3u8`, type: "hls" },
        hasQualityList: true,
      }),
      singleFile({
        id: "big-buck-bunny/mp4",
        title: "MP4",
        stream: blenderStream("bf1f3fb5-b119-4f9f-9930-8e20e892b898"),
      }),
      singleFile({
        id: "big-buck-bunny/no-extension",
        title: "HLS without .m3u8 in the link",
        stream: {
          url: linkWithoutExtension(`${MUX_BUNNY}/url_0/193039199_mp4_h264_aac_hd_7.m3u8`),
          type: "hls",
        },
      }),
      singleFile({
        id: "big-buck-bunny/short-lived",
        title: "MP4 with a link that expires",
        stream: blenderStream("bf1f3fb5-b119-4f9f-9930-8e20e892b898"),
        isShortLived: true,
      }),
    ],
  },
  {
    id: "sintel",
    title: "Sintel",
    kind: "film",
    note: "2010",
    poster: blenderPoster("0eb052d0-fd51-43e6-aa33-ecdbf77a5d40"),
    tmdbId: 45745,
    imdbId: "tt1727587",
    releases: [
      singleFile({
        id: "sintel/mp4",
        title: "MP4 with subtitles",
        stream: {
          ...blenderStream("0eb052d0-fd51-43e6-aa33-ecdbf77a5d40"),
          subtitles: [
            {
              url: `${SINTEL_SUBTITLES}/sintel_ru.srt`,
              lang: "ru",
              title: "Русские",
              format: "srt",
            },
            {
              url: `${SINTEL_SUBTITLES}/sintel_uk.srt`,
              lang: "uk",
              title: "Українські",
              format: "srt",
            },
          ],
        },
      }),
    ],
  },
  {
    id: "tears-of-steel",
    title: "Tears of Steel",
    kind: "film",
    note: "2012",
    poster: blenderPoster("8533ea43-4271-4a57-9694-e9d0b35e1aa1"),
    tmdbId: 133701,
    imdbId: "tt2285752",
    releases: [
      singleFile({
        id: "tears-of-steel/mp4",
        title: "MP4",
        stream: blenderStream("8533ea43-4271-4a57-9694-e9d0b35e1aa1"),
      }),
    ],
  },
  {
    id: "elephants-dream",
    title: "Elephants Dream",
    kind: "film",
    note: "2006",
    poster: blenderPoster("cccc3e60-0291-4ecc-aa56-39b2e2c7d0d5"),
    tmdbId: 9761,
    imdbId: "tt0807840",
    releases: [
      singleFile({
        id: "elephants-dream/mp4",
        title: "MP4",
        stream: blenderStream("cccc3e60-0291-4ecc-aa56-39b2e2c7d0d5"),
      }),
    ],
  },
  {
    id: "caminandes",
    title: "Caminandes",
    kind: "series",
    note: "2013",
    poster: blenderPoster("23f3ef79-15dc-44c5-aa45-cf92e78a4509"),
    releases: [
      {
        id: "caminandes/mp4",
        title: "MP4",
        files: [
          {
            id: "caminandes/1",
            title: "Llama Drama",
            season: 1,
            episode: 1,
            stream: {
              url: "https://archive.org/download/Caminandes1LlamaDrama/01_llama_drama_1080p.mp4",
              type: "file",
            },
          },
          {
            id: "caminandes/2",
            title: "Gran Dillama",
            season: 1,
            episode: 2,
            stream: blenderStream("fb70d459-48d2-4db5-adba-813c84f9200a"),
          },
          {
            id: "caminandes/3",
            title: "Llamigos",
            season: 1,
            episode: 3,
            stream: blenderStream("23f3ef79-15dc-44c5-aa45-cf92e78a4509"),
          },
        ],
      },
    ],
  },
  {
    id: "unified-streaming",
    title: "Unified Streaming",
    kind: "live",
    note: "Live",
    releases: [
      singleFile({
        id: "unified-streaming/hls",
        title: "HLS",
        stream: {
          url: "https://demo.unified-streaming.com/k8s/live/stable/live.isml/.m3u8",
          type: "hls",
          live: true,
        },
      }),
    ],
  },
];
