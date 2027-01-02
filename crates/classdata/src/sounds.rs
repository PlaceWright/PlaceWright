//! What scripts read of sounds, of the newer audio instances and of a `VideoPlayer` before anything has
//! played, and the property that carries what was done to one to the clients.

use placewright_core::{sound, ClassDbBuilder, PropertyInfo, PropertyTags, Value, ValueType};

pub(crate) fn add(builder: &mut ClassDbBuilder) {
    for class in ["Sound", "AudioPlayer", "AudioTextToSpeech", "VideoPlayer"] {
        builder.add_default(class, "TimeLength", Value::Number(0.0));
        let mut cue = PropertyInfo::new(sound::CUE, ValueType::Bytes);
        cue.tags = PropertyTags {
            not_scriptable: true,
            hidden: true,
            does_not_serialize: true,
            ..PropertyTags::default()
        };
        builder.add_property(class, cue);
    }
    for (class, property) in [
        ("Sound", "IsLoaded"),
        ("Sound", "IsPlaying"),
        ("AudioPlayer", "IsPlaying"),
        ("AudioPlayer", "IsReady"),
        ("AudioSpeechToText", "VoiceDetected"),
        ("AudioTextToSpeech", "IsLoaded"),
        ("AudioTextToSpeech", "IsPlaying"),
        ("VideoPlayer", "IsLoaded"),
        ("VideoPlayer", "IsPlaying"),
        ("Wire", "Connected"),
    ] {
        builder.add_default(class, property, Value::Bool(false));
    }
    builder
        .add_default("VideoPlayer", "Resolution", Value::Vector2([0.0; 2]))
        .add_default("Sound", "IsPaused", Value::Bool(true))
        .add_default("Sound", "PlaybackLoudness", Value::Number(0.0))
        .add_default("AudioAnalyzer", "PeakLevel", Value::Number(0.0))
        .add_default("AudioAnalyzer", "RmsLevel", Value::Number(0.0))
        .add_default("AudioRecorder", "TimeLength", Value::Number(0.0))
        .add_default("SoundEffect", "Enabled", Value::Bool(true))
        .add_default("SoundEffect", "Priority", Value::Int(0));
}
