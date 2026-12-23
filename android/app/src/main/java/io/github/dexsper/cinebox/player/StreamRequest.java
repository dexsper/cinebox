package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** What the Rust side asks to play (player.rs {@code load}). */
final class StreamRequest {
    private final String url;
    private final String headers;
    @Nullable
    private final String audioUrl;
    private final long startMs;
    private final StreamKind kind;
    private final List<SubtitleFile> subtitles;

    private StreamRequest(JSONObject json) throws JSONException {
        url = json.getString("url");
        headers = json.optString("headers");
        audioUrl = SubtitleFile.optional(json, "audioUrl");
        startMs = json.optLong("startMs");
        kind = StreamKind.fromName(json.optString("kind"));
        subtitles = subtitlesOf(json);
    }

    static StreamRequest parse(String json) throws JSONException {
        return new StreamRequest(new JSONObject(json));
    }

    String url() {
        return url;
    }

    /** See {@link RequestHeaders}. */
    String headers() {
        return headers;
    }

    /** A separate audio stream played along, or {@code null}. */
    @Nullable
    String audioUrl() {
        return audioUrl;
    }

    long startMs() {
        return startMs;
    }

    StreamKind kind() {
        return kind;
    }

    List<SubtitleFile> subtitles() {
        return subtitles;
    }

    private static List<SubtitleFile> subtitlesOf(JSONObject json) throws JSONException {
        JSONArray entries = json.optJSONArray("subtitles");
        if (entries == null) {
            return Collections.emptyList();
        }

        List<SubtitleFile> files = new ArrayList<>();
        for (int i = 0; i < entries.length(); i++) {
            files.add(new SubtitleFile(entries.getJSONObject(i)));
        }

        return Collections.unmodifiableList(files);
    }
}
