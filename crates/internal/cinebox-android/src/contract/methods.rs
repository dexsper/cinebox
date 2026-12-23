//! The Java methods this side calls, each marked `@CalledFromRust` in Java.

use jni::Env;
use jni::objects::{JObject, JValue, JValueOwned};
use jni::signature::MethodSignature;
use jni::strings::JNIStr;

/// A Java instance method, by name and JNI signature.
pub(crate) struct JavaMethod {
    pub(crate) name: &'static JNIStr,
    pub(crate) signature: MethodSignature<'static, 'static>,
}

impl JavaMethod {
    const fn new(name: &'static JNIStr, signature: MethodSignature<'static, 'static>) -> Self {
        Self { name, signature }
    }

    pub(crate) fn call<'local>(
        &self,
        env: &mut Env<'local>,
        object: &JObject<'_>,
        args: &[JValue<'_>],
    ) -> jni::errors::Result<JValueOwned<'local>> {
        env.call_method(object, self.name, &self.signature, args)
    }
}

/// Declares a [`JavaMethod`] constant per `NAME = "javaName" "signature";` line,
/// and `ALL`, every one of them, which the contract tests check. A constant
/// cannot be left out of `ALL` this way.
macro_rules! java_methods {
    ($($constant:ident = $name:tt $signature:tt;)+) => {
        use super::JavaMethod;

        $(
            pub(crate) const $constant: JavaMethod = JavaMethod::new(::jni::jni_str!($name), ::jni::jni_sig!($signature));
        )+

        #[cfg(test)]
        pub(crate) const ALL: &[JavaMethod] = &[$($constant),+];
    };
}

/// `io.github.dexsper.cinebox.CineboxActivity`.
pub(crate) mod activity {
    java_methods! {
        VIDEO_PLAYER = "videoPlayer" "()Lio/github/dexsper/cinebox/player/VideoPlayer;";
        KEEP_SCREEN_ON = "keepScreenOn" "(Z)V";
        IS_TELEVISION = "isTelevision" "()Z";
        LOCK_LANDSCAPE = "lockLandscape" "(Z)V";
        PLAY_UI_SOUND = "playUiSound" "(IZ)V";
        SET_MEDIA_METADATA = "setMediaMetadata" "(Ljava/lang/String;Ljava/lang/String;J[B)V";
        SET_MEDIA_PLAYBACK = "setMediaPlayback" "(ZJZZ)V";
        CLEAR_MEDIA_SESSION = "clearMediaSession" "()V";
        IS_SPEECH_INPUT_AVAILABLE = "isSpeechInputAvailable" "()Z";
        START_SPEECH_INPUT = "startSpeechInput" "(Ljava/lang/String;)V";
        STOP_SPEECH_INPUT = "stopSpeechInput" "()V";
        START_TEXT_INPUT = "startTextInput" "(IILjava/lang/String;II)V";
        UPDATE_TEXT_INPUT = "updateTextInput" "(Ljava/lang/String;II)V";
        STOP_TEXT_INPUT = "stopTextInput" "()V";
        PICK_FILE = "pickFile" "(I)V";
    }
}

/// `io.github.dexsper.cinebox.player.VideoPlayer`.
pub(crate) mod video_player {
    java_methods! {
        LOAD = "load" "(Ljava/lang/String;Ljava/lang/String;Ljava/lang/String;J)V";
        STOP = "stop" "()V";
        SET_PAUSED = "setPaused" "(Z)V";
        SEEK_TO = "seekTo" "(J)V";
        SEEK_BY = "seekBy" "(J)V";
        SELECT_AUDIO = "selectAudio" "(I)V";
        SELECT_SUBTITLE = "selectSubtitle" "(I)V";
        PLACE = "place" "(IIII)V";
        STATE = "state" "()Lio/github/dexsper/cinebox/player/PlayerState;";
        TRACKS = "tracks" "()Ljava/lang/String;";
        DECODER_NAME = "decoderName" "()Ljava/lang/String;";
        DECODER_FORMAT = "decoderFormat" "()Ljava/lang/String;";
    }
}

/// `io.github.dexsper.cinebox.player.PlayerState`.
pub(crate) mod player_state {
    java_methods! {
        POSITION_MS = "positionMs" "()J";
        DURATION_MS = "durationMs" "()J";
        IS_PAUSED = "isPaused" "()Z";
        HAS_ENDED = "hasEnded" "()Z";
        VIDEO_WIDTH = "videoWidth" "()I";
        VIDEO_HEIGHT = "videoHeight" "()I";
        SUBTITLE = "subtitle" "()Ljava/lang/String;";
        FAILURE = "failure" "()I";
        FAILURE_MESSAGE = "failureMessage" "()Ljava/lang/String;";
    }
}
