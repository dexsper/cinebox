package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.content.pm.PackageManager;
import android.util.Rational;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;

import java.util.ArrayList;
import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class PictureInPictureTest {
    private final List<PipState> states = new ArrayList<>();
    private final PlayerListener listener = new PlayerListener() {
        @Override
        public void onPlayerChanged() {}

        @Override
        public void onPictureInPictureChanged(PipState state) {
            states.add(state);
        }
    };
    private Activity activity;

    @Before
    public void setUp() {
        activity = Robolectric.buildActivity(Activity.class).setup().get();
        shadowOf(activity.getPackageManager()).setSystemFeature(PackageManager.FEATURE_PICTURE_IN_PICTURE, true);
    }

    @Test
    public void shouldKeepTheVideoAspect() {
        assertEquals(new Rational(16, 9), PictureInPicture.aspectOf(1920, 1080));
    }

    @Test
    public void shouldClampTheAspectToTheSystemLimits() {
        assertEquals(new Rational(239, 100), PictureInPicture.aspectOf(3000, 1000));
        assertEquals(new Rational(100, 239), PictureInPicture.aspectOf(1000, 3000));
    }

    @Test
    public void shouldHaveNoAspectWhileTheSizeIsUnknown() {
        assertNull(PictureInPicture.aspectOf(0, 1080));
        assertNull(PictureInPicture.aspectOf(1920, 0));
    }

    @Test
    public void shouldFollowPlaybackAndTheWindow() {
        PictureInPicture pip = new PictureInPicture(activity, false, listener);

        pip.update(true, 1920, 1080, null);
        pip.onModeChanged(true);
        pip.onModeChanged(false);
        pip.update(false, 1920, 1080, null);

        assertEquals(List.of(PipState.READY, PipState.SHOWN, PipState.READY, PipState.OFF), states);
    }

    @Test
    public void shouldSkipAnUnchangedUpdate() {
        PictureInPicture pip = new PictureInPicture(activity, false, listener);

        pip.update(true, 1920, 1080, null);
        pip.update(true, 1920, 1080, null);

        assertEquals(List.of(PipState.READY), states);
    }

    @Test
    public void shouldStayOffOnTelevision() {
        PictureInPicture pip = new PictureInPicture(activity, true, listener);

        pip.update(true, 1920, 1080, null);

        assertEquals(List.of(), states);
    }
}
