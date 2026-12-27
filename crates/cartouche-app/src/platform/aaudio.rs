//! AAudio, Android's own output.

use ndk::audio::{
    AudioCallbackResult, AudioContentType, AudioDirection, AudioFormat, AudioPerformanceMode,
    AudioSharingMode, AudioStream, AudioStreamBuilder, AudioStreamState, AudioUsage,
};

use super::around::outputs;
use crate::play::sound::{Pipe, Speaker, Speakers};

pub(crate) struct Phone;

impl Speakers for Phone {
    fn open(&self, pipe: &Pipe, quick: bool) -> Result<Box<dyn Speaker>, String> {
        let text = |error: ndk::audio::AudioError| error.to_string();
        let mode = if quick {
            AudioPerformanceMode::LowLatency
        } else {
            AudioPerformanceMode::None
        };
        let outputs = outputs();
        let (pulls, lost) = (pipe.clone(), pipe.clone());
        let stream = AudioStreamBuilder::new()
            .map_err(text)?
            .direction(AudioDirection::Output)
            .channel_count(2)
            .format(AudioFormat::PCM_I16)
            // So that Android sends it where the player hears their games, headset included.
            .usage(AudioUsage::Game)
            .content_type(AudioContentType::Music)
            .performance_mode(mode)
            .sharing_mode(AudioSharingMode::Shared)
            .data_callback(Box::new(move |_, data, pairs| {
                let count = usize::try_from(pairs).unwrap_or(0) * 2;
                // Safety: AAudio gives room for that many pairs of the format asked for.
                let out = unsafe { std::slice::from_raw_parts_mut(data.cast::<i16>(), count) };
                pulls.pull(out, |sample| sample);
                AudioCallbackResult::Continue
            }))
            .error_callback(Box::new(move |_, _| lost.lost()))
            .open_stream()
            .map_err(text)?;
        stream.request_start().map_err(text)?;
        Ok(Box::new(Open { stream, outputs }))
    }
}

struct Open {
    stream: AudioStream,
    /// How often the phone's outputs had changed when it opened.
    outputs: u32,
}

impl Speaker for Open {
    fn rate(&self) -> u32 {
        u32::try_from(self.stream.sample_rate()).unwrap_or(0)
    }

    fn burst(&self) -> u32 {
        u32::try_from(self.stream.frames_per_burst()).unwrap_or(0)
    }

    fn is_lost(&self) -> bool {
        // A stream may stay on the phone's speaker when a headset arrives.
        self.stream.state() == AudioStreamState::Disconnected || self.outputs != outputs()
    }
}
