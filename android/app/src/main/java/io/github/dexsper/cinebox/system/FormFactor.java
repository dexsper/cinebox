package io.github.dexsper.cinebox.system;

import android.app.UiModeManager;
import android.content.Context;
import android.content.pm.PackageManager;
import android.content.res.Configuration;

/** What kind of device the app runs on. */
public final class FormFactor {
    private FormFactor() {}

    /**
     * Some TV boxes run phone Android and report a normal UI mode, but they
     * have no touchscreen, so that counts as a TV too.
     */
    public static boolean isTelevision(Context context) {
        UiModeManager uiMode = context.getSystemService(UiModeManager.class);
        if (uiMode != null && uiMode.getCurrentModeType() == Configuration.UI_MODE_TYPE_TELEVISION) {
            return true;
        }

        PackageManager packages = context.getPackageManager();
        if (packages.hasSystemFeature(PackageManager.FEATURE_LEANBACK)) {
            return true;
        }

        return !packages.hasSystemFeature(PackageManager.FEATURE_TOUCHSCREEN);
    }
}
