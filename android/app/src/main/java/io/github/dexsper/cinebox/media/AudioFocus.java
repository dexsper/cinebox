package io.github.dexsper.cinebox.media;

import android.media.AudioAttributes;
import android.media.AudioFocusRequest;
import android.media.AudioManager;

/**
 * Audio focus for the player. Losing it pauses playback; a short loss, such
 * as a navigation prompt, resumes playback when it ends. Ducking for a short
 * loss is done by the system. UI thread only.
 */
final class AudioFocus {
    private final AudioManager audio;
    private final MediaCommandListener commands;
    private final AudioFocusRequest request;
    private boolean isPlaying;
    private boolean hasFocus;
    /** Playback was paused by a short loss and resumes when the focus comes back. */
    private boolean isResumeOnGain;

    AudioFocus(AudioManager audio, MediaCommandListener commands) {
        this.audio = audio;
        this.commands = commands;
        request = new AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
                .setAudioAttributes(movieAudio())
                .setOnAudioFocusChangeListener(this::onFocusChange)
                .build();
    }

    /** Playing asks for the focus, and is paused at once if it is refused. */
    void setPlaying(boolean isPlaying) {
        this.isPlaying = isPlaying;
        if (!isPlaying || hasFocus) {
            return;
        }

        hasFocus = audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED;
        if (!hasFocus) {
            commands.onMediaCommand(MediaCommand.PAUSE);
        }
    }

    /** Nothing plays any more. */
    void abandon() {
        isPlaying = false;
        isResumeOnGain = false;
        release();
    }

    private void release() {
        if (!hasFocus) {
            return;
        }

        audio.abandonAudioFocusRequest(request);
        hasFocus = false;
    }

    private void onFocusChange(int change) {
        switch (change) {
            case AudioManager.AUDIOFOCUS_GAIN:
                if (isResumeOnGain) {
                    isResumeOnGain = false;
                    commands.onMediaCommand(MediaCommand.PLAY);
                }
                break;
            case AudioManager.AUDIOFOCUS_LOSS_TRANSIENT:
                isResumeOnGain = isPlaying;
                commands.onMediaCommand(MediaCommand.PAUSE);
                break;
            case AudioManager.AUDIOFOCUS_LOSS:
                isResumeOnGain = false;
                release();
                commands.onMediaCommand(MediaCommand.PAUSE);
                break;
            default:
                break;
        }
    }

    private static AudioAttributes movieAudio() {
        return new AudioAttributes.Builder()
                .setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MOVIE)
                .build();
    }
}
