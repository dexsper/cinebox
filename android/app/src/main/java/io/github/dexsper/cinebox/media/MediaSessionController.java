package io.github.dexsper.cinebox.media;

import android.app.Activity;
import android.app.PendingIntent;
import android.content.Intent;
import android.graphics.Bitmap;
import android.media.AudioManager;
import android.media.MediaMetadata;
import android.media.session.MediaSession;
import android.media.session.PlaybackState;

import androidx.annotation.Nullable;

/**
 * The system media session for the player: remote and assistant transport
 * controls, the "now playing" card, and audio focus. UI thread only.
 */
public final class MediaSessionController {
    private static final long ALWAYS_ALLOWED = PlaybackState.ACTION_PLAY
            | PlaybackState.ACTION_PAUSE
            | PlaybackState.ACTION_PLAY_PAUSE
            | PlaybackState.ACTION_STOP
            | PlaybackState.ACTION_SEEK_TO
            | PlaybackState.ACTION_FAST_FORWARD
            | PlaybackState.ACTION_REWIND;

    private final MediaSession session;
    private final AudioFocus focus;

    public MediaSessionController(Activity activity, MediaCommandListener commands) {
        session = new MediaSession(activity, "Cinebox");
        session.setCallback(new TransportCallback(commands));
        session.setSessionActivity(openApp(activity));

        AudioManager audio = activity.getSystemService(AudioManager.class);
        focus = new AudioFocus(audio, commands);
    }

    public void setMetadata(
            String title,
            @Nullable String subtitle,
            long durationMs,
            @Nullable Bitmap artwork
    ) {
        MediaMetadata.Builder metadata = new MediaMetadata.Builder()
                .putString(MediaMetadata.METADATA_KEY_TITLE, title)
                .putString(MediaMetadata.METADATA_KEY_DISPLAY_TITLE, title)
                .putLong(MediaMetadata.METADATA_KEY_DURATION, durationMs);

        if (subtitle != null) {
            metadata.putString(MediaMetadata.METADATA_KEY_DISPLAY_SUBTITLE, subtitle);
        }

        if (artwork != null) {
            metadata.putBitmap(MediaMetadata.METADATA_KEY_ART, artwork);
        }

        session.setMetadata(metadata.build());
        session.setActive(true);
    }

    public void setPlayback(boolean isPlaying, long positionMs, boolean canNext, boolean canPrevious) {
        session.setPlaybackState(playbackState(isPlaying, positionMs, canNext, canPrevious));
        session.setActive(true);
        focus.setPlaying(isPlaying);
    }

    /** Nothing is playing any more. */
    public void clear() {
        PlaybackState none = new PlaybackState.Builder()
                .setState(PlaybackState.STATE_NONE, 0, 0f)
                .build();

        session.setPlaybackState(none);
        session.setActive(false);
        focus.abandon();
    }

    public void release() {
        clear();
        session.release();
    }

    static PlaybackState playbackState(boolean isPlaying, long positionMs, boolean canNext, boolean canPrevious) {
        int state = isPlaying ? PlaybackState.STATE_PLAYING : PlaybackState.STATE_PAUSED;
        float speed = isPlaying ? 1f : 0f;
        return new PlaybackState.Builder()
                .setActions(actions(canNext, canPrevious))
                .setState(state, positionMs, speed)
                .build();
    }

    private static long actions(boolean canNext, boolean canPrevious) {
        long actions = ALWAYS_ALLOWED;
        if (canNext) {
            actions |= PlaybackState.ACTION_SKIP_TO_NEXT;
        }

        if (canPrevious) {
            actions |= PlaybackState.ACTION_SKIP_TO_PREVIOUS;
        }

        return actions;
    }

    /** What the "now playing" card opens. */
    private static PendingIntent openApp(Activity activity) {
        Intent open = new Intent(activity, activity.getClass())
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP);
        int flags = PendingIntent.FLAG_IMMUTABLE;
        return PendingIntent.getActivity(activity, 0, open, flags);
    }
}
