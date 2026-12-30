import Darwin
import Foundation
import Network
import NetworkExtension

/// `NEFilterDataProvider` subclass for the Duyarga D module.
///
/// Policy: **allow-all**. Every new flow receives `.allow()`; the provider
/// never blocks, never proxies DNS, never terminates TLS and never reads
/// payload bytes. It only observes flow metadata (source app identifier,
/// remote endpoint / `remoteHostname`, protocol, byte counters) and, when a
/// flow closes (`NEFilterReport.Event.flowClosed`), reports one metadata
/// record to the Rust D service over the app-group Unix socket.
///
/// ⚠ Not compiled in this environment (Xcode + Apple Developer + Network
/// Extension entitlement required); see `README-build.md`.
final class FilterDataProvider: NEFilterDataProvider {
    private let listener = NeSocketListener()
    private let lock = NSLock()
    private var flows: [UUID: FlowContext] = [:]

    override func startFilter(completionHandler: @escaping (Error?) -> Void) {
        completionHandler(listener.start())
    }

    override func stopFilter(
        with reason: NEProviderStopReason,
        completionHandler: @escaping () -> Void
    ) {
        lock.lock()
        flows.removeAll()
        lock.unlock()
        listener.stop()
        completionHandler()
    }

    override func handleNewFlow(_ flow: NEFilterFlow) -> NEFilterNewFlowVerdict {
        if let socketFlow = flow as? NEFilterSocketFlow {
            let context = FlowContext(socketFlow: socketFlow)
            lock.lock()
            flows[flow.identifier] = context
            lock.unlock()
        }
        // Allow-all: Duyarga never blocks traffic.
        return .allow()
    }

    override func handleReport(_ report: NEFilterReport) {
        guard report.event == .flowClosed, let flow = report.flow else { return }
        let bytesOut = UInt64(max(0, report.bytesOutboundCount))
        let bytesIn = UInt64(max(0, report.bytesInboundCount))
        lock.lock()
        let context = flows.removeValue(forKey: flow.identifier)
        lock.unlock()

        // Connect-only flows without outbound bytes are never written
        // (architecture §6.6); the Rust side enforces the same rule.
        guard bytesOut > 0 else { return }

        let record = FlowRecord(
            event: FlowRecord.flowClosedEvent,
            tsUtc: FlowRecord.utcTimestamp(),
            sourceAppIdentifier: flow.sourceAppIdentifier,
            sourceAppBundleId: context?.bundleId,
            sourceAppPath: context?.appPath,
            sourceAppName: context?.appName,
            signer: context?.signer,
            pid: context?.pid,
            remoteHostname: context?.remoteHostname,
            remoteIp: context?.remoteIp,
            remotePort: context?.remotePort,
            protocol: context?.protocolName,
            bytesOut: bytesOut,
            bytesIn: bytesIn)
        listener.send(record)
    }
}

/// Metadata captured when a socket flow is opened; byte counts arrive later
/// in the flow-closed report. Unknown fields stay `nil` ("bilinmiyor").
private struct FlowContext {
    let bundleId: String?
    let appPath: String?
    let appName: String?
    let signer: String?
    let pid: UInt32?
    let remoteHostname: String?
    let remoteIp: String?
    let remotePort: UInt16?
    let protocolName: String?

    init(socketFlow: NEFilterSocketFlow) {
        // The NE provider sees the source application identifier only; path,
        // signer, bundle id and pid need privileged introspection it does not
        // have, so they stay nil ("bilinmiyor") and the Rust side falls back
        // to `sourceAppIdentifier`.
        self.bundleId = nil
        self.appPath = nil
        self.appName = nil
        self.signer = nil
        self.pid = nil

        var hostname: String? = socketFlow.remoteHostname
        var ip: String?
        var port: UInt16?
        if let endpoint = socketFlow.remoteEndpoint,
           case let .hostPort(host, endpointPort) = endpoint {
            let rawPort = endpointPort.rawValue
            if rawPort > 0 && rawPort <= UInt16.max {
                port = UInt16(rawPort)
            }
            switch host {
            case .ipv4(let address):
                ip = "\(address)"
            case .ipv6(let address):
                ip = "\(address)"
            case .name(let name, _):
                if hostname == nil {
                    hostname = name
                }
            @unknown default:
                break
            }
        }
        self.remoteHostname = hostname
        self.remoteIp = ip
        self.remotePort = port
        self.protocolName = FlowContext.protocolName(socketFlow: socketFlow)
    }

    /// Maps the BSD socket type to the wire protocol string. QUIC runs over
    /// UDP and is reported as `udp` here (no packet inspection).
    private static func protocolName(socketFlow: NEFilterSocketFlow) -> String {
        switch socketFlow.socketType {
        case SOCK_STREAM:
            return "tcp"
        case SOCK_DGRAM:
            return "udp"
        default:
            return "unknown"
        }
    }
}
