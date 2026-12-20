import AppKit
import CoreText

struct RecordingClock {
    private var previous: Double?
    private var hasSample = false
    private(set) var seconds = 0.0
    private(set) var longestGap = 0.0

    mutating func cut() {
        previous = nil
    }

    mutating func sample(at now: Double) -> Double {
        // 两个片段相接时只保留一帧。600 是写入 H.264 时使用的时间刻度。
        if let previous {
            let gap = max(1.0 / 600, now - previous)
            longestGap = max(longestGap, gap)
            seconds += gap
        } else if hasSample {
            seconds += 0.1
        }
        hasSample = true
        previous = now
        return seconds
    }
}

struct RecordingLayout {
    let picture: CGRect
    private let window: CGSize

    init(window: CGSize, canvas: CGSize, footer: CGFloat) {
        self.window = window
        let scale = min(canvas.width / window.width, canvas.height / window.height)
        let size = CGSize(width: window.width * scale, height: window.height * scale)
        picture = CGRect(x: (canvas.width - size.width) / 2, y: footer + (canvas.height - size.height) / 2,
                         width: size.width, height: size.height)
    }

    func point(_ location: CGPoint) -> CGPoint? {
        guard CGRect(origin: .zero, size: window).contains(location) else { return nil }
        return CGPoint(x: picture.minX + location.x * picture.width / window.width,
                       y: picture.maxY - location.y * picture.height / window.height)
    }

    func annotate(_ context: CGContext, section: Int, caption: String, pointer: CGPoint?, pressAge: Double) {
        let accent = CGColor(srgbRed: 0.45, green: 0.92, blue: 0.84, alpha: 1)
        func text(_ string: String, x: CGFloat, size: CGFloat, color: CGColor, width: CGFloat) {
            let style: [NSAttributedString.Key: Any] = [
                .font: NSFont.systemFont(ofSize: size, weight: .semibold),
                .foregroundColor: NSColor(cgColor: color) ?? .white,
            ]
            let line = CTLineCreateWithAttributedString(NSAttributedString(string: string, attributes: style))
            let token = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: style))
            context.textPosition = CGPoint(x: x, y: 50 - size * 0.36)
            CTLineDraw(CTLineCreateTruncatedLine(line, width, .end, token) ?? line, context)
        }
        context.setFillColor(accent)
        context.fill(CGRect(x: 0, y: 97, width: context.width, height: 3))
        text(section == 0 ? "NORMA" : String(format: "STEP  %02d", section),
             x: 36, size: 28, color: accent, width: 164)
        text(caption, x: 220, size: 32, color: CGColor(gray: 0.97, alpha: 1), width: CGFloat(context.width - 256))

        guard let pointer, let p = point(pointer) else { return }
        context.clip(to: picture)
        func ring(_ radius: CGFloat) -> CGRect {
            CGRect(x: p.x - radius, y: p.y - radius, width: radius * 2, height: radius * 2)
        }
        if pressAge >= 0, pressAge < 0.5 {
            context.setStrokeColor(accent.copy(alpha: 1 - pressAge * 2) ?? accent)
            context.setLineWidth(5)
            context.strokeEllipse(in: ring(16 + pressAge * 70))
        }
        context.setStrokeColor(accent)
        context.setLineWidth(2.5)
        context.strokeEllipse(in: ring(20))
        context.setFillColor(accent)
        context.fillEllipse(in: ring(6))
        context.setStrokeColor(CGColor(gray: 0, alpha: 0.8))
        context.strokeEllipse(in: ring(6))
    }
}
