package io.github.dexsper.cinebox.player;

import static org.junit.Assert.assertEquals;

import androidx.media3.common.PlaybackException;

import org.junit.Test;

public class PlaybackFailureTest {
    @Test
    public void shouldBlameTheNetworkForReadErrors() {
        assertEquals(PlaybackFailure.NETWORK, PlaybackFailure.of(PlaybackException.ERROR_CODE_IO_UNSPECIFIED));
        assertEquals(PlaybackFailure.NETWORK, PlaybackFailure.of(PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS));
        assertEquals(
                PlaybackFailure.NETWORK,
                PlaybackFailure.of(PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT)
        );
    }

    @Test
    public void shouldCallFormatsTheDeviceCannotPlayUnsupported() {
        assertEquals(
                PlaybackFailure.UNSUPPORTED,
                PlaybackFailure.of(PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED)
        );
        assertEquals(
                PlaybackFailure.UNSUPPORTED,
                PlaybackFailure.of(PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED)
        );
        assertEquals(
                PlaybackFailure.UNSUPPORTED,
                PlaybackFailure.of(PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES)
        );
    }

    @Test
    public void shouldCallEverythingElseOther() {
        assertEquals(PlaybackFailure.OTHER, PlaybackFailure.of(PlaybackException.ERROR_CODE_UNSPECIFIED));
        assertEquals(PlaybackFailure.OTHER, PlaybackFailure.of(PlaybackException.ERROR_CODE_DECODER_INIT_FAILED));
        assertEquals(PlaybackFailure.OTHER, PlaybackFailure.of(PlaybackException.ERROR_CODE_TIMEOUT));
    }
}
