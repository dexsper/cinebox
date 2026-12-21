package io.github.dexsper.cinebox.system;

import android.os.Build;
import android.view.SoundEffectConstants;
import android.view.View;

/** The system's interface sounds, played the way framework views play them. */
public final class UiSounds {
    private UiSounds() {}

    /**
     * On the UI thread; the system setting for interface sounds is honored
     * downstream. {@code isRepeat} while a key is held.
     */
    public static void play(View view, UiSound sound, boolean isRepeat) {
        view.playSoundEffect(effect(sound, isRepeat));
    }

    @SuppressWarnings("deprecation")
    static int effect(UiSound sound, boolean isRepeat) {
        if (sound == UiSound.ACTIVATE) {
            return SoundEffectConstants.CLICK;
        }

        int direction = sound.focusDirection();
        // API 33 varies the sound while a key is held.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            return SoundEffectConstants.getConstantForFocusDirection(direction, isRepeat);
        }

        return SoundEffectConstants.getContantForFocusDirection(direction);
    }
}
