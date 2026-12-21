package io.github.dexsper.cinebox.system;

import android.app.Activity;
import android.graphics.Insets;
import android.os.Build;
import android.view.WindowInsets;
import android.window.OnBackInvokedDispatcher;

import androidx.annotation.RequiresApi;

/** Window insets and the system Back, which the app handles itself. */
public final class SystemEvents {
    private SystemEvents() {}

    /** Once the activity has its window. */
    public static void watch(Activity activity, SystemListener listener) {
        // Before Android 11 the window is laid out clear of the bars and the cutout.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            watchInsets(activity, listener);
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.BAKLAVA) {
            takeBack(activity, listener);
        }
    }

    @RequiresApi(Build.VERSION_CODES.R)
    static CoveredInsets coveredBy(WindowInsets insets) {
        int covering = WindowInsets.Type.systemBars() | WindowInsets.Type.displayCutout();
        Insets covered = insets.getInsets(covering);
        int keyboard = insets.getInsets(WindowInsets.Type.ime()).bottom;
        return new CoveredInsets(covered.left, covered.top, covered.right, covered.bottom, keyboard);
    }

    /** From Android 15 the window is drawn edge to edge, under the navigation bar and the display cutout. */
    @RequiresApi(Build.VERSION_CODES.R)
    private static void watchInsets(Activity activity, SystemListener listener) {
        activity.getWindow().getDecorView().setOnApplyWindowInsetsListener((view, insets) -> {
            listener.onInsetsChanged(coveredBy(insets));
            return view.onApplyWindowInsets(insets);
        });
    }

    /**
     * From Android 16 an app targeting API 36 gets no KEYCODE_BACK: the system
     * finishes the activity on Back unless a callback takes it. The app decides
     * itself: it goes back a screen, and from the first one it closes. Before
     * Android 16 Back still comes as a key, so nothing is registered there.
     */
    @RequiresApi(Build.VERSION_CODES.BAKLAVA)
    private static void takeBack(Activity activity, SystemListener listener) {
        int priority = OnBackInvokedDispatcher.PRIORITY_DEFAULT;
        activity.getOnBackInvokedDispatcher().registerOnBackInvokedCallback(priority, listener::onBack);
    }
}
