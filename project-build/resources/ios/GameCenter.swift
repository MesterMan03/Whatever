// Appended only to exports that enable Game Center.
@preconcurrency import GameKit

@MainActor
private final class GameCenterHost {
    static let shared = GameCenterHost()
    private weak var window: UIWindow?
    private var started = false
    private var generation = 0
    private var playerID: String?
    private var pendingLogin: UIViewController?
    private var identifier = [UInt8](repeating: 0, count: 128)

    func frame(in window: UIWindow) {
        if self.window !== window {
            self.window = window
            GKAccessPoint.shared.parentWindow = window
        }
        if !started {
            started = true
            GKLocalPlayer.local.authenticateHandler = { controller, error in
                DispatchQueue.main.async {
                    GameCenterHost.shared.authenticationChanged(controller, error)
                }
            }
        }
        if let login = pendingLogin, let root = window.rootViewController,
           root.presentedViewController == nil, root.viewIfLoaded?.window != nil {
            pendingLogin = nil
            root.present(login, animated: true)
        }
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

    private func authenticationChanged(_ controller: UIViewController?, _ error: Error?) {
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
