import CoreGraphics
import Foundation

public struct NormalizedPoint: Sendable, Equatable {
    public let x: UInt16
    public let y: UInt16

    public init(x: UInt16, y: UInt16) {
        self.x = x
        self.y = y
    }
}

public struct DisplayProfile: Sendable, Equatable, Identifiable, Hashable {
    public let id: String
    public let title: String
    public let subtitle: String
    public let width: UInt16
    public let height: UInt16
    public let fps: UInt8

    public init(id: String, title: String, subtitle: String, width: UInt16, height: UInt16, fps: UInt8 = 60) {
        self.id = id
        self.title = title
        self.subtitle = subtitle
        self.width = width
        self.height = height
        self.fps = fps
    }

    public var resolutionText: String {
        "\(width)×\(height) @ \(fps)Hz"
    }

    public func localizedTitle(for language: AppLanguage) -> String {
        switch (id, language) {
        case ("ipad-air-11-native", .english):
            return "Native (2360×1640)"
        case ("ipad-air-11-native", .japanese):
            return "ネイティブ (2360×1640)"
        case ("ipad-air-11-balanced", .english):
            return "Balanced (1770×1230)"
        case ("ipad-air-11-balanced", .japanese):
            return "バランス (1770×1230)"
        case ("ipad-air-11-crisp2x", .english):
            return "Crisp 2x (1180×820)"
        case ("ipad-air-11-crisp2x", .japanese):
            return "くっきり 2x (1180×820)"
        default:
            return title
        }
    }

    public func localizedSubtitle(for language: AppLanguage) -> String {
        switch (id, language) {
        case ("ipad-air-11-native", .english):
            return "Liquid Retina 264ppi • Sharpest"
        case ("ipad-air-11-native", .japanese):
            return "Liquid Retina 264ppi・最も精細"
        case ("ipad-air-11-balanced", .english):
            return "1.5x • Balanced bandwidth & text size"
        case ("ipad-air-11-balanced", .japanese):
            return "1.5x・帯域と文字サイズの均衡"
        case ("ipad-air-11-crisp2x", .english):
            return "1x integer scale • Lowest bandwidth"
        case ("ipad-air-11-crisp2x", .japanese):
            return "論理 1x 整数スケール・低帯域/最軽量"
        default:
            return subtitle
        }
    }

    /// Presets optimized for iPad Air 11-inch (M4) Liquid Retina (2360×1640, 264 ppi, 60Hz).
    public static let native = DisplayProfile(
        id: "ipad-air-11-native",
        title: "ネイティブ (2360×1640)",
        subtitle: "Liquid Retina 264ppi・最も精細",
        width: 2360,
        height: 1640,
        fps: 60
    )

    public static let balanced = DisplayProfile(
        id: "ipad-air-11-balanced",
        title: "バランス (1770×1230)",
        subtitle: "1.5x・帯域と文字サイズの均衡",
        width: 1770,
        height: 1230,
        fps: 60
    )

    public static let crisp2x = DisplayProfile(
        id: "ipad-air-11-crisp2x",
        title: "くっきり 2x (1180×820)",
        subtitle: "論理 1x 整数スケール・低帯域/最軽量",
        width: 1180,
        height: 820,
        fps: 60
    )

    public static let presets: [DisplayProfile] = [.native, .balanced, .crisp2x]

    /// Computes the aspect-fit display rect of `videoSize` centered inside `viewSize`.
    public static func aspectFitRect(viewSize: CGSize, videoSize: CGSize) -> CGRect {
        guard viewSize.width > 0, viewSize.height > 0, videoSize.width > 0, videoSize.height > 0 else {
            return .zero
        }
        let viewAspect = viewSize.width / viewSize.height
        let videoAspect = videoSize.width / videoSize.height

        if videoAspect > viewAspect {
            let w = viewSize.width
            let h = w / videoAspect
            return CGRect(x: 0, y: (viewSize.height - h) * 0.5, width: w, height: h)
        } else {
            let h = viewSize.height
            let w = h * videoAspect
            return CGRect(x: (viewSize.width - w) * 0.5, y: 0, width: w, height: h)
        }
    }

    /// Maps a UI touch point inside an aspect-fit video view to normalized `(0...65535, 0...65535)`.
    /// Returns `nil` when the point falls outside the active video area (letterbox bars).
    public static func mapTouchPoint(point: CGPoint, viewSize: CGSize, videoSize: CGSize) -> NormalizedPoint? {
        let rect = aspectFitRect(viewSize: viewSize, videoSize: videoSize)
        guard rect.width > 0, rect.height > 0, rect.contains(point) else {
            return nil
        }
        let nx = ((point.x - rect.minX) / rect.width).clamped(to: 0.0...1.0)
        let ny = ((point.y - rect.minY) / rect.height).clamped(to: 0.0...1.0)
        return NormalizedPoint(
            x: UInt16((nx * 65535.0).rounded()),
            y: UInt16((ny * 65535.0).rounded())
        )
    }
}

private extension Comparable {
    func clamped(to range: ClosedRange<Self>) -> Self {
        min(max(self, range.lowerBound), range.upperBound)
    }
}
