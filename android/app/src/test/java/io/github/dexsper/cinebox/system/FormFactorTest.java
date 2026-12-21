package io.github.dexsper.cinebox.system;

import static org.junit.Assert.assertFalse;
import static org.junit.Assert.assertTrue;
import static org.robolectric.Shadows.shadowOf;

import android.app.UiModeManager;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.res.Configuration;

import androidx.test.core.app.ApplicationProvider;

import org.junit.Before;
import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.shadows.ShadowPackageManager;

@RunWith(RobolectricTestRunner.class)
public class FormFactorTest {
    private final Context context = ApplicationProvider.getApplicationContext();
    private final ShadowPackageManager packages = shadowOf(context.getPackageManager());

    @Before
    public void setUp() {
        packages.setSystemFeature(PackageManager.FEATURE_TOUCHSCREEN, true);
        packages.setSystemFeature(PackageManager.FEATURE_LEANBACK, false);
    }

    @Test
    public void shouldSeeAPhone() {
        assertFalse(FormFactor.isTelevision(context));
    }

    @Test
    public void shouldSeeATelevisionByItsUiMode() {
        UiModeManager uiMode = context.getSystemService(UiModeManager.class);
        shadowOf(uiMode).setCurrentModeType(Configuration.UI_MODE_TYPE_TELEVISION);

        assertTrue(FormFactor.isTelevision(context));
    }

    @Test
    public void shouldSeeATelevisionByLeanback() {
        packages.setSystemFeature(PackageManager.FEATURE_LEANBACK, true);

        assertTrue(FormFactor.isTelevision(context));
    }

    @Test
    public void shouldSeeATelevisionInABoxWithoutATouchscreen() {
        packages.setSystemFeature(PackageManager.FEATURE_TOUCHSCREEN, false);

        assertTrue(FormFactor.isTelevision(context));
    }
}
