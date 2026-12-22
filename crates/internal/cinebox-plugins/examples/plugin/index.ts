import { definePlugin } from "cinebox";
import { findVideos, loadFilms, loadOwnCards, loadVideos } from "./cards";
import { loadOwnVideos } from "./own-list";
import { keepPosition } from "./progress";
import { matchTitle, openStream } from "./source";

/** An example with sections, a source and a search tab. All its videos are free to use. */
// biome-ignore lint/style/noDefaultExport: Cinebox loads the default export
export default definePlugin({
  id: "com.example.test-videos",
  name: { en: "Test videos", ru: "Тестовые видео", uk: "Тестові відео" },
  version: "1.0.0",
  api: 1,
  hosts: ["test-streams.mux.dev", "video.blender.org"],

  settings: {
    quality: {
      type: "select",
      title: { en: "Quality", ru: "Качество", uk: "Якість" },
      options: [
        { id: "best", title: { en: "Best", ru: "Лучшее", uk: "Найкраща" } },
        { id: "720", title: "720p" },
        { id: "480", title: "480p" },
      ],
    },
    isForAnyTitle: {
      type: "toggle",
      title: {
        en: "Offer a test video for every title",
        ru: "Предлагать тестовое видео к любому фильму и сериалу",
        uk: "Пропонувати тестове відео до будь-якого фільму й серіалу",
      },
    },
    server: {
      type: "url",
      title: { en: "Address of your list", ru: "Адрес своего списка", uk: "Адреса свого списку" },
    },
    password: {
      type: "secret",
      title: { en: "Password for the list", ru: "Пароль от списка", uk: "Пароль від списку" },
    },
    check: {
      type: "action",
      title: { en: "Check the list", ru: "Проверить список", uk: "Перевірити список" },
      run: async ({ signal }) => {
        await loadOwnVideos(signal);
      },
    },
  },

  extensions: {
    sections: {
      videos: {
        title: { en: "Videos", ru: "Видео", uk: "Відео" },
        icon: "movie",
        filters: [
          {
            id: "kind",
            title: { en: "Kind", ru: "Вид", uk: "Вид" },
            options: [
              { id: "film", title: { en: "Films", ru: "Фильмы", uk: "Фільми" } },
              { id: "series", title: { en: "Series", ru: "Сериалы", uk: "Серіали" } },
              { id: "live", title: { en: "Live", ru: "Эфир", uk: "Ефір" } },
            ],
          },
        ],
        load: loadVideos,
      },
      films: {
        title: { en: "Films of Blender", ru: "Фильмы Blender", uk: "Фільми Blender" },
        icon: "star",
        load: loadFilms,
      },
      own: {
        title: { en: "Your list", ru: "Свой список", uk: "Свій список" },
        icon: "dns",
        load: loadOwnCards,
      },
    },

    sources: {
      videos: {
        title: { en: "Test videos", ru: "Тестовые видео", uk: "Тестові відео" },
        match: matchTitle,
        releases: ({ data }) => data.releases,
        files: (release) => release.files,
        stream: openStream,
        onProgress: keepPosition,
      },
    },

    search: {
      videos: {
        title: { en: "Test videos", ru: "Тестовые видео", uk: "Тестові відео" },
        find: findVideos,
      },
    },
  },
});
