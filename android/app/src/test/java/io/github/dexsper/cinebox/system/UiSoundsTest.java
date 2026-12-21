package io.github.dexsper.cinebox.system;

import static org.junit.Assert.assertEquals;

import android.view.SoundEffectConstants;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

@RunWith(RobolectricTestRunner.class)
public class UiSoundsTest {
    @Test
    public void shouldClickOnActivate() {
        assertEquals(SoundEffectConstants.CLICK, UiSounds.effect(UiSound.ACTIVATE, false));
        assertEquals(SoundEffectConstants.CLICK, UiSounds.effect(UiSound.ACTIVATE, true));
    }

    @Test
    public void shouldSoundTheFocusDirection() {
        assertEquals(SoundEffectConstants.NAVIGATION_UP, UiSounds.effect(UiSound.UP, false));
        assertEquals(SoundEffectConstants.NAVIGATION_DOWN, UiSounds.effect(UiSound.DOWN, false));
        assertEquals(SoundEffectConstants.NAVIGATION_LEFT, UiSounds.effect(UiSound.LEFT, false));
        assertEquals(SoundEffectConstants.NAVIGATION_RIGHT, UiSounds.effect(UiSound.RIGHT, false));
    }

    @Test
    public void shouldVaryTheSoundWhileAKeyIsHeld() {
        assertEquals(SoundEffectConstants.NAVIGATION_REPEAT_UP, UiSounds.effect(UiSound.UP, true));
        assertEquals(SoundEffectConstants.NAVIGATION_REPEAT_RIGHT, UiSounds.effect(UiSound.RIGHT, true));
    }
}
