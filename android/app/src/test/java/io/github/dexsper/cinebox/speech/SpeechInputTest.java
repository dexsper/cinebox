package io.github.dexsper.cinebox.speech;

import static org.junit.Assert.assertArrayEquals;
import static org.junit.Assert.assertEquals;
import static org.junit.Assert.assertNull;
import static org.robolectric.Shadows.shadowOf;

import android.Manifest;
import android.app.Activity;
import android.content.Intent;
import android.speech.RecognizerIntent;

import org.junit.Test;
import org.junit.runner.RunWith;
import org.robolectric.Robolectric;
import org.robolectric.RobolectricTestRunner;
import org.robolectric.shadows.ShadowActivity;
import org.robolectric.shadows.ShadowSpeechRecognizer;

import java.util.List;

@RunWith(RobolectricTestRunner.class)
public class SpeechInputTest {
    private final Activity activity = Robolectric.buildActivity(Activity.class).setup().get();
    private final RecordingSpeechListener listener = new RecordingSpeechListener();
    private final SpeechInput speech = new SpeechInput(activity, listener);

    private static Intent lastListen() {
        return shadowOf(ShadowSpeechRecognizer.getLatestSpeechRecognizer()).getLastRecognizerIntent();
    }

    @Test
    public void shouldAskForTheMicrophoneFirst() {
        speech.start("ru-RU");

        ShadowActivity.PermissionsRequest request = shadowOf(activity).getLastRequestedPermission();
        assertEquals(SpeechInput.PERMISSION_REQUEST, request.requestCode);
        assertArrayEquals(new String[] {Manifest.permission.RECORD_AUDIO}, request.requestedPermissions);
        assertNull(ShadowSpeechRecognizer.getLatestSpeechRecognizer());
    }

    @Test
    public void shouldListenInTheLanguageOnceGranted() {
        speech.start("ru-RU");
        speech.onPermissionResult(true);

        assertEquals("ru-RU", lastListen().getStringExtra(RecognizerIntent.EXTRA_LANGUAGE));
        assertEquals(List.of(), listener.events);
    }

    @Test
    public void shouldListenRightAwayWithThePermission() {
        shadowOf(activity.getApplication()).grantPermissions(Manifest.permission.RECORD_AUDIO);

        speech.start("en-US");

        assertEquals("en-US", lastListen().getStringExtra(RecognizerIntent.EXTRA_LANGUAGE));
        assertNull(shadowOf(activity).getLastRequestedPermission());
    }

    @Test
    public void shouldEndWhenThePermissionIsDenied() {
        speech.start("ru-RU");
        speech.onPermissionResult(false);

        assertEquals(List.of("ended"), listener.events);
    }

    @Test
    public void shouldEndWhenStoppedWhileAskingForThePermission() {
        speech.start("ru-RU");
        speech.stop();
        speech.onPermissionResult(true);

        assertEquals(List.of("ended"), listener.events);
        assertNull(ShadowSpeechRecognizer.getLatestSpeechRecognizer());
    }
}
