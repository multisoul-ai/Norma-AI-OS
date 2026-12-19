use audio::PcmAudioChunk;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct CaptureMode {
    pub generation: u64,
    pub muted: bool,
}

pub(super) enum CaptureEvent {
    Stopped {
        generation: u64,
    },
    Ready {
        generation: u64,
    },
    Pcm {
        generation: u64,
        chunk: PcmAudioChunk,
    },
    Failed {
        generation: u64,
        message: String,
    },
}

pub(super) enum CallCommand {
    SetMuted(bool),
    SetInputEnabled {
        enabled: bool,
        revision: u64,
    },
    SetOutputBlocked(bool),
    AppendResult {
        event_id: String,
        kind: live_voice::AppendKind,
        delegation_id: Option<String>,
        content: String,
    },
}

#[derive(Debug)]
pub(super) enum CallEvent {
    InputReleased(u64),
    ToolsUnavailable(String),
    VadReady(bool),
    AppendAcknowledged(String),
    OutputBlocked(bool),
    Connected,
    Transcript(live_voice::TranscriptFragment),
    Usage(live_voice::LiveUsage),
    // Local upload gate changed; this is not a service ACK or a hardware shutdown receipt.
    Muted(bool),
    Delegation(live_voice::DelegationNotice),
    SpeechActivity(voice_input::VadObservation),
}

pub(super) struct CaptureInput {
    pub captured: async_channel::Receiver<CaptureEvent>,
    pub capture_mode: tokio::sync::watch::Sender<CaptureMode>,
    pub vad: Option<voice_input::SherpaVadClient>,
}

pub(super) struct CallEnd {
    pub usage: live_voice::LiveUsage,
    pub error: Option<String>,
}

#[derive(Debug)]
enum LoopError {
    Live(live_voice::LiveError),
    Other(String),
}
impl LoopError {
    fn message(self) -> String {
        match self {
            Self::Live(error) => error.to_string(),
            Self::Other(message) => message,
        }
    }
}
impl From<live_voice::LiveError> for LoopError {
    fn from(error: live_voice::LiveError) -> Self {
        Self::Live(error)
    }
}
impl From<String> for LoopError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}
impl From<&str> for LoopError {
    fn from(message: &str) -> Self {
        Self::Other(message.into())
    }
}

const UPLOAD_OBSERVATION_ENDED: &str = "Live upload observation ended";
// Active 100ms CoreAudio taps jitter by a few ms; wait 200ms before injecting keepalive silence.
const ACTIVE_CAPTURE_SILENCE_GRACE: std::time::Duration = std::time::Duration::from_millis(200);
// Skip synthetic keepalive silence once transport already has >=80ms (4x20ms) queued to send.
const SILENCE_SKIP_QUEUED_BYTES: usize = 640 * 4;

fn local_call_error(
    result: Result<(), LoopError>,
    requested_close: bool,
    outcome: &live_voice::LiveOutcome,
) -> Option<String> {
    if requested_close
        && outcome.usage.finalized
        && outcome.error.is_none()
        && matches!(
            &result,
            Err(LoopError::Live(live_voice::LiveError::NotReady))
        )
    {
        // A ready control branch can race the transport entering Closing on another thread.
        None
    } else if outcome.error.is_some()
        && matches!(&result, Err(LoopError::Other(m)) if m == UPLOAD_OBSERVATION_ENDED)
    {
        // The upload channel only closes because the transport task ended; report its real error.
        None
    } else {
        result.err().map(LoopError::message)
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/gpt_live_audio_loop_tests.rs"]
mod tests;

fn drain_microphone(
    control: &live_voice::LiveControl,
    microphone: &mut std::collections::VecDeque<u8>,
    retain_bytes: usize,
    must_trim: bool,
    submitted_samples: &mut u64,
    last_real_sample: &mut Option<u64>,
    dropped_input_bytes: &mut u64,
) -> Result<(), LoopError> {
    while microphone.len() > retain_bytes {
        let take = microphone.len().min(640);
        let mut bytes = vec![0; 640];
        for (slot, byte) in bytes.iter_mut().zip(microphone.drain(..take)) {
            *slot = byte;
        }
        let pcm = PcmAudioChunk::new(audio::PcmFormat::Pcm16, 16_000, 1, bytes)
            .map_err(|error| format!("Invalid microphone frame: {error:?}"))?;
        match control.send_audio(pcm) {
            Ok(()) => {
                *submitted_samples += 320;
                *last_real_sample = Some(*submitted_samples);
            }
            Err(live_voice::LiveError::Capacity) => {
                // Realtime speech is lossy: drop stale uplink audio instead of ending the call.
                *dropped_input_bytes += take as u64;
                if must_trim && microphone.len() > retain_bytes {
                    // Keep 16-bit PCM sample alignment when trimming local backlog for new capture.
                    let extra = (microphone.len() - retain_bytes) & !1;
                    microphone.drain(..extra);
                    *dropped_input_bytes += extra as u64;
                }
                break;
            }
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn maybe_warn_dropped_input(
    dropped_input_bytes: u64,
    logged_dropped_input_bytes: &mut u64,
    last_input_drop_log: &mut Option<tokio::time::Instant>,
    queued_audio_bytes: usize,
    microphone_bytes: usize,
) {
    if dropped_input_bytes != *logged_dropped_input_bytes
        && last_input_drop_log.is_none_or(|at| at.elapsed() >= std::time::Duration::from_secs(1))
    {
        *logged_dropped_input_bytes = dropped_input_bytes;
        *last_input_drop_log = Some(tokio::time::Instant::now());
        tracing::warn!(
            target: "norma_voice",
            dropped_bytes = dropped_input_bytes,
            queued_audio_bytes,
            microphone_bytes,
            "GPT-Live dropped stale uplink audio because transport fell behind"
        );
    }
}

pub(super) async fn run_audio_loop(
    mut connection: live_voice::LiveConnection,
    capture: CaptureInput,
    playback: crate::app::doubao::playback::PlaybackQueue,
    commands: async_channel::Receiver<CallCommand>,
    report_input: async_channel::Receiver<super::native_report::NativeReport>,
    events: async_channel::Sender<CallEvent>,
    cancellation: tokio_util::sync::CancellationToken,
) -> CallEnd {
    let control = connection.control();
    let _ = events.try_send(CallEvent::VadReady(capture.vad.is_some()));
    let CaptureInput {
        captured,
        capture_mode,
        mut vad,
    } = capture;
    let uploaded = control.observe_uploaded_audio();
    let mut microphone = std::collections::VecDeque::new();
    let mut output_blocked = false;
    let mut barge_in = super::output::BargeIn::default();
    let mut reports = super::native_report::NativeReports::default();
    let mut report_input_open = true;
    let mut mode = *capture_mode.borrow();
    let mut input_enabled = !mode.muted;
    let mut user_muted = false;
    let mut draining_generations = std::collections::BTreeSet::new();
    let mut release_pending = None;
    let mut mute_sequence = 0_u64;
    let mut dropped_output_bytes = 0_u64;
    let mut dropped_input_bytes = 0_u64;
    let mut logged_dropped_input_bytes = 0_u64;
    let mut last_input_drop_log: Option<tokio::time::Instant> = None;
    let mut last_mic_audio_at: Option<tokio::time::Instant> = None;
    let mut submitted_samples = 0_u64;
    let mut uploaded_samples = 0_u64;
    let mut last_real_sample = None;
    let mut clock = tokio::time::interval(std::time::Duration::from_millis(20));
    clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let send_event = |event| {
        events
            .try_send(event)
            .map_err(|_| "Live UI event queue is full or closed".to_owned())
    };
    let result: Result<(), LoopError> = async {
        let mut uploaded = uploaded?;
        if mode.muted { send_event(CallEvent::Connected)?; }
        loop {
            // Later protocol silence must not delay the fence for the last real microphone frame.
            if draining_generations.is_empty() && microphone.is_empty() && last_real_sample.is_none_or(|last| uploaded_samples >= last) {
                if let Some(revision) = release_pending.take() { send_event(CallEvent::InputReleased(revision))?; }
            }
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Ok(()),
                command = commands.recv() => {
                    let muted = match command.map_err(|_| "Live call controls closed")? {
                        CallCommand::SetMuted(muted) => {
                            user_muted = muted;
                            mute_sequence += 1;
                            control.send_command(&live_voice::LiveCommand::Mute { event_id: format!("desktop-mute-{mute_sequence}"), muted })?;
                            submitted_samples = 0;
                            uploaded_samples = 0;
                            last_real_sample = None;
                            if muted { microphone.clear(); draining_generations.clear(); last_mic_audio_at = None; }
                            send_event(CallEvent::Muted(muted))?;
                            user_muted || !input_enabled
                        }
                        CallCommand::SetInputEnabled { enabled, revision } => {
                            release_pending = (!enabled).then_some(revision);
                            if !enabled && !mode.muted { draining_generations.insert(mode.generation); }
                            if !enabled { last_mic_audio_at = None; }
                            input_enabled = enabled;
                            user_muted || !input_enabled
                        }
                        CallCommand::SetOutputBlocked(blocked) => {
                            output_blocked = blocked;
                            if blocked {
                                reports.clear();
                                // Controls have priority over the separate report ingress.
                                // Discard backlog here, before a queued unblock can run.
                                while let Ok(report) = report_input.try_recv() { drop(report); }
                            }
                            super::output::set_blocked(blocked, &playback, &control, &events)?;
                            continue;
                        }
                        CallCommand::AppendResult{event_id,kind,delegation_id,content}=> {
                            control.send_command(&live_voice::LiveCommand::Append{event_id,kind,delegation_id,content})?;
                            continue;
                        }
                    };
                    if muted == mode.muted { continue; }
                    // Closing a hold keeps the stream generation until its captured tail is drained.
                    let generation = mode.generation + u64::from(!muted || user_muted);
                    mode = CaptureMode { generation, muted };
                    capture_mode.send_replace(mode);
                }
                // Reclaim uploaded audio permits and advance VAD before producing new frames.
                observation = uploaded.recv() => {
                    let observation = observation.ok_or(UPLOAD_OBSERVATION_ENDED)?;
                    if observation.input_generation == mute_sequence {
                        uploaded_samples += observation.pcm.bytes.len() as u64 / 2;
                    }
                    if let Some(vad) = vad.as_mut() {
                        let observed = vad.observe_pcm(&observation.pcm).map_err(|error| error.to_string())?;
                        if let Some(dropped) = barge_in.observe(observed.speech_active, &observation.pcm, &playback) {
                            tracing::debug!(dropped_ms = dropped.as_millis(), "Live barge-in dropped stale playback");
                            // Withheld audio stays in model context; tell it the user never heard it.
                            control.send_command(&live_voice::LiveCommand::Append {
                                event_id: uuid::Uuid::new_v4().to_string(),
                                kind: live_voice::AppendKind::Instructions,
                                delegation_id: None,
                                content: format!("用户插话时，宿主丢弃了最多约{}毫秒尚未播出的语音；不要声称用户听到了这部分内容。", dropped.as_millis()),
                            })?;
                        }
                        if !observed.events.is_empty() || !observed.completed_spans.is_empty() {
                            send_event(CallEvent::SpeechActivity(observed))?;
                        }
                    }
                }
                _ = clock.tick() => {
                    reports.pump(|command, scope| control.send_scoped_append(command, scope))?;
                    if user_muted || microphone.is_empty() {
                        let capture_active = !user_muted && input_enabled;
                        let awaiting_next_chunk = capture_active
                            && last_mic_audio_at.is_some_and(|at| at.elapsed() < ACTIVE_CAPTURE_SILENCE_GRACE);
                        if !awaiting_next_chunk && control.queued_audio_bytes() < SILENCE_SKIP_QUEUED_BYTES {
                            match control.send_silence(320) {
                                Ok(()) => submitted_samples += 320,
                                Err(live_voice::LiveError::Capacity) => {}
                                Err(error) => return Err(error.into()),
                            }
                        }
                    } else {
                        // Send at least one 20ms frame and catch up to at most 100ms of local backlog.
                        let retain_bytes = microphone.len().saturating_sub(640).min(3200);
                        drain_microphone(
                            &control,
                            &mut microphone,
                            retain_bytes,
                            false,
                            &mut submitted_samples,
                            &mut last_real_sample,
                            &mut dropped_input_bytes,
                        )?;
                        maybe_warn_dropped_input(
                            dropped_input_bytes,
                            &mut logged_dropped_input_bytes,
                            &mut last_input_drop_log,
                            control.queued_audio_bytes(),
                            microphone.len(),
                        );
                    }
                },
                input = captured.recv() => match input.map_err(|_| "Microphone capture ended")? {
                    CaptureEvent::Ready { generation } if generation == mode.generation && !mode.muted => send_event(CallEvent::Connected)?,
                    CaptureEvent::Pcm { generation, chunk } if !user_muted && ((generation == mode.generation && !mode.muted) || draining_generations.contains(&generation)) => {
                        if chunk.format != audio::PcmFormat::Pcm16 || chunk.sample_rate_hz != 16_000 || chunk.channels != 1 || !chunk.bytes.len().is_multiple_of(2) {
                            return Err("Microphone returned invalid PCM".into());
                        }
                        // 16000 samples/s × 2B × 0.2s = 6400B of local microphone backlog.
                        if chunk.bytes.len() > 6400 { return Err("Microphone audio exceeded the 200ms buffer".into()); }
                        if generation == mode.generation && !mode.muted {
                            last_mic_audio_at = Some(tokio::time::Instant::now());
                        }
                        // Multiple capture blocks can already be ready after a scheduler stall.
                        if microphone.len() + chunk.bytes.len() > 6400 {
                            drain_microphone(
                                &control,
                                &mut microphone,
                                6400 - chunk.bytes.len(),
                                true,
                                &mut submitted_samples,
                                &mut last_real_sample,
                                &mut dropped_input_bytes,
                            )?;
                            maybe_warn_dropped_input(
                                dropped_input_bytes,
                                &mut logged_dropped_input_bytes,
                                &mut last_input_drop_log,
                                control.queued_audio_bytes(),
                                microphone.len(),
                            );
                        }
                        microphone.extend(chunk.bytes);
                    }
                    CaptureEvent::Stopped { generation } => {
                        if generation == mode.generation {
                            last_mic_audio_at = None;
                        }
                        draining_generations.retain(|pending| *pending > generation);
                    }
                    CaptureEvent::Failed { generation, message } if generation == mode.generation => return Err(message.into()),
                    _ => {},
                },
                error = playback.errors.recv() => return Err(error.map(|error| error.to_string()).unwrap_or_else(|_| "Live playback ended".into()).into()),
                event = connection.next_event() => match event {
                    Some(live_voice::LiveEvent::OutputAudio(pcm)) => {
                        if !output_blocked {
                            playback
                                .enqueue_live(pcm)
                                .map_err(|error| error.to_string())?;
                        }
                        tracing::trace!(buffered_ms=playback.buffered_duration().as_millis(), "Live playback backlog");
                        let dropped = control.dropped_output_audio_bytes();
                        if dropped != dropped_output_bytes {
                            dropped_output_bytes = dropped;
                            tracing::warn!(target: "norma_voice", dropped_bytes = dropped, "GPT-Live dropped output audio because the consumer lagged");
                        }
                    },
                    Some(live_voice::LiveEvent::Delegation(notice)) => send_event(CallEvent::Delegation(notice))?,
                    Some(live_voice::LiveEvent::Usage(usage)) => send_event(CallEvent::Usage(usage))?,
                    Some(live_voice::LiveEvent::Transcript(part)) => {
                        send_event(CallEvent::Transcript(part))?;
                    },
                    Some(live_voice::LiveEvent::Closed { .. }) | None => return Ok(()),
                    Some(live_voice::LiveEvent::Acknowledged {client_event_id, kind:live_voice::Acknowledgement::Appended(kind)} ) => {
                        reports.acknowledge(&client_event_id, kind);
                        send_event(CallEvent::AppendAcknowledged(client_event_id))?;
                    },
                    Some(live_voice::LiveEvent::Rejected { .. }) => return Err("Live service rejected a session command".into()),
                    _ => {},
                },
                report = report_input.recv(), if report_input_open => match report {
                    Ok(report) => { if !output_blocked { reports.push(report); } }
                    Err(_) => report_input_open = false,
                },
            }
        }
    }.await;
    // Stop local sound immediately; final cloud usage may take up to the protocol close deadline.
    let end_queued_audio_bytes = control.queued_audio_bytes();
    let end_microphone_bytes = microphone.len();
    let requested_close = cancellation.is_cancelled();
    cancellation.cancel();
    reports.clear();
    report_input.close();
    while let Ok(report) = report_input.try_recv() {
        drop(report);
    }
    commands.close();
    while let Ok(command) = commands.try_recv() {
        drop(command);
    }
    playback.end();
    control.close();
    let outcome = connection.finish().await;
    if let Some(error) = &outcome.error {
        tracing::warn!(target: "norma_voice", %error, reason = ?outcome.reason, "GPT-Live transport ended with error");
    }
    playback.wait_stopped().await;
    let local_error = local_call_error(result, requested_close, &outcome);
    if let Some(error) = &local_error {
        tracing::warn!(
            target: "norma_voice",
            %error,
            queued_audio_bytes = end_queued_audio_bytes,
            microphone_bytes = end_microphone_bytes,
            dropped_input_bytes,
            dropped_output_bytes,
            "GPT-Live audio loop ended with local error"
        );
    }
    CallEnd {
        usage: outcome.usage,
        error: local_error.or_else(|| outcome.error.map(|error| error.to_string())),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/gpt_live_output_audio_tests.rs"]
mod output_audio_tests;

#[cfg(test)]
#[path = "../../../tests/unit/gpt_live_native_report_audio_tests.rs"]
mod native_report_audio_tests;

#[cfg(test)]
#[path = "../../../tests/unit/gpt_live_uplink_backpressure_tests.rs"]
mod uplink_backpressure_tests;
