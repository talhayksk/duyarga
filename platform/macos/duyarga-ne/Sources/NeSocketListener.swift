import Darwin
import Foundation

/// Local Unix domain socket server inside the shared app-group container.
///
/// The Rust capture backend (`crates/d_capture_macos/src/backend.rs`)
/// connects as a client and reads NDJSON `FlowRecord` lines. The socket is
/// local-only: no TCP/UDP port is opened, nothing leaves the machine.
///
/// When the Rust service is not connected the listener keeps a small bounded
/// pending buffer (256 records, oldest dropped) so short provider restarts do
/// not lose recent events; back-pressure never blocks the filter (every flow
/// is always allowed).
///
/// ⚠ Not compiled in this environment (Xcode + Apple Developer required).
final class NeSocketListener {
    private let groupIdentifier = "group.app.duyarga.desktop"
    private let socketFileName = "duyarga-ne.sock"
    private let queue = DispatchQueue(label: "app.duyarga.ne.socket", qos: .utility)
    private let lock = NSLock()
    private var listenFD: Int32 = -1
    private var acceptSource: DispatchSourceRead?
    private var clientFDs: [Int32] = []
    private var pending: [Data] = []
    private let maxPending = 256
    /// S3-03: hard line cap (256 KiB) and connection cap (4 clients); extra or
    /// slow clients are dropped instead of buffering unbounded data.
    private let maxLineBytes = 256 * 1024
    private let maxClients = 4
    private(set) var socketPath: String?

    /// Resolves the socket path: `DUYARGA_NE_SOCKET` (development override)
    /// first, then the app-group container `duyarga-ne.sock`.
    func resolveSocketPath() -> String? {
        if let override = ProcessInfo.processInfo.environment["DUYARGA_NE_SOCKET"],
           !override.isEmpty {
            return override
        }
        guard let container = FileManager.default
            .containerURL(forSecurityApplicationGroupIdentifier: groupIdentifier)
        else {
            return nil
        }
        return container.appendingPathComponent(socketFileName).path
    }

    /// Starts listening. Returns the thrown `NSError` on failure so
    /// `startFilter` can surface it to NetworkExtension.
    func start() -> Error? {
        guard let path = resolveSocketPath() else {
            return NSError(
                domain: "app.duyarga.ne",
                code: 1,
                userInfo: [NSLocalizedDescriptionKey: "app group container unavailable"])
        }
        let pathBytes = Array(path.utf8)
        guard pathBytes.count < MemoryLayout.size(ofValue: sockaddr_un().sun_path) else {
            return NSError(
                domain: "app.duyarga.ne",
                code: 2,
                userInfo: [NSLocalizedDescriptionKey: "Network Extension socket path too long"])
        }
        unlink(path)

        let fd = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard fd >= 0 else {
            return NSError(
                domain: "app.duyarga.ne",
                code: 3,
                userInfo: [NSLocalizedDescriptionKey: "socket(AF_UNIX) failed: \(errno)"])
        }
        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        withUnsafeMutableBytes(of: &addr.sun_path) { raw in
            raw.copyBytes(from: pathBytes)
            raw[pathBytes.count] = 0
        }
        let length = socklen_t(MemoryLayout<sockaddr_un>.size)
        let rc = withUnsafePointer(to: &addr) { pointer in
            pointer.withMemoryRebound(to: sockaddr.self, capacity: 1) {
                Darwin.bind(fd, $0, length)
            }
        }
        guard rc == 0 else {
            let code = errno
            Darwin.close(fd)
            return NSError(
                domain: "app.duyarga.ne",
                code: 4,
                userInfo: [
                    NSLocalizedDescriptionKey:
                        "bind(\(path)) failed: \(String(cString: strerror(code)))"
                ])
        }
        let flags = fcntl(fd, F_GETFL, 0)
        _ = fcntl(fd, F_SETFL, flags | O_NONBLOCK)
        guard Darwin.listen(fd, 4) == 0 else {
            let code = errno
            Darwin.close(fd)
            unlink(path)
            return NSError(
                domain: "app.duyarga.ne",
                code: 5,
                userInfo: [
                    NSLocalizedDescriptionKey:
                        "listen failed: \(String(cString: strerror(code)))"
                ])
        }
        // S3-03: the socket is reachable only by the owning user (0600).
        _ = Darwin.chmod(path, 0o600)
        let source = DispatchSource.makeReadSource(fileDescriptor: fd, queue: queue)
        source.setEventHandler { [weak self] in
            self?.acceptClients()
        }
        source.setCancelHandler {
            Darwin.close(fd)
        }
        lock.lock()
        listenFD = fd
        acceptSource = source
        socketPath = path
        lock.unlock()
        source.resume()
        return nil
    }

    /// Stops listening, closes every client and removes the socket file.
    func stop() {
        lock.lock()
        let source = acceptSource
        acceptSource = nil
        listenFD = -1
        let clients = clientFDs
        clientFDs.removeAll()
        pending.removeAll()
        let path = socketPath
        socketPath = nil
        lock.unlock()
        source?.cancel()
        for client in clients {
            Darwin.close(client)
        }
        if let path = path {
            unlink(path)
        }
    }

    /// Sends one flow record to every connected Rust client; when no client is
    /// connected the encoded line goes into the bounded pending buffer.
    func send(_ record: FlowRecord) {
        guard let line = record.encodedLine() else { return }
        // S3-03: never forward a line above the bounded-reader cap.
        guard line.count <= maxLineBytes else { return }
        lock.lock()
        if clientFDs.isEmpty {
            pending.append(line)
            if pending.count > maxPending {
                pending.removeFirst(pending.count - maxPending)
            }
            lock.unlock()
            return
        }
        let clients = clientFDs
        lock.unlock()
        var broken: [Int32] = []
        for client in clients {
            if !writeAll(fd: client, data: line) {
                broken.append(client)
            }
        }
        if !broken.isEmpty {
            lock.lock()
            for fd in broken {
                clientFDs.removeAll { $0 == fd }
                Darwin.close(fd)
            }
            lock.unlock()
        }
    }

    private func acceptClients() {
        while true {
            let client = Darwin.accept(listenFD, nil, nil)
            if client < 0 {
                return
            }
            let flags = fcntl(client, F_GETFL, 0)
            _ = fcntl(client, F_SETFL, flags | O_NONBLOCK)
            lock.lock()
            // S3-03: bounded connection count; extra clients are closed at once.
            if clientFDs.count >= maxClients {
                lock.unlock()
                Darwin.close(client)
                continue
            }
            clientFDs.append(client)
            let backlog = pending
            pending.removeAll()
            let hasPending = !backlog.isEmpty
            lock.unlock()
            if hasPending {
                for line in backlog where !writeAll(fd: client, data: line) {
                    lock.lock()
                    clientFDs.removeAll { $0 == client }
                    lock.unlock()
                    Darwin.close(client)
                    break
                }
            }
        }
    }

    /// Writes all bytes to a non-blocking client socket; a partial write or
    /// `EAGAIN` drops the client (it reconnects on its next read loop).
    private func writeAll(fd: Int32, data: Data) -> Bool {
        var sent = 0
        let total = data.count
        return data.withUnsafeBytes { raw -> Bool in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return false }
            while sent < total {
                let written = Darwin.write(fd, base + sent, total - sent)
                if written > 0 {
                    sent += written
                } else if written < 0 && errno == EINTR {
                    continue
                } else {
                    return false
                }
            }
            return true
        }
    }
}
