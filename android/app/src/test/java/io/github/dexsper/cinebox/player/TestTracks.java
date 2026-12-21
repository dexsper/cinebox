package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;
import androidx.media3.common.C;
import androidx.media3.common.Format;
import androidx.media3.common.MimeTypes;
import androidx.media3.common.TrackGroup;
import androidx.media3.common.Tracks;

import org.json.JSONArray;
import org.json.JSONException;
import org.json.JSONObject;

import java.util.ArrayList;
import java.util.List;

/** Track groups as a player reports them for a file, one format each. */
final class TestTracks {
    private final List<Tracks.Group> groups = new ArrayList<>();

    /** The contract's {@code formats.tracks}, with an unplayable group in every gap between ids. */
    static Tracks fromContract(JSONArray entries) throws JSONException {
        TestTracks tracks = new TestTracks();
        int audio = 0;
        int sub = 0;
        int video = 0;

        for (int i = 0; i < entries.length(); i++) {
            JSONObject entry = entries.getJSONObject(i);
            String kind = entry.getString("kind");
            int id = entry.getInt("id");
            String language = entry.isNull("language") ? null : entry.getString("language");
            String label = entry.isNull("label") ? null : entry.getString("label");
            boolean isSelected = entry.getBoolean("selected");

            switch (kind) {
                case "audio":
                    audio = tracks.fillGap(MimeTypes.AUDIO_AAC, audio, id);
                    tracks.add(MimeTypes.AUDIO_AAC, language, label, isSelected);
                    break;
                case "sub":
                    sub = tracks.fillGap(MimeTypes.TEXT_VTT, sub, id);
                    tracks.add(MimeTypes.TEXT_VTT, language, label, isSelected);
                    break;
                case "video":
                    video = tracks.fillGap(MimeTypes.VIDEO_H264, video, id);
                    tracks.add(MimeTypes.VIDEO_H264, language, label, isSelected);
                    break;
                default:
                    throw new IllegalArgumentException("unknown track kind " + kind);
            }
        }

        return tracks.build();
    }

    TestTracks add(String mimeType, @Nullable String language, @Nullable String label, boolean isSelected) {
        return add(format(mimeType, null, language, label), C.FORMAT_HANDLED, isSelected);
    }

    TestTracks add(Format format, int support, boolean isSelected) {
        TrackGroup group = new TrackGroup(format);
        groups.add(new Tracks.Group(group, false, new int[] {support}, new boolean[] {isSelected}));
        return this;
    }

    TestTracks addUnsupported(String mimeType) {
        return add(format(mimeType, null, null, null), C.FORMAT_UNSUPPORTED_SUBTYPE, false);
    }

    Tracks build() {
        return new Tracks(groups);
    }

    static Format format(
            String mimeType,
            @Nullable String codecs,
            @Nullable String language,
            @Nullable String label
    ) {
        return new Format.Builder()
                .setSampleMimeType(mimeType)
                .setCodecs(codecs)
                .setLanguage(language)
                .setLabel(label)
                .build();
    }

    /** Adds unplayable groups up to the one before {@code id}; returns {@code id}. */
    private int fillGap(String mimeType, int last, int id) {
        for (int missing = last + 1; missing < id; missing++) {
            addUnsupported(mimeType);
        }

        return id;
    }
}
