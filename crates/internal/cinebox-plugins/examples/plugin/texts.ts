import { language } from "cinebox";

type LanguageCode = "en" | "ru" | "uk";

/** What the plugin says while it runs. The app picks the texts of the manifest by itself. */
export interface Texts {
  /** Follows a number. */
  readonly minutes: string;

  readonly noAddress: string;

  readonly wrongPassword: string;
}

const TEXTS: Record<LanguageCode, Texts> = {
  en: {
    minutes: "min",
    noAddress: "fill in the address of your list",
    wrongPassword: "the server does not take this password",
  },
  ru: {
    minutes: "мин",
    noAddress: "укажите адрес своего списка",
    wrongPassword: "сервер не принимает этот пароль",
  },
  uk: {
    minutes: "хв",
    noAddress: "вкажіть адресу свого списку",
    wrongPassword: "сервер не приймає цей пароль",
  },
};

/** Returns the texts in the language of the app. It may change while the plugin runs. */
export function currentTexts(): Texts {
  return TEXTS[language];
}
