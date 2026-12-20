// Appended only to exports that enable Game Center.
@preconcurrency import GameKit

#if os(macOS)
import AppKit
private typealias GameWindow = NSWindow
private typealias LoginController = NSViewController

// The macOS player is prebuilt. Its signed companion receives the same
// four callbacks as the iOS bridging header without linking to a Rust ABI.
public typealias GCFlag = @convention(c) @Sendable (Bool) -> Void
public typealias GCResult = @convention(c) @Sendable (UnsafePointer<CChar>, Bool, Bool) -> Void
public typealias GCNext = @convention(c) @Sendable (UnsafeMutablePointer<UInt8>?, Int, UnsafeMutablePointer<Int32>) -> UInt8

@_cdecl("whatever_gc_start")
public func startGameCenter(_ auth: @escaping GCFlag, _ loaded: @escaping GCFlag,
                     _ result: @escaping GCResult, _ next: @escaping GCNext) {
    Task { @MainActor in
        let host = GameCenterHost(auth, loaded, result, next)
        // The simulation can start before winit creates the game window.
        let timer = Timer(timeInterval: 1.0 / 30, repeats: true) { _ in
            MainActor.assumeIsolated {
                if let window = NSApp.mainWindow { host.frame(in: window) }
            }
        }
        RunLoop.main.add(timer, forMode: .common)
    }
}
#else
private typealias GameWindow = UIWindow
private typealias LoginController = UIViewController
#endif

@MainActor
private final class GameCenterHost {
    #if os(macOS)
    private let whatever_gc_auth: GCFlag
    private let whatever_gc_loaded: GCFlag
    private let whatever_gc_result: GCResult
    private let whatever_gc_next: GCNext
    private weak var loginSheet: NSWindow?

    init(_ auth: @escaping GCFlag, _ loaded: @escaping GCFlag,
         _ result: @escaping GCResult, _ next: @escaping GCNext) {
        whatever_gc_auth = auth
        whatever_gc_loaded = loaded
        whatever_gc_result = result
        whatever_gc_next = next
    }
    #else
    static let shared = GameCenterHost()
    #endif
    private weak var window: GameWindow?
    private var started = false
    private var generation = 0
    private var playerID: String?
    private var pendingLogin: LoginController?
    private var identifier = [UInt8](repeating: 0, count: 128)

    func frame(in window: GameWindow) {
        if self.window !== window {
            self.window = window
            GKAccessPoint.shared.parentWindow = window
        }
        if !started {
            started = true
            GKLocalPlayer.local.authenticateHandler = { [weak self] controller, error in
                DispatchQueue.main.async {
                    self?.authenticationChanged(controller, error)
                }
            }
        }
        #if os(macOS)
        if let login = pendingLogin, window.attachedSheet == nil {
            pendingLogin = nil
            let sheet = NSWindow(contentViewController: login)
            loginSheet = sheet
            window.beginSheet(sheet)
        }
        #else
        if let login = pendingLogin, let root = window.rootViewController,
           root.presentedViewController == nil, root.viewIfLoaded?.window != nil {
            pendingLogin = nil
            root.present(login, animated: true)
        }
        #endif
        guard let playerID else { return }
        guard GKLocalPlayer.local.isAuthenticated, playerID == GKLocalPlayer.local.gamePlayerID else {
            reset()
            return
        }
        var score: Int32 = 0
        // Bound time spent draining the simulation queue per display frame.
        for _ in 0..<8 {
            let op = identifier.withUnsafeMutableBufferPointer {
                whatever_gc_next($0.baseAddress, $0.count, &score)
            }
            if op == 0 { break }
            let id = String(decoding: identifier.prefix { $0 != 0 }, as: UTF8.self)
            switch op {
            case 1, 2:
                let points = Int(score)
                let epoch = generation
                Task { await self.report(id, score: points, board: op == 2, epoch: epoch) }
            case 3: GKAccessPoint.shared.trigger(state: .achievements) {}
            case 4: GKAccessPoint.shared.trigger {}
            case 5: GKAccessPoint.shared.isActive = score != 0
            default: return
            }
        }
    }

    private func reset() {
        generation += 1
        playerID = nil
        GKAccessPoint.shared.isActive = false
        whatever_gc_auth(false)
    }

    private func authenticationChanged(_ controller: LoginController?, _ error: Error?) {
        #if os(macOS)
        if let sheet = loginSheet { sheet.sheetParent?.endSheet(sheet) }
        loginSheet = nil
        #endif
        pendingLogin = controller
        let player = GKLocalPlayer.local
        guard controller == nil, player.isAuthenticated else {
            reset()
            if let error { NSLog("Game Center sign-in: %@", error.localizedDescription) }
            return
        }
        guard playerID != player.gamePlayerID else { return }
        generation += 1
        playerID = player.gamePlayerID
        whatever_gc_auth(true)
        let epoch = generation
        Task {
            do {
                let items = try await GKAchievement.loadAchievements()
                guard current(epoch) else { return }
                for item in items where item.isCompleted {
                    whatever_gc_result(item.identifier, false, true)
                }
                whatever_gc_loaded(true)
            } catch {
                guard current(epoch) else { return }
                whatever_gc_loaded(false)
                NSLog("Game Center achievements: %@", error.localizedDescription)
            }
        }
    }

    private func current(_ epoch: Int) -> Bool {
        epoch == generation && GKLocalPlayer.local.isAuthenticated &&
            playerID == GKLocalPlayer.local.gamePlayerID
    }

    private func report(_ id: String, score: Int, board: Bool, epoch: Int) async {
        guard current(epoch) else { return }
        do {
            if board {
                try await GKLeaderboard.submitScore(score, context: 0, player: GKLocalPlayer.local,
                                                    leaderboardIDs: [id])
            } else {
                let item = GKAchievement(identifier: id)
                item.percentComplete = 100
                item.showsCompletionBanner = true
                try await GKAchievement.report([item])
            }
            if current(epoch) { whatever_gc_result(id, board, true) }
        } catch {
            guard current(epoch) else { return }
            whatever_gc_result(id, board, false)
            NSLog("Game Center report %@: %@", id, error.localizedDescription)
        }
    }
}
