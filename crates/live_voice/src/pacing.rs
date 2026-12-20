use crate::LiveError;
use audio::PcmAudioChunk;
use std::time::Duration;

#[derive(Default)]
pub struct AudioPacer {
    next: Duration,
}

impl AudioPacer {
    pub fn reserve(&mut self, now: Duration, pcm: &PcmAudioChunk) -> Result<Duration, LiveError> {
        self.reserve_for_transmit(now, pcm, false)
    }

    /// Schedule the next upload frame. When transport already holds queued audio,
    /// pace at 1.25x so minor write jitter and clock drift drain instead of ratcheting
    /// permanently toward the 1s uplink cap, while still preventing instantaneous bursts.
    pub(crate) fn reserve_for_transmit(
        &mut self,
        now: Duration,
        pcm: &PcmAudioChunk,
        has_backlog: bool,
    ) -> Result<Duration, LiveError> {
        super::session::validate_audio(pcm)?;
        let start = self.next.max(now);
        // 16k mono PCM16 has 32000 bytes/s; the one-second input bound prevents overflow.
        let duration = Duration::from_nanos(pcm.bytes.len() as u64 * 1_000_000_000 / 32_000);
        let step = if has_backlog {
            duration * 4 / 5
        } else {
            duration
        };
        self.next = start + step;
        Ok(start)
    }
}
