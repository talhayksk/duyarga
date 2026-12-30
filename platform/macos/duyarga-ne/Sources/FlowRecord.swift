import Foundation

/// One closed-flow metadata record sent from the Network Extension to the
/// Rust D service over the app-group Unix domain socket (NDJSON, one object
/// per line).
///
/// The JSON keys are the wire contract and MUST stay in sync with
/// `NeFlowRecord` in `crates/d_capture_macos/src/logic.rs` (serde
/// `deny_unknown_fields`). Metadata only: no payload bytes, no URLs, no
/// headers, no DNS payloads and no TLS material are ever included.
///
/// Fields the Network Extension cannot observe stay `null` ("unknown"):
/// - `source_app_bundle_id`: resolved only when `sourceAppIdentifier` is
///   reverse-DNS (the Rust side applies that fallback); the extension cannot
///   read another process's bundle metadata.
/// - `source_app_path`, `signer`: need privileged process introspection that
///   a filter provider does not have; left `null`.
/// - `pid`: the provider exposes `sourceAppIdentifier` / audit token, not a
///   PID; left `null`.
/// - `remoteHostname`: present only for flows created by name
///   (`NEFilterSocketFlow.remoteHostname`, macOS 11+); `null` otherwise.
/// - `protocol`: `tcp` / `udp` from the socket type, `unknown` if unavailable.
struct FlowRecord: Codable {
    /// Always `flow_closed` (the only event the Rust side accepts).
    let event: String
    /// UTC timestamp of the flow-closed report: `YYYY-MM-DDTHH:MM:SS.sssZ`.
    let tsUtc: String
    let sourceAppIdentifier: String?
    let sourceAppBundleId: String?
    let sourceAppPath: String?
    let sourceAppName: String?
    let signer: String?
    let pid: UInt32?
    let remoteHostname: String?
    let remoteIp: String?
    let remotePort: UInt16?
    let `protocol`: String?
    /// `NEFilterReport.bytesOutboundCount` at flow close (may be 0 for
    /// connect-only flows; the Rust side drops `bytes_out == 0`).
    let bytesOut: UInt64
    /// `NEFilterReport.bytesInboundCount` at flow close. Never persisted.
    let bytesIn: UInt64

    enum CodingKeys: String, CodingKey {
        case event
        case tsUtc = "ts_utc"
        case sourceAppIdentifier = "source_app_identifier"
        case sourceAppBundleId = "source_app_bundle_id"
        case sourceAppPath = "source_app_path"
        case sourceAppName = "source_app_name"
        case signer
        case pid
        case remoteHostname = "remote_hostname"
        case remoteIp = "remote_ip"
        case remotePort = "remote_port"
        case `protocol`
        case bytesOut = "bytes_out"
        case bytesIn = "bytes_in"
    }

    static let flowClosedEvent = "flow_closed"

    /// Encodes the record as one compact, key-sorted JSON line (UTF-8,
    /// trailing `\n`) for the NDJSON socket protocol.
    func encodedLine() -> Data? {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        guard var data = try? encoder.encode(self) else { return nil }
        data.append(0x0A)
        return data
    }

    /// ISO-8601 UTC formatter with millisecond precision, matching the Rust
    /// `is_valid_utc_timestamp` validator (`...Z` suffix).
    static func utcTimestamp(_ date: Date = Date()) -> String {
        let formatter = ISO8601DateFormatter()
        formatter.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
        formatter.timeZone = TimeZone(secondsFromGMT: 0)
        return formatter.string(from: date)
    }
}
