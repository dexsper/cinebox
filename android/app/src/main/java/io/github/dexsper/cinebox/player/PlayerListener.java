package io.github.dexsper.cinebox.player;

/** What the player and its floating window report. Called on the UI thread. */
public interface PlayerListener {
    /** {@link VideoPlayer#state} or the tracks have something new. */
    void onPlayerChanged();

    void onPictureInPictureChanged(PipState state);
}
