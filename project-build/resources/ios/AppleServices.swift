import AVFoundation
import AudioToolbox
import CryptoKit

@MainActor
private final class GameAudio: NSObject {
    static let shared = GameAudio()
    private let session = AVAudioSession.sharedInstance()
    private var foreground = false
    private var engine: AVAudioEngine?

    override init() {
        super.init()
        let center = NotificationCenter.default
        center.addObserver(self, selector: #selector(resumption(_:)),
                           name: AVAudioSession.resumptionRecommendationNotification, object: session)
        center.addObserver(self, selector: #selector(reset),
                           name: AVAudioSession.mediaServicesWereResetNotification, object: nil)
    }

    // Keep the game mixer (including active voices) independent of hardware
    // sample rate, route changes and media-server restarts.
    nonisolated private static func source(_ format: AVAudioFormat) -> AVAudioSourceNode {
        AVAudioSourceNode(format: format) { _, _, frames, list in
            let buffers = UnsafeMutableAudioBufferListPointer(list)
            guard buffers.count == 2, let left = buffers[0].mData, let right = buffers[1].mData
                else { return kAudio_ParamError }
            whatever_ios_mix(left.assumingMemoryBound(to: Float.self),
                             right.assumingMemoryBound(to: Float.self), Int(frames))
            return noErr
        }
    }

    func resume() {
        foreground = true
        do {
            try session.setCategory(.playback, mode: .default, options: [.mixWithOthers])
            try session.setActive(true)
            if engine == nil {
                guard let format = AVAudioFormat(standardFormatWithSampleRate: 48000, channels: 2)
                    else { return }
                let output = AVAudioEngine()
                let node = Self.source(format)
                output.attach(node)
                try output.connectNode(node, to: output.mainMixerNode, format: format)
                NotificationCenter.default.addObserver(self, selector: #selector(routeChanged),
                    name: .AVAudioEngineConfigurationChange, object: output)
                engine = output
            }
            if let engine, !engine.isRunning { try engine.start() }
        } catch {
            NSLog("Could not activate game audio: %@", error.localizedDescription)
        }
    }

    func pause() {
        foreground = false
        engine?.pause()
        do {
            try session.setActive(false, options: .notifyOthersOnDeactivation)
        } catch {
            NSLog("Could not deactivate game audio: %@", error.localizedDescription)
        }
    }

    @objc nonisolated private func resumption(_ note: Notification) {
        guard let context = note.userInfo?[AVAudioSession.resumptionContextKey]
                as? AVAudioSession.ResumptionContext,
              context.recommendation == .shouldResume else { return }
        Task { @MainActor in
            if self.foreground { self.resume() }
        }
    }

    @objc nonisolated private func routeChanged() {
        Task { @MainActor in
            if self.foreground, self.engine?.isRunning == false { self.resume() }
        }
    }

    @objc private func reset() {
        if let engine {
            NotificationCenter.default.removeObserver(self, name: .AVAudioEngineConfigurationChange, object: engine)
        }
        engine = nil
        if foreground { resume() }
    }
}

// One independently retained context per Rust hasher. No global mutable state.
private final class GameHash { var hash = SHA256() }

@_cdecl("whatever_sha_new")
func hashNew() -> UnsafeMutableRawPointer {
    Unmanaged.passRetained(GameHash()).toOpaque()
}

@_cdecl("whatever_sha_update")
func hashUpdate(_ pointer: UnsafeMutableRawPointer, _ bytes: UnsafeRawPointer, _ count: Int) {
    let context = Unmanaged<GameHash>.fromOpaque(pointer).takeUnretainedValue()
    context.hash.update(bufferPointer: UnsafeRawBufferPointer(start: bytes, count: count))
}

@_cdecl("whatever_sha_finish")
func hashFinish(_ pointer: UnsafeMutableRawPointer, _ output: UnsafeMutableRawPointer) {
    let context = Unmanaged<GameHash>.fromOpaque(pointer).takeUnretainedValue()
    context.hash.finalize().withUnsafeBytes { bytes in
        if let source = bytes.baseAddress { output.copyMemory(from: source, byteCount: bytes.count) }
    }
}

@_cdecl("whatever_sha_release")
func hashRelease(_ pointer: UnsafeMutableRawPointer) {
    Unmanaged<GameHash>.fromOpaque(pointer).release()
}
