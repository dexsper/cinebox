package io.github.dexsper.cinebox.media;

/** Transport controls for the player. Called on the UI thread. */
public interface MediaCommandListener {
    /** Any command but {@link MediaCommand#SEEK_TO}, which comes through {@link #onSeekTo}. */
    void onMediaCommand(MediaCommand command);

    void onSeekTo(long positionMs);
}
