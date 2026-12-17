import Network
import Security

// Network.framework owns QUIC and TLS 1.3. All mutable connection state lives
// on one serial queue. Only the certificate callback runs on the trust queue.
private final class GameNetwork: @unchecked Sendable {
    static let shared = GameNetwork()
    let queue = DispatchQueue(label: "whatever.quic")
    let validation = DispatchQueue(label: "whatever.trust", attributes: .concurrent)
    var clients: [UInt64: GameConnection] = [:]
}

private final class GameConnection: @unchecked Sendable {
    private let id: UInt64
    private let hello: Data
    private let group: NWConnectionGroup
    private var negotiation: NWConnection?
    private var stream: NWConnection?
    private var datagrams: NWConnection?
    private var answer = Data()
    private var negotiated = false
    private var header = false
    private var maximum: Int?
    private var connected = false
    private var stopped = false

    init(id: UInt64, host: String, port: NWEndpoint.Port, hello: Data) {
        self.id = id
        self.hello = hello
        let options = NWProtocolQUIC.Options(alpn: ["whatever/1"])
        // A group with a default bidirectional flow reserves stream zero.
        // Use datagrams for the group so the handshake gets stream zero,
        // which existing Whatever servers expect.
        options.isDatagram = true
        options.initialMaxStreamsBidirectional = 2
        options.initialMaxStreamsUnidirectional = 0
        options.initialMaxData = 4 << 20
        options.idleTimeout = 30000
        options.initialMaxStreamDataBidirectionalLocal = 2 << 20
        options.initialMaxStreamDataBidirectionalRemote = 2 << 20
        options.maxDatagramFrameSize = 65535
        let tls = options.securityProtocolOptions
        sec_protocol_options_set_min_tls_protocol_version(tls, .TLSv13)
        sec_protocol_options_set_tls_resumption_enabled(tls, false)
        sec_protocol_options_set_verify_block(tls, { _, trust, complete in
            let server = sec_trust_copy_ref(trust).takeRetainedValue()
            let policy = SecPolicyCreateSSL(true, host as CFString)
            guard SecTrustSetPolicies(server, policy) == errSecSuccess else {
                complete(false)
                return
            }
            let valid = SecTrustEvaluateWithError(server, nil)
            guard let chain = SecTrustCopyCertificateChain(server) as? [SecCertificate],
                  let leaf = chain.first else {
                complete(false)
                return
            }
            let der = SecCertificateCopyData(leaf) as Data
            let accepted = der.withUnsafeBytes { bytes in
                whatever_quic_verify(id, valid, bytes.bindMemory(to: UInt8.self).baseAddress, bytes.count)
            }
            complete(accepted)
        }, GameNetwork.shared.validation)
        let endpoint = NWEndpoint.hostPort(host: NWEndpoint.Host(host), port: port)
        group = NWConnectionGroup(with: NWMultiplexGroup(to: endpoint),
                                  using: NWParameters(quic: options))
    }

    func start() {
        group.newConnectionHandler = { [weak self] connection in
            guard let self, !self.stopped, self.stream == nil else {
                connection.cancel()
                return
            }
            // The server opens a separate bidirectional stream after it has
            // seen our specification digest. It may arrive before the echo.
            self.stream = connection
            self.monitor(connection)
            connection.start(queue: GameNetwork.shared.queue)
            connection.receive(minimumIncompleteLength: 1, maximumLength: 1) {
                [weak self] bytes, _, end, error in
                guard let self else { return }
                guard error == nil, !end, bytes == Data([0]) else {
                    self.stop("invalid application stream header")
                    return
                }
                self.header = true
                self.established()
            }
        }
        group.stateUpdateHandler = { [weak self] state in
            guard let self, !self.stopped else { return }
            switch state {
            case .ready: self.openStreams()
            case .failed(let error): self.stop(error.localizedDescription)
            case .cancelled: self.stop("QUIC connection closed")
            default: break
            }
        }
        // Inbound datagrams arrive on the group's default flow. The
        // extracted send flow supplies the negotiated payload size.
        group.setReceiveHandler(maximumMessageSize: 65535, rejectOversizedMessages: true) {
            [weak self] _, packet, complete in
            guard let self, !self.stopped, complete, let packet else { return }
            self.forward(packet, datagram: true)
        }
        group.start(queue: GameNetwork.shared.queue)
    }

    private func monitor(_ connection: NWConnection) {
        connection.stateUpdateHandler = { [weak self] state in
            if case .failed(let error) = state { self?.stop(error.localizedDescription) }
        }
    }

    private func openStreams() {
        guard negotiation == nil else { return }
        let options = NWProtocolQUIC.Options()
        options.direction = .bidirectional
        guard let handshake = group.extract(using: options) else {
            stop("could not open QUIC handshake stream")
            return
        }
        negotiation = handshake
        monitor(handshake)
        handshake.start(queue: GameNetwork.shared.queue)
        handshake.send(content: hello, contentContext: .finalMessage, isComplete: true,
                       completion: .contentProcessed { [weak self] error in
            if let error { self?.stop(error.localizedDescription) }
        })
        receiveEcho()

        let unreliable = NWProtocolQUIC.Options()
        unreliable.isDatagram = true
        guard let flow = group.extract(using: unreliable) else {
            maximum = 0
            established()
            return
        }
        datagrams = flow
        flow.stateUpdateHandler = { [weak self, weak flow] state in
            guard let self, !self.stopped, let flow else { return }
            switch state {
            case .ready:
                guard self.maximum == nil else { return }
                let metadata = flow.metadata(definition: NWProtocolQUIC.definition) as? NWProtocolQUIC.Metadata
                self.maximum = metadata?.usableDatagramFrameSize ?? flow.maximumDatagramSize
                self.established()
            case .failed, .cancelled:
                if self.connected { self.stop("QUIC datagram flow closed") }
                else { self.maximum = 0; self.established() }
            default: break
            }
        }
        flow.start(queue: GameNetwork.shared.queue)
    }

    private func receiveEcho() {
        negotiation?.receive(minimumIncompleteLength: 1, maximumLength: 129) {
            [weak self] bytes, _, end, error in
            guard let self, !self.stopped else { return }
            if let bytes { self.answer.append(bytes) }
            guard error == nil, self.answer.count <= 128 else {
                self.stop("invalid handshake")
                return
            }
            if !end { self.receiveEcho(); return }
            guard self.answer == self.hello else {
                self.stop("network specification mismatch")
                return
            }
            self.negotiated = true
            self.established()
        }
    }

    private func established() {
        guard !connected, !stopped, negotiated, header, let maximum else { return }
        connected = true
        if let metadata = stream?.metadata(definition: NWProtocolQUIC.definition) as? NWProtocolQUIC.Metadata {
            metadata.keepAlive = .seconds(5)
        }
        whatever_quic_ready(id, maximum)
    }

    private func forward(_ data: Data, datagram: Bool) {
        data.withUnsafeBytes { buffer in
            whatever_quic_data(id, buffer.bindMemory(to: UInt8.self).baseAddress, buffer.count, datagram)
        }
    }

    func read() {
        guard !stopped else { return }
        stream?.receive(minimumIncompleteLength: 1, maximumLength: 65536) {
            [weak self] data, _, end, error in
            guard let self, !self.stopped else { return }
            if let data, !data.isEmpty { self.forward(data, datagram: false) }
            if let error { self.stop(error.localizedDescription) }
            else if end { self.stop("peer closed the packet stream") }
        }
    }

    func write(_ data: Data, datagram: Bool) {
        guard !stopped, let destination = datagram ? datagrams : stream else { return }
        destination.send(content: data, completion: .contentProcessed { [weak self] error in
            guard let self, !self.stopped else { return }
            if let error { self.stop(error.localizedDescription) }
            else { whatever_quic_sent(self.id) }
        })
    }

    func stop(_ message: String) {
        guard !stopped else { return }
        stopped = true
        whatever_quic_closed(id, message)
        negotiation?.cancel()
        stream?.cancel()
        datagrams?.cancel()
        group.cancel()
        GameNetwork.shared.clients.removeValue(forKey: id)
    }
}

@_cdecl("whatever_quic_start")
func quicStart(_ id: UInt64, _ name: UnsafePointer<CChar>, _ port: UInt16,
               _ data: UnsafeRawPointer, _ size: Int) {
    let host = String(cString: name)
    let hello = Data(bytes: data, count: size)
    GameNetwork.shared.queue.async {
        guard let endpointPort = NWEndpoint.Port(rawValue: port) else {
            whatever_quic_closed(id, "invalid server port")
            return
        }
        let client = GameConnection(id: id, host: host, port: endpointPort, hello: hello)
        GameNetwork.shared.clients[id] = client
        client.start()
    }
}

@_cdecl("whatever_quic_cancel")
func quicCancel(_ id: UInt64) {
    GameNetwork.shared.queue.async { GameNetwork.shared.clients[id]?.stop("endpoint stopped") }
}

@_cdecl("whatever_quic_read")
func quicRead(_ id: UInt64) {
    GameNetwork.shared.queue.async { GameNetwork.shared.clients[id]?.read() }
}

@_cdecl("whatever_quic_write")
func quicWrite(_ id: UInt64, _ bytes: UnsafeRawPointer, _ size: Int, _ datagram: Bool) {
    let data = Data(bytes: bytes, count: size)
    GameNetwork.shared.queue.async { GameNetwork.shared.clients[id]?.write(data, datagram: datagram) }
}
