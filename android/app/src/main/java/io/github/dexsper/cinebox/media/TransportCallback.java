package io.github.dexsper.cinebox.media;

import android.media.session.MediaSession;

/** The media session's transport controls, passed on as commands. */
final class TransportCallback extends MediaSession.Callback {
    private final MediaCommandListener commands;

    TransportCallback(MediaCommandListener commands) {
        this.commands = commands;
    }

    @Override
    public void onPlay() {
        commands.onMediaCommand(MediaCommand.PLAY);
    }

    @Override
    public void onPause() {
        commands.onMediaCommand(MediaCommand.PAUSE);
    }

    @Override
    public void onStop() {
        commands.onMediaCommand(MediaCommand.STOP);
    }

    @Override
    public void onSeekTo(long positionMs) {
        commands.onSeekTo(positionMs);
    }

    @Override
    public void onFastForward() {
        commands.onMediaCommand(MediaCommand.FAST_FORWARD);
    }

    @Override
    public void onRewind() {
        commands.onMediaCommand(MediaCommand.REWIND);
    }

    @Override
    public void onSkipToNext() {
        commands.onMediaCommand(MediaCommand.NEXT);
    }

    @Override
    public void onSkipToPrevious() {
        commands.onMediaCommand(MediaCommand.PREVIOUS);
    }
}
