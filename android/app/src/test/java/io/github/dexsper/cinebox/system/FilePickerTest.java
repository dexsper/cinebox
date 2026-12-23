package io.github.dexsper.cinebox.system;

import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.robolectric.Shadows.shadowOf;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.shadows.ShadowActivity;

import java.io.ByteArrayInputStream;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class FilePickerTest {
    private static final Uri FILE = Uri.parse("content://files/index.ts");

    private final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
    private final RecordingListener listener = new RecordingListener();
    private final FilePicker picker = new FilePicker(activity, listener, Runnable::run);

    /** The picker answers with {@link #FILE}, which holds {@code text}. */
    private void answer(String text) {
        byte[] contents = text.getBytes(StandardCharsets.UTF_8);
        shadowOf(activity.getContentResolver()).registerInputStream(FILE, new ByteArrayInputStream(contents));
        picker.onResult(new Intent().setData(FILE));
    }

    @Test
    public void shouldShowEveryDocumentThatCanBeRead() {
        picker.open(10);

        ShadowActivity.IntentForResult request = shadowOf(activity).getNextStartedActivityForResult();
        assertEquals(FilePicker.PICK_REQUEST, request.requestCode);
        assertEquals(Intent.ACTION_OPEN_DOCUMENT, request.intent.getAction());
        assertEquals("*/*", request.intent.getType());
    }

    @Test
    public void shouldNotOpenASecondPicker() {
        picker.open(10);
        picker.open(10);

        shadowOf(activity).getNextStartedActivityForResult();
        assertNull(shadowOf(activity).getNextStartedActivityForResult());
    }

    @Test
    public void shouldReadAFileUpToTheLimit() {
        picker.open(5);
        answer("12345");

        assertEquals(List.of("picked index.ts: 12345"), listener.events);
    }

    @Test
    public void shouldRefuseALargerFile() {
        picker.open(4);
        answer("12345");

        assertEquals(List.of("too big"), listener.events);
    }

    @Test
    public void shouldTellThatTheUserLeftWithoutAFile() {
        picker.open(10);
        picker.onResult(null);

        assertEquals(List.of("cancelled"), listener.events);
    }

    private static final class RecordingListener implements FilePickListener {
        private final List<String> events = new ArrayList<>();

        @Override
        public void onFilePicked(String name, byte[] contents) {
            events.add("picked " + name + ": " + new String(contents, StandardCharsets.UTF_8));
        }

        @Override
        public void onFilePickCancelled() {
            events.add("cancelled");
        }

        @Override
        public void onFileTooBig() {
            events.add("too big");
        }

        @Override
        public void onFilePickFailed(String reason) {
            events.add("failed: " + reason);
        }
    }
}
