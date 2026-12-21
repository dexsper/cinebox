package io.github.dexsper.cinebox.player;

import androidx.annotation.Nullable;
import androidx.media3.common.text.Cue;

import java.util.List;

/** The text of the subtitles on screen, which the app draws itself. */
final class SubtitleText {
    private SubtitleText() {}

    /** The cues' text, lines joined with newlines; {@code null} when none of them holds text. */
    @Nullable
    static String of(List<Cue> cues) {
        StringBuilder text = new StringBuilder();
        for (Cue cue : cues) {
            if (cue.text == null) {
                continue;
            }

            if (text.length() > 0) {
                text.append('\n');
            }

            text.append(cue.text);
        }

        if (text.length() == 0) {
            return null;
        }

        return text.toString();
    }
}
