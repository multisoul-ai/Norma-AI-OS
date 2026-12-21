import AVFoundation
import CoreGraphics
import Foundation

/// 只采集本次控制通道绑定的窗口。旧场景保留无标注的原始录像，--record 生成带字幕的版本。
@MainActor
public final class WindowRecording {
    private let writer: AVAssetWriter
    private let input: AVAssetWriterInput
    private let adaptor: AVAssetWriterInputPixelBufferAdaptor
    private let width: Int
    private let height: Int
    private let footer: Int
    private let url: URL
    private var loop: Task<Void, Never>?
    var startOnNextCommand = false
    private var error: Error?
    private var frames = 0
    private var droppedFrames = 0
    private var clock = RecordingClock()
    private var pointer: CGPoint?
    private var pressedAt = -Double.infinity
    private var chapters: [[String: Any]] = []
    private var section = 0
    private var caption = ""

    public convenience init(session: Session, first: Frame, url: URL) throws {
        try self.init(url: url, first: first)
        try append(first)
        resume(in: session)
    }

    init(url: URL, first: Frame? = nil) throws {
        self.url = url
        footer = first == nil ? 100 : 0
        width = (first?.image.width ?? 2040) / 2 * 2
        height = (first?.image.height ?? 1260) / 2 * 2 + footer
        writer = try AVAssetWriter(outputURL: url, fileType: .mp4)
        input = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: width, AVVideoHeightKey: height,
            AVVideoCompressionPropertiesKey: [AVVideoAverageBitRateKey: footer == 0 ? 3_000_000 : 6_000_000,
                                              AVVideoMaxKeyFrameIntervalKey: 20]
        ])
        input.expectsMediaDataInRealTime = true
        adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: input, sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32ARGB,
            kCVPixelBufferWidthKey as String: width, kCVPixelBufferHeightKey as String: height,
            kCVPixelBufferCGImageCompatibilityKey as String: true,
            kCVPixelBufferCGBitmapContextCompatibilityKey as String: true
        ])
        guard writer.canAdd(input) else { throw E2EError.driver("录像编码器不支持当前尺寸") }
        writer.add(input)
        guard writer.startWriting() else { throw writer.error ?? E2EError.driver("录像编码器无法启动") }
        writer.startSession(atSourceTime: .zero)
    }

    func beginStep(_ title: String) {
        section += 1
        caption = title
    }

    func setCaption(_ text: String) {
        caption = text
    }

    func accepted(_ command: [String: Any], in session: Session) {
        guard !Task.isCancelled else { return }
        switch command["op"] as? String {
        case "mouse", "ns_mouse", "scroll":
            if let x = command["x"] as? Double, let y = command["y"] as? Double {
                pointer = CGPoint(x: x, y: y)
                if command["phase"] as? String == "down" { pressedAt = ProcessInfo.processInfo.systemUptime }
            }
        case "resize", "select_window": pointer = nil
        default: break
        }
        if startOnNextCommand { resume(in: session) }
    }

    func resume(in session: Session) {
        startOnNextCommand = false
        guard loop == nil, error == nil else { return }
        loop = Task { [weak self, weak session] in
            while !Task.isCancelled {
                do {
                    guard let self, let session else { return }
                    let start = ProcessInfo.processInfo.systemUptime
                    let frame = try await session.capturePixels()
                    try Task.checkCancellation()
                    try self.append(frame)
                    let elapsed = ProcessInfo.processInfo.systemUptime - start
                    let period = self.footer == 0 ? 0.25 : 0.1
                    try await Task.sleep(for: .seconds(max(0.02, period - elapsed)))
                } catch {
                    if !Task.isCancelled { self?.error = error }
                    return
                }
            }
        }
    }

    func pause(on latest: Frame? = nil) {
        // 采样自身也经控制通道，迟到的回执不能在看图期间重启采样。
        startOnNextCommand = false
        loop?.cancel()
        loop = nil
        if let latest, error == nil {
            do { try append(latest, checkpoint: true) } catch { self.error = error }
        }
        pointer = nil
        pressedAt = -Double.infinity
        clock.cut()
    }

    public func finish() async throws {
        let pending = loop
        pause()
        await pending?.value
        guard writer.status == .writing else {
            if writer.status == .completed { return }
            throw error ?? writer.error ?? E2EError.driver("录像写入失败")
        }
        guard frames > 1 else {
            writer.cancelWriting()
            throw error ?? E2EError.driver("录像没有有效连续帧")
        }
        writer.endSession(atSourceTime: CMTime(seconds: clock.seconds + 0.2, preferredTimescale: 600))
        input.markAsFinished()
        await writer.finishWriting()
        guard writer.status == .completed else { throw writer.error ?? E2EError.driver("录像写入失败") }
        let duration = try await AVURLAsset(url: url).load(.duration)
        let stats: [String: Any] = ["frames": frames, "droppedFrames": droppedFrames, "seconds": duration.seconds,
            "longestCaptureGapSeconds": clock.longestGap, "source": "continuous-live-window",
            "requestedFPS": footer == 0 ? 4 : 10, "chapters": chapters]
        try JSONSerialization.data(withJSONObject: stats, options: [.prettyPrinted, .sortedKeys])
            .write(to: url.deletingPathExtension().appendingPathExtension("json"), options: .atomic)
        if let error { throw error }
        print("验收录像 \(url.path)，共 \(frames) 帧")
    }

    static func canAppend(ready: Bool, checkpoint: Bool) throws -> Bool {
        if !ready && checkpoint { throw E2EError.driver("编码器繁忙，未能写入视觉检查帧") }
        return ready
    }

    func append(_ frame: Frame, checkpoint: Bool = false) throws {
        guard writer.status == .writing else { throw writer.error ?? E2EError.driver("录像编码器已停止") }
        guard try Self.canAppend(ready: input.isReadyForMoreMediaData, checkpoint: checkpoint) else {
            droppedFrames += 1
            return
        }
        guard let pool = adaptor.pixelBufferPool else { throw E2EError.driver("录像像素池不可用") }
        var buffer: CVPixelBuffer?
        guard CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer) == kCVReturnSuccess, let buffer else {
            throw E2EError.driver("无法分配录像帧")
        }
        let now = ProcessInfo.processInfo.systemUptime
        let seconds = clock.sample(at: now)
        try draw(frame, into: buffer, now: now)
        guard adaptor.append(buffer, withPresentationTime: CMTime(seconds: seconds, preferredTimescale: 600)) else {
            throw writer.error ?? E2EError.driver("无法写入录像帧")
        }
        if footer > 0, chapters.last?["caption"] as? String != caption || chapters.last?["step"] as? Int != section {
            chapters.append(["step": section, "caption": caption, "seconds": seconds])
        }
        frames += 1
    }

    private func draw(_ frame: Frame, into buffer: CVPixelBuffer, now: Double) throws {
        guard CVPixelBufferLockBaseAddress(buffer, []) == kCVReturnSuccess else {
            throw E2EError.driver("无法锁定录像帧")
        }
        defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
        guard let context = CGContext(data: CVPixelBufferGetBaseAddress(buffer), width: width, height: height,
            bitsPerComponent: 8, bytesPerRow: CVPixelBufferGetBytesPerRow(buffer), space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: CGImageAlphaInfo.noneSkipFirst.rawValue) else { throw E2EError.driver("无法创建录像绘制上下文") }
        context.setFillColor(footer == 0 ? CGColor(gray: 0, alpha: 1) : CGColor(srgbRed: 0.06, green: 0.09, blue: 0.14, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: width, height: height))
        let layout = RecordingLayout(window: frame.windowFrame.size,
                                     canvas: CGSize(width: width, height: height - footer), footer: CGFloat(footer))
        context.draw(frame.image, in: layout.picture)
        if footer > 0 {
            layout.annotate(context, section: section, caption: caption, pointer: pointer, pressAge: now - pressedAt)
        }
    }
}

extension Session {
    public func enableRecording() throws {
        guard let output, recording == nil else { throw E2EError.driver("请在场景开始后只启用一次录像") }
        do {
            recording = try WindowRecording(url: output.appendingPathComponent("recording.mp4"))
            recording?.setCaption(scenario)
        } catch { throw E2EError.driver("录像启动失败：\(error)") }
    }

    /// 可选的分镜说明，只使用场景作者提供的公开文案。
    public func videoCaption(_ text: String) {
        recording?.setCaption(text)
    }

    public func finishRecording() async throws {
        guard let recording else { return }
        self.recording = nil
        do {
            try await recording.finish()
            recordDriverEvent("video", "saved", "recording.mp4 recording.json")
        } catch let error as E2EError {
            throw error
        } catch { throw E2EError.driver("录像导出失败：\(error)") }
    }
}
