import UIKit
import QuartzCore

@main
final class GameApp: UIResponder, UIApplicationDelegate {}

@objc(GameSceneDelegate)
final class GameSceneDelegate: UIResponder, UIWindowSceneDelegate {
    var window: UIWindow?
    private var game: GameView? { window?.rootViewController?.view as? GameView }

    func scene(_ scene: UIScene, willConnectTo session: UISceneSession,
               options connectionOptions: UIScene.ConnectionOptions) {
        guard let scene = scene as? UIWindowScene else { return }
        let window = UIWindow(windowScene: scene)
        window.rootViewController = GameController()
        self.window = window
        window.makeKeyAndVisible()
    }

    func sceneDidBecomeActive(_ scene: UIScene) { game?.resume() }
    func sceneWillResignActive(_ scene: UIScene) { game?.pause() }
    func sceneDidDisconnect(_ scene: UIScene) {
        game?.detach()
        window = nil
    }
}

final class GameController: UIViewController {
    override func loadView() { view = GameView(frame: .zero) }
    override var prefersStatusBarHidden: Bool { true }
    override var prefersHomeIndicatorAutoHidden: Bool { true }
    override var supportedInterfaceOrientations: UIInterfaceOrientationMask { .landscape }
}

final class GameView: UIView {
    override class var layerClass: AnyClass { CAMetalLayer.self }

    private var link: CADisplayLink?
    private var attached = false
    private var nextID: UInt32 = 0
    private var contacts: [ObjectIdentifier: UInt32] = [:]
    private var lastBounds = CGSize.zero
    private var lastInsets = UIEdgeInsets.zero
    private var lastScale: CGFloat = 0

    func resume() {
        guard link == nil else { return }
        GameAudio.shared.resume()
        isMultipleTouchEnabled = true
        let display = CADisplayLink(target: self, selector: #selector(frameDue))
        display.preferredFrameRateRange = CAFrameRateRange(minimum: 30, maximum: 60, preferred: 60)
        display.add(to: .main, forMode: .common)
        link = display
        if attached { whatever_ios_active(true) }
    }

    func pause() {
        link?.invalidate()
        link = nil
        contacts.removeAll()
        if attached { whatever_ios_active(false) }
        GameAudio.shared.pause()
    }

    func detach() {
        pause()
        if attached { whatever_ios_detach() }
        attached = false
    }

    // Sample geometry at a display boundary. A change to safe-area insets alone
    // must never resize the Metal surface or change the touch coordinate space.
    private func configure(_ scene: UIWindowScene) -> Bool {
        let size = bounds.size
        let edges = safeAreaInsets
        // Keep the full-screen composite and UI at up to two pixels per point.
        // The game can scale its 3D passes independently.
        let scale = min(2, traitCollection.displayScale)
        if attached && size == lastBounds && edges == lastInsets && scale == lastScale {
            return true
        }
        let width = UInt32(max(1, (size.width * scale).rounded()))
        let height = UInt32(max(1, (size.height * scale).rounded()))
        contentScaleFactor = scale
        if !attached {
            let root = Bundle.main.bundleURL.appending(path: "GameData").path
            let data = URL.applicationSupportDirectory.path
            let handle = Unmanaged.passUnretained(layer).toOpaque()
            guard whatever_ios_attach(root, data, handle, width, height) else { return false }
        }
        if size != lastBounds { contacts.removeAll() }
        let units = 720 / size.height
        whatever_ios_viewport(width, height, Float(scale), Float(scene.screen.maximumFramesPerSecond),
                              Float(edges.top * units), Float(edges.right * units),
                              Float(edges.bottom * units), Float(edges.left * units))
        lastBounds = size
        lastScale = scale
        lastInsets = edges
        if !attached {
            attached = true
            whatever_ios_active(true)
        }
        return true
    }

    @objc private func frameDue() {
        guard let scene = window?.windowScene, scene.activationState == .foregroundActive,
              bounds.width > 0, bounds.height > 0 else { return }
        if !configure(scene) || !whatever_ios_frame() { pause() }
        // @GAME_CENTER_FRAME@
    }

    private func send(_ touches: Set<UITouch>, phase: UInt8) {
        guard attached, link != nil, bounds.size == lastBounds, bounds.height > 0 else { return }
        let units = 720 / bounds.height
        for touch in touches {
            let key = ObjectIdentifier(touch)
            if phase == 0 {
                nextID &+= 1
                contacts[key] = nextID
            }
            guard let id = contacts[key] else { continue }
            let point = touch.location(in: self)
            let pressure = touch.maximumPossibleForce > 0 ? touch.force / touch.maximumPossibleForce : 1
            whatever_ios_touch(id, phase, Float(point.x * units), Float(point.y * units), Float(pressure))
            if phase >= 2 { contacts.removeValue(forKey: key) }
        }
    }

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) { send(touches, phase: 0) }
    override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) { send(touches, phase: 1) }
    override func touchesEnded(_ touches: Set<UITouch>, with event: UIEvent?) { send(touches, phase: 2) }
    override func touchesCancelled(_ touches: Set<UITouch>, with event: UIEvent?) { send(touches, phase: 3) }
}
