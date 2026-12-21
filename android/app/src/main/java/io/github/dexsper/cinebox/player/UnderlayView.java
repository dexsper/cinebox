package io.github.dexsper.cinebox.player;

import android.content.Context;
import android.graphics.Region;
import android.view.SurfaceView;

/**
 * SurfaceView marks its area of the window transparent, and the compositor
 * then skips the window there. The app draws controls and subtitles over the
 * picture in the window's own surface, so the window has to be composited
 * there too.
 */
final class UnderlayView extends SurfaceView {
    UnderlayView(Context context) {
        super(context);
    }

    @Override
    public boolean gatherTransparentRegion(Region region) {
        return true;
    }
}
