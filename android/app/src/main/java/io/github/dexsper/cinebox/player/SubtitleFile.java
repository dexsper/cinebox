package io.github.dexsper.cinebox.player;

import android.net.Uri;

import androidx.annotation.Nullable;

import org.json.JSONException;
import org.json.JSONObject;

/** Subtitles in a file of their own, played along with a stream. */
final class SubtitleFile {
    private final String url;
    @Nullable
    private final String language;
    @Nullable
    private final String title;
    @Nullable
    private final String format;

    SubtitleFile(JSONObject json) throws JSONException {
        url = json.getString("url");
        language = optional(json, "lang");
        title = optional(json, "title");
        format = optional(json, "format");
    }

    String url() {
        return url;
    }

    @Nullable
    String language() {
        return language;
    }

    @Nullable
    String title() {
        return title;
    }

    /** By the format, else by the extension in the url; {@code null} when neither is known. */
    @Nullable
    String mimeType() {
        SubtitleFormat known = SubtitleFormat.fromName(format);
        if (known == null) {
            known = SubtitleFormat.fromName(extension());
        }

        return known == null ? null : known.mimeType();
    }

    @Nullable
    private String extension() {
        String name = Uri.parse(url).getLastPathSegment();
        if (name == null) {
            return null;
        }

        return name.substring(name.lastIndexOf('.') + 1);
    }

    @Nullable
    static String optional(JSONObject json, String name) throws JSONException {
        return json.isNull(name) ? null : json.getString(name);
    }
}
