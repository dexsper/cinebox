package io.github.dexsper.cinebox.system;

import static org.junit.Assert.assertEquals;

import android.graphics.Insets;
import android.view.WindowInsets;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;

@RunWith(RobolectricTestRunner.class)
public class SystemEventsTest {
    @Test
    public void shouldCoverTheBarsTheCutoutAndTheKeyboard() {
        WindowInsets insets = new WindowInsets.Builder()
                .setInsets(WindowInsets.Type.statusBars(), Insets.of(0, 72, 0, 0))
                .setInsets(WindowInsets.Type.navigationBars(), Insets.of(0, 0, 0, 48))
                .setInsets(WindowInsets.Type.displayCutout(), Insets.of(90, 0, 0, 0))
                .setInsets(WindowInsets.Type.ime(), Insets.of(0, 0, 0, 800))
                .build();

        assertEquals(new CoveredInsets(90, 72, 0, 48, 800), SystemEvents.coveredBy(insets));
    }

    @Test
    public void shouldCoverNothingWithoutBars() {
        WindowInsets insets = new WindowInsets.Builder().build();

        assertEquals(new CoveredInsets(0, 0, 0, 0, 0), SystemEvents.coveredBy(insets));
    }
}
