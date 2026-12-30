import MillerCore
import SwiftUI
import UIKit

/// Transparent overlay forwarding touch, Apple Pencil, 2-finger gestures, and trackpad hover to Windows.
struct TouchOverlayView: UIViewRepresentable {
    let videoSize: CGSize
    let onEvent: (InputEventPayload) -> Void

    func makeUIView(context: Context) -> TouchCaptureUIView {
        let view = TouchCaptureUIView()
        view.backgroundColor = .clear
        view.isMultipleTouchEnabled = true
        view.videoSize = videoSize
        view.onEvent = onEvent
        return view
    }

    func updateUIView(_ uiView: TouchCaptureUIView, context: Context) {
        uiView.videoSize = videoSize
        uiView.onEvent = onEvent
    }
}

final class TouchCaptureUIView: UIView {
    var videoSize: CGSize = CGSize(width: 2360, height: 1640)
    var onEvent: ((InputEventPayload) -> Void)?

    private var lastScrollTranslation: CGPoint = .zero
    private var primaryTouchActive = false

    override init(frame: CGRect) {
        super.init(frame: frame)
        setupRecognizers()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        setupRecognizers()
    }

    private func setupRecognizers() {
        // 2-finger tap -> right click
        let twoFingerTap = UITapGestureRecognizer(target: self, action: #selector(handleTwoFingerTap(_:)))
        twoFingerTap.numberOfTouchesRequired = 2
        twoFingerTap.cancelsTouchesInView = true
        addGestureRecognizer(twoFingerTap)

        // 2-finger drag -> scroll wheel
        let twoFingerPan = UIPanGestureRecognizer(target: self, action: #selector(handleTwoFingerPan(_:)))
        twoFingerPan.minimumNumberOfTouches = 2
        twoFingerPan.maximumNumberOfTouches = 2
        twoFingerPan.cancelsTouchesInView = true
        addGestureRecognizer(twoFingerPan)

        // Trackpad / mouse / Apple Pencil hover
        let hover = UIHoverGestureRecognizer(target: self, action: #selector(handleHover(_:)))
        addGestureRecognizer(hover)
    }

    private func normalized(_ point: CGPoint) -> NormalizedPoint? {
        DisplayProfile.mapTouchPoint(point: point, viewSize: bounds.size, videoSize: videoSize)
    }

    @objc private func handleTwoFingerTap(_ gr: UITapGestureRecognizer) {
        guard gr.state == .ended, let norm = normalized(gr.location(in: self)) else { return }
        onEvent?(InputEventPayload(kind: .down, x: norm.x, y: norm.y, arg1: 1, arg2: 0))
        onEvent?(InputEventPayload(kind: .up, x: norm.x, y: norm.y, arg1: 1, arg2: 0))
    }

    @objc private func handleTwoFingerPan(_ gr: UIPanGestureRecognizer) {
        guard let norm = normalized(gr.location(in: self)) else { return }
        switch gr.state {
        case .began:
            lastScrollTranslation = .zero
        case .changed:
            let translation = gr.translation(in: self)
            let dx = translation.x - lastScrollTranslation.x
            let dy = translation.y - lastScrollTranslation.y
            lastScrollTranslation = translation
            // Scale touch points to Windows WHEEL_DELTA (120 per notch)
            let wheelY = Int16(max(min((dy * 6.0).rounded(), Double(Int16.max)), Double(Int16.min)))
            let wheelX = Int16(max(min((-dx * 6.0).rounded(), Double(Int16.max)), Double(Int16.min)))
            if wheelX != 0 || wheelY != 0 {
                onEvent?(InputEventPayload(kind: .scroll, x: norm.x, y: norm.y, arg1: wheelX, arg2: wheelY))
            }
        case .ended, .cancelled, .failed:
            lastScrollTranslation = .zero
        default:
            break
        }
    }

    @objc private func handleHover(_ gr: UIHoverGestureRecognizer) {
        guard gr.state == .began || gr.state == .changed,
              let norm = normalized(gr.location(in: self))
        else { return }
        onEvent?(InputEventPayload(kind: .move, x: norm.x, y: norm.y))
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard let allTouches = event?.allTouches, allTouches.count == 1,
              let touch = touches.first,
              let norm = normalized(touch.location(in: self))
        else {
            primaryTouchActive = false
            return
        }
        primaryTouchActive = true
        onEvent?(InputEventPayload(kind: .down, x: norm.x, y: norm.y, arg1: 0, arg2: 0))
    }

    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard primaryTouchActive,
              let touch = touches.first,
              let norm = normalized(touch.location(in: self))
        else { return }
        onEvent?(InputEventPayload(kind: .move, x: norm.x, y: norm.y))
    }

    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard primaryTouchActive, let touch = touches.first else {
            primaryTouchActive = false
            return
        }
        primaryTouchActive = false
        if let norm = normalized(touch.location(in: self)) {
            onEvent?(InputEventPayload(kind: .up, x: norm.x, y: norm.y, arg1: 0, arg2: 0))
        } else {
            onEvent?(InputEventPayload(kind: .up, x: 0, y: 0, arg1: 0, arg2: 0))
        }
    }

    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) {
        guard primaryTouchActive else { return }
        primaryTouchActive = false
        onEvent?(InputEventPayload(kind: .up, x: 0, y: 0, arg1: 0, arg2: 0))
    }
}
