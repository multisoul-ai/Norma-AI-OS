use super::*;
use crate::app::{
    doubao::playback::start_playback_with,
    voice::playback::AssistantAudioSink,
    voice_window_inset::{TtsPlaybackSource, VoiceWindowInsetEventBus},
};
use audio::PcmFormat;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};
use tokio::net::TcpListener;
use tokio_tungstenite::{accept_async, tungstenite::Message};
use tokio_util::sync::CancellationToken;

struct DummySink(Arc<AtomicBool>);
impl AssistantAudioSink for DummySink {
    fn write_chunk(&mut self, _: &PcmAudioChunk) -> Result<std::time::Duration, String> {
        Ok(std::time::Duration::from_millis(20))
    }
    fn stop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

fn decode_pcm(packet: &Value) -> Vec<u8> {
    base64::Engine::decode(
        &base64::engine::general_purpose::STANDARD,
        packet["audio"].as_str().expect("PCM字段"),
    )
    .expect("PCM解码")
}

/// 活跃收音期间100ms采集块偶发晚到（模拟CoreAudio抖动）不得插入多余20ms合成静音；
/// 当采集真正停顿超过200ms后仍须恢复静音保活。
///
/// 数据构造：5块100ms非零PCM（0x22×3200B，共25帧20ms），每块间隔110ms（晚到10ms）。
/// 执行过程：首帧就绪后暂停时钟→按110ms间隔送入5块并步进时钟→停止输入再推进300ms→正常关闭。
/// 预期结果：首帧非零到第25帧非零之间插入的全零帧数为0；停顿超过200ms后恢复至少1帧全零保活。
#[tokio::test]
async fn live_audio_active_capture_jitter_does_not_inject_phantom_silence() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("本地服务");
    let address = listener.local_addr().expect("地址");
    let (first_tx, first_rx) = tokio::sync::oneshot::channel();
    let (frames_tx, frames_rx) = async_channel::unbounded::<Vec<u8>>();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.expect("客户端");
        let mut socket = accept_async(tcp).await.expect("握手");
        let _ = socket.next().await.expect("start").expect("完整start");
        socket
            .send(Message::Text(
                json!({"type":"session.started","session":{"id":"jitter-silence","model":"gpt-live-1"}})
                    .to_string()
                    .into(),
            ))
            .await
            .expect("started");
        let first = socket.next().await.expect("首帧").expect("完整首帧");
        assert!(
            first
                .to_text()
                .expect("文本")
                .contains("session.input_audio.append"),
            "首帧为上传节拍"
        );
        first_tx.send(()).expect("首帧就绪");
        while let Some(Ok(message)) = socket.next().await {
            let value: Value =
                serde_json::from_str(message.to_text().expect("文本")).expect("JSON");
            if value["type"] == "session.close" {
                break;
            }
            if value["type"] == "session.input_audio.append" {
                let _ = frames_tx.send(decode_pcm(&value)).await;
            }
        }
        socket
            .send(Message::Text(
                json!({"type":"session.closed","reason":"close_requested","session":{"id":"jitter-silence","model":"gpt-live-1"},"usage":{"seconds":0.8}})
                    .to_string()
                    .into(),
            ))
            .await
            .expect("closed");
    });

    let connection = live_voice::connect_loopback(
        address,
        live_voice::LiveConfig::default(),
        "fixture",
        CancellationToken::new(),
    )
    .await
    .expect("连接");
    let (bus, _wake) = VoiceWindowInsetEventBus::new();
    let playback = start_playback_with(
        move || Box::new(DummySink(Arc::new(AtomicBool::new(false)))),
        bus.sink(TtsPlaybackSource::GptLive),
    );
    let (input, captured) = async_channel::bounded(16);
    let (_commands, controls) = async_channel::bounded(4);
    let (events, _visible) = async_channel::bounded(32);
    let (capture_mode, _mode) = tokio::sync::watch::channel(CaptureMode {
        generation: 0,
        muted: false,
    });
    let cancellation = CancellationToken::new();
    let worker = tokio::spawn(run_audio_loop(
        connection,
        CaptureInput {
            captured,
            capture_mode,
            vad: None,
        },
        playback,
        controls,
        async_channel::bounded(1).1,
        events,
        cancellation.clone(),
    ));

    first_rx.await.expect("等待上传时钟启动");
    tokio::time::pause();
    for _ in 0..5 {
        input
            .send(CaptureEvent::Pcm {
                generation: 0,
                chunk: PcmAudioChunk::new(PcmFormat::Pcm16, 16_000, 1, vec![0x22; 3200])
                    .expect("100ms非零PCM"),
            })
            .await
            .expect("送入采集块");
        for _ in 0..11 {
            tokio::time::advance(std::time::Duration::from_millis(10)).await;
            for _ in 0..4 {
                tokio::task::yield_now().await;
            }
        }
    }
    // 停止输入后再推进300ms（超过200ms停滞宽限），验证保活静音可恢复。
    for _ in 0..30 {
        tokio::time::advance(std::time::Duration::from_millis(10)).await;
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
    }
    tokio::time::resume();
    cancellation.cancel();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(3), worker)
        .await
        .expect("worker退出有界")
        .expect("worker无panic");
    assert!(
        outcome.error.is_none(),
        "抖动期间不应报错中断：{:?}",
        outcome.error
    );
    assert!(outcome.usage.finalized, "正常关闭应确认用量");
    server.await.expect("服务端结束");

    let mut real_frames = 0_usize;
    let mut phantom_silences = 0_usize;
    let mut keepalive_after_stall = 0_usize;
    while let Ok(bytes) = frames_rx.try_recv() {
        let is_zero = bytes.iter().all(|b| *b == 0);
        if !is_zero {
            assert!(
                bytes.iter().all(|b| *b == 0x22),
                "非零帧必须全部来自真实采集PCM"
            );
            real_frames += 1;
        } else if real_frames > 0 && real_frames < 25 {
            phantom_silences += 1;
        } else if real_frames >= 25 {
            keepalive_after_stall += 1;
        }
    }
    assert_eq!(real_frames, 25, "5块100ms真实PCM应完整上传为25帧");
    assert_eq!(
        phantom_silences, 0,
        "100ms采集块晚到10ms时不得在真实语音之间插入合成静音"
    );
    assert!(
        keepalive_after_stall >= 1,
        "采集真正停顿超过200ms后应恢复静音保活"
    );
}

/// 上行1秒传输预算被占满时，音频循环必须丢弃过时上行PCM而不是终止通话，
/// 且在排空后继续上传最新语音并正常释放松键栅栏。
///
/// 数据构造：暂停时钟后连续注入13块100ms PCM（总41,600B > 本地6,400B + 传输32,000B），
/// 最后1块标记为0x44；期间再推进20ms时钟滴答触发满队背压。
/// 执行过程：满队期间断言worker不退出→恢复时钟等待0x44送达→松键+Stopped→确认InputReleased(1)→关闭。
/// 预期结果：不出现LiveError::Capacity中断；新鲜0x44语音送达；松键栅栏正常放行；优雅关闭无错。
#[tokio::test]
async fn live_audio_uplink_capacity_drops_stale_pcm_instead_of_ending_call() {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("本地服务");
    let address = listener.local_addr().expect("地址");
    let (first_tx, first_rx) = tokio::sync::oneshot::channel();
    let (fresh_tx, fresh_rx) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (tcp, _) = listener.accept().await.expect("客户端");
        let mut socket = accept_async(tcp).await.expect("握手");
        let _ = socket.next().await.expect("start").expect("完整start");
        socket
            .send(Message::Text(
                json!({"type":"session.started","session":{"id":"uplink-drop","model":"gpt-live-1"}})
                    .to_string()
                    .into(),
            ))
            .await
            .expect("started");
        let _ = socket.next().await.expect("首帧").expect("完整首帧");
        first_tx.send(()).expect("首帧就绪");
        let mut fresh_tx = Some(fresh_tx);
        while let Some(Ok(message)) = socket.next().await {
            let value: Value =
                serde_json::from_str(message.to_text().expect("文本")).expect("JSON");
            if value["type"] == "session.close" {
                break;
            }
            if value["type"] == "session.input_audio.append" {
                let bytes = decode_pcm(&value);
                if bytes.iter().all(|b| *b == 0x44) {
                    if let Some(tx) = fresh_tx.take() {
                        let _ = tx.send(());
                    }
                }
            }
        }
        socket
            .send(Message::Text(
                json!({"type":"session.closed","reason":"close_requested","session":{"id":"uplink-drop","model":"gpt-live-1"},"usage":{"seconds":1.2}})
                    .to_string()
                    .into(),
            ))
            .await
            .expect("closed");
    });

    let connection = live_voice::connect_loopback(
        address,
        live_voice::LiveConfig::default(),
        "fixture",
        CancellationToken::new(),
    )
    .await
    .expect("连接");
    let transport = connection.control();
    let (bus, _wake) = VoiceWindowInsetEventBus::new();
    let playback = start_playback_with(
        move || Box::new(DummySink(Arc::new(AtomicBool::new(false)))),
        bus.sink(TtsPlaybackSource::GptLive),
    );
    let (input, captured) = async_channel::bounded(16);
    let (commands, controls) = async_channel::bounded(8);
    let (events, visible) = async_channel::bounded(32);
    let (capture_mode, _mode) = tokio::sync::watch::channel(CaptureMode {
        generation: 0,
        muted: false,
    });
    let cancellation = CancellationToken::new();
    let worker = run_audio_loop(
        connection,
        CaptureInput {
            captured,
            capture_mode,
            vad: None,
        },
        playback,
        controls,
        async_channel::bounded(1).1,
        events,
        cancellation.clone(),
    );
    tokio::pin!(worker);
    tokio::select! {
        _ = &mut worker => panic!("首帧前通话不应退出"),
        result = first_rx => result.expect("首帧就绪"),
    }

    tokio::time::pause();
    for idx in 0..13_u8 {
        let marker = if idx == 12 { 0x44 } else { 0x11 };
        input
            .send(CaptureEvent::Pcm {
                generation: 0,
                chunk: PcmAudioChunk::new(PcmFormat::Pcm16, 16_000, 1, vec![marker; 3200])
                    .expect("100ms PCM"),
            })
            .await
            .expect("送入采集块");
        assert!(
            futures::poll!(&mut worker).is_pending(),
            "第 {idx} 块入队触发满预算背压时不得结束通话"
        );
    }
    assert_eq!(
        transport.queued_audio_bytes(),
        32_000,
        "测试必须确实把上行1秒传输预算填满，才能验证溢出降级"
    );
    // 满预算下推进多个20ms tick，确认drain_microphone与send_silence都不会杀通话。
    for _ in 0..3 {
        tokio::time::advance(std::time::Duration::from_millis(20)).await;
        assert!(
            futures::poll!(&mut worker).is_pending(),
            "满预算下继续tick不得返回Capacity结束通话"
        );
        assert!(
            !commands.is_closed(),
            "满预算期间控制通道必须保持打开，证明音频循环未因Capacity提前收尾"
        );
    }

    tokio::time::resume();
    commands
        .send(CallCommand::SetInputEnabled {
            enabled: false,
            revision: 1,
        })
        .await
        .expect("松键");
    input
        .send(CaptureEvent::Stopped { generation: 0 })
        .await
        .expect("采集停止");

    let mut got_fresh = false;
    let mut got_released = false;
    tokio::time::timeout(std::time::Duration::from_secs(4), async {
        tokio::pin!(fresh_rx);
        while !(got_fresh && got_released) {
            tokio::select! {
                outcome = &mut worker => panic!("排空恢复前通话意外结束：{:?}", outcome.error),
                res = &mut fresh_rx, if !got_fresh => {
                    res.expect("应收到最新0x44语音");
                    got_fresh = true;
                }
                ev = visible.recv(), if !got_released => {
                    if matches!(ev.expect("事件通道存活"), CallEvent::InputReleased(1)) {
                        got_released = true;
                    }
                }
            }
        }
    })
    .await
    .expect("背压恢复后必须上传最新语音并放行松键栅栏");

    cancellation.cancel();
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(3), worker)
        .await
        .expect("关闭有界");
    assert!(
        outcome.error.is_none(),
        "上行短暂溢出降级后通话应保持无错关闭：{:?}",
        outcome.error
    );
    assert!(outcome.usage.finalized, "最终用量应确认");
    server.await.expect("服务端结束");
}
