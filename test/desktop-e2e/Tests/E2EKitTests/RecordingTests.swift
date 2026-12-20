import AVFoundation
import XCTest
@testable import E2EKit

final class RecordingTests: XCTestCase {
    /// 编码器忙时可以跳过普通采样，检查点必须写入或报错。恢复后两种帧都允许写入。
    @MainActor
    func testBusyEncoderCannotDropCheckpointSilently() throws {
        XCTAssertFalse(try WindowRecording.canAppend(ready: false, checkpoint: false), "普通帧可以跳过")
        XCTAssertThrowsError(try WindowRecording.canAppend(ready: false, checkpoint: true), "检查点不能静默丢失") {
            XCTAssertEqual(($0 as? E2EError)?.layer, "driver", "编码器忙属于驱动故障")
        }
        XCTAssertTrue(try WindowRecording.canAppend(ready: true, checkpoint: false), "普通帧可以写入")
        XCTAssertTrue(try WindowRecording.canAppend(ready: true, checkpoint: true), "检查点可以写入")
    }

    /// 模拟只由采样器发现被测进程已退出。没有可用 App 时 capturePixels 会抛产品错误，
    /// 导出即使无帧也应保留它，不能用编码器环境故障覆盖。
    @MainActor
    func testCaptureKeepsProductFailure() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let session = Session(scenario: "exited", appPath: "unused", artifactRoot: root.path)
        try session.begin()
        try session.enableRecording()
        session.recording?.resume(in: session)
        try await Task.sleep(for: .milliseconds(50))
        do {
            try await session.finishRecording()
            XCTFail("采样器发现进程已退出不能报告成功")
        } catch let error as E2EError {
            XCTAssertEqual(error.kind, .product, "进程退出须保留产品错误分类")
            XCTAssertTrue(error.message.contains("进程已退出"), "诊断须保留退出原因")
        }
        XCTAssertTrue(session.driverEvents.isEmpty, "不能发布录像成功事件")
    }

    /// 两个测试帧分属两段。模拟暂停后才到达的截图回执；它不能重新开采样任务
    /// （此处没有 App）。解码 MP4 并核对 0.1 秒接点和 0.2 秒片尾。
    @MainActor
    func testPausedCaptureCannotRestartSamplerAndMovieDecodes() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let session = Session(scenario: "sample", appPath: "unused", artifactRoot: root.path)
        try session.begin()
        try session.enableRecording()
        let directory = try XCTUnwrap(session.output)
        let recorder = try XCTUnwrap(session.recording)
        let context = try XCTUnwrap(CGContext(data: nil, width: 80, height: 40, bitsPerComponent: 8,
            bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.noneSkipLast.rawValue))
        let frame = Frame(windowID: 1, windowFrame: CGRect(x: 0, y: 0, width: 40, height: 20),
                          image: try XCTUnwrap(context.makeImage()), pngData: Data(), texts: [])
        recorder.beginStep("第一步")
        try recorder.append(frame)
        recorder.pause()
        recorder.accepted(["op": "capture"], in: session)
        try await Task.sleep(for: .milliseconds(50))
        session.videoCaption("Second")
        try recorder.append(frame)
        try await session.finishRecording()
        let asset = AVURLAsset(url: directory.appendingPathComponent("recording.mp4"))
        let duration = try await asset.load(.duration)
        XCTAssertEqual(duration.seconds, 0.3, accuracy: 0.01, "暂停期间不应多录")
        let (image, _) = try await AVAssetImageGenerator(asset: asset).image(at: .zero)
        XCTAssertEqual(image.width, 2040, "编码宽度稳定")
        XCTAssertEqual(image.height, 1360, "含底部 100 像素字幕")
        let data = try Data(contentsOf: directory.appendingPathComponent("recording.json"))
        let stats = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(stats["droppedFrames"] as? Int, 0, "两帧均成功编码，没有跳帧")
        XCTAssertEqual(try XCTUnwrap(stats["seconds"] as? Double), duration.seconds, accuracy: 0.001, "时长与成片一致")
        let chapters = try XCTUnwrap(stats["chapters"] as? [[String: Any]])
        XCTAssertEqual(chapters.compactMap { $0["caption"] as? String }, ["第一步", "Second"], "保留两段字幕")
        XCTAssertEqual(chapters.compactMap { $0["seconds"] as? Double }, [0, 0.1], "章节使用剪辑后的时间")
    }

    /// 模型等待和重启分两次剪掉。首段 0.5 秒，两个接点各留 0.1 秒，
    /// 中间一段 0.2 秒，故最后一帧位于 0.9 秒，原始时钟停滞时仍保持递增。
    func testCutsOnlyExplicitPauses() {
        var clock = RecordingClock()
        XCTAssertEqual(clock.sample(at: 10), 0, "第一帧从零开始")
        XCTAssertEqual(clock.sample(at: 10.5), 0.5, accuracy: 0.001, "正常间隔不变")
        clock.cut()
        XCTAssertEqual(clock.sample(at: 68), 0.6, accuracy: 0.001, "跳过模型等待")
        XCTAssertEqual(clock.sample(at: 68.2), 0.8, accuracy: 0.001, "保留真实间隔")
        clock.cut()
        XCTAssertEqual(clock.sample(at: 82), 0.9, accuracy: 0.001, "跳过重启")
        XCTAssertGreaterThan(clock.sample(at: 82), 0.9, "同一时刻的取样时间必须递增")
    }

    /// 400×400 的窄窗在 1200×800 画面中左右各留 200，字幕区另占底部 80。
    /// 左上起算的点 (50, 100) 放大两倍并翻转 Y，应位于 (300, 680)。
    func testPointerFollowsAspectFitAndExcludesCaption() {
        let box = RecordingLayout(window: CGSize(width: 400, height: 400),
                                  canvas: CGSize(width: 1200, height: 800), footer: 80)
        XCTAssertEqual(box.picture, CGRect(x: 200, y: 80, width: 800, height: 800), "窄窗居中，字幕不盖画面")
        XCTAssertEqual(box.point(CGPoint(x: 50, y: 100)), CGPoint(x: 300, y: 680), "按窗口点换算")
        XCTAssertNil(box.point(CGPoint(x: 400, y: 1)), "窗口外不画标记")
    }

    /// 默认关闭录像。显式开启后未捕获到任何窗口帧，导出必须报驱动错误，不能生成通过证据。
    @MainActor
    func testOptInCannotReportEmptyMovie() async throws {
        let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
        defer { try? FileManager.default.removeItem(at: root) }
        let session = Session(scenario: "empty", appPath: "unused", artifactRoot: root.path)
        try session.begin()
        try await session.finishRecording()
        XCTAssertNil(session.recording, "未指定录制不启动采样")
        try session.enableRecording()
        do {
            try await session.finishRecording()
            XCTFail("没有采样不能宣称录像成功")
        } catch let error as E2EError {
            XCTAssertEqual(error.layer, "driver", "无帧属于驱动失败")
        }
        XCTAssertNil(session.recording, "失败后也要释放记录器")
        try await session.finishRecording()
    }
}
