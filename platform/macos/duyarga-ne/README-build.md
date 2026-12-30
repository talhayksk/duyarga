# Duyarga Network Extension (macOS) — build, sign and approval guide

> **Status: ⚠ not compiled or verified in this environment.** The sources in
> this directory are correct-by-review only: building, signing, notarizing and
> activating the system extension requires macOS 14+, Xcode, an Apple
> Developer Program account and the Apple-granted **Network Extension
> (content filter)** capability. None of those exist on the Windows build
> machine. The Rust side of the contract (`crates/d_capture_macos`) is
> compiled and unit-tested on Windows.

## 1. What the extension does (and does not do)

`FilterDataProvider` is a `NEFilterDataProvider` in **allow-all** mode
(architecture §6.6, §13.5, invariant §13.8):

- every new flow receives `.allow()` — Duyarga never blocks traffic;
- no DNS proxy, no TLS interception, no packet payload reading, no content
  inspection; the provider is a passive metadata observer;
- when a flow closes (`NEFilterReport.Event.flowClosed`) it sends **one
  metadata record** (application identifier, remote endpoint /
  `remoteHostname`, protocol, `bytesOutboundCount`, `bytesInboundCount`) to
  the Rust D service over a local app-group Unix domain socket;
- `bytes_out == 0` (connect-only) flows are skipped;
- loopback / unspecified destinations and Duyarga's own processes are
  filtered on the Rust side (`crates/d_capture_macos/src/logic.rs`);
- byte counts are per-flow totals at close → `bytes_quality = approximate`;
  `remoteHostname` is present only for by-name flows; there is no SNI.

## 2. Files

| File | Purpose |
| --- | --- |
| `Sources/FilterDataProvider.swift` | `NEFilterDataProvider` subclass: `startFilter`, `stopFilter`, `handleNewFlow` → `.allow()`, `handleReport` → flow-closed record |
| `Sources/FlowRecord.swift` | Codable wire record (snake_case JSON keys matching Rust `NeFlowRecord`), ISO-8601 UTC timestamp, compact sorted-key JSON line |
| `Sources/NeSocketListener.swift` | AF_UNIX listener inside the app-group container, NDJSON lines to connected Rust client, bounded 256-record pending buffer |
| `Info.plist` | Bundle `app.duyarga.desktop.ne`, `NSExtensionPointIdentifier = com.apple.networkextension.filter-data`, principal class `$(PRODUCT_MODULE_NAME).FilterDataProvider` |
| `duyarga-ne.entitlements` | `com.apple.developer.networking.networkextension = [filter-data-provider]`, app group `group.app.duyarga.desktop`, app sandbox |

## 3. Swift ↔ Rust bridge contract

The provider **listens** on a Unix domain socket; the Rust capture backend
(`crates/d_capture_macos/src/backend.rs`, `MacosNeBackend`) **connects** to it
and reads NDJSON lines. No TCP/UDP port is opened anywhere.

- Socket path: `<app group container>/duyarga-ne.sock`.
  - Swift resolves it with `FileManager.containerURL(forSecurityApplicationGroupIdentifier: "group.app.duyarga.desktop")`,
    overridable with the `DUYARGA_NE_SOCKET` environment variable.
  - Rust resolves it from `DUYARGA_NE_SOCKET` when set, otherwise
    `$HOME/Library/Group Containers/group.app.duyarga.desktop/duyarga-ne.sock`.
  - **Note:** macOS may place the container under a team-prefixed directory
    (`~/Library/Group Containers/<TEAMID>.group.app.duyarga.desktop`). The
    installer/launchd environment must set `DUYARGA_NE_SOCKET` to the real
    container path resolved from the signed app; this is a known integration
    item to validate on a Mac.
- One JSON object per line, UTF-8, `\n` terminated, keys:
  `event`, `ts_utc`, `source_app_identifier`, `source_app_bundle_id`,
  `source_app_path`, `source_app_name`, `signer`, `pid`,
  `remote_hostname`, `remote_ip`, `remote_port`, `protocol`, `bytes_out`,
  `bytes_in`. Unknown keys are rejected by Rust (`deny_unknown_fields`).
- Only `event = "flow_closed"` is accepted. Metadata only — never payloads.

Fields the Network Extension cannot observe are sent as `null` ("unknown"):
`source_app_bundle_id`, `source_app_path`, `source_app_name`, `signer`,
`pid`. The Rust side falls back to `sourceAppIdentifier` for the application
name and treats it as a bundle id only when it looks reverse-DNS.
`bytes_in` is received but never stored.

## 4. Prerequisites (user / release owner)

1. **Apple Developer Program** membership (paid).
2. **Network Extension capability with the Content Filter entitlement**
   (`com.apple.developer.networking.networkextension` →
   `filter-data-provider`). This is requested from Apple per app ID and
   typically takes weeks; without it the extension cannot be signed or
   activated (architecture §9 R3, §11 #12).
3. Two App IDs with the **App Groups** capability (`group.app.duyarga.desktop`):
   - host app `app.duyarga.desktop` (Duyarga desktop);
   - system extension `app.duyarga.desktop.ne`.
4. Provisioning profiles for both App IDs that include the Network Extension
   entitlement and the app group (Developer ID distribution profiles).
5. Certificates: **Developer ID Application** (extension + app) and
   **Developer ID Installer** (for the final `.pkg`).
6. macOS 14 Sonoma or later on the build machine, Xcode 15+.

## 5. Xcode target setup

Create a **System Extension** target for macOS (Xcode: *File → New → Target →
System Extension*):

- Product name `duyarga-ne`, bundle identifier `app.duyarga.desktop.ne`;
- add the three Swift files from `Sources/` to the target;
- replace the generated `Info.plist` with this directory's `Info.plist`
  (`NSExtensionPointIdentifier` must be
  `com.apple.networkextension.filter-data`, principal class
  `$(PRODUCT_MODULE_NAME).FilterDataProvider`);
- set code signing entitlements to `duyarga-ne.entitlements`; enable
  **App Sandbox** and **Hardened Runtime**;
- in the host app target, embed the extension into
  `Duyarga.app/Contents/Library/SystemExtensions/` (*Embed System
  Extensions*);
- link `NetworkExtension` and `Network` frameworks (imported by the Swift
  sources).

## 6. Build

```sh
xcodebuild -project Duyarga.xcodeproj -scheme duyarga-ne \
  -configuration Release -destination 'generic/platform=macOS' build
```

(Exact project/scheme names come from the Xcode project that embeds this
target; no `.xcodeproj` is checked in here.)

## 7. Signing and verification

```sh
codesign --force --options runtime --timestamp \
  --entitlements platform/macos/duyarga-ne/duyarga-ne.entitlements \
  --sign "Developer ID Application: <TEAM NAME> (<TEAMID>)" \
  Duyarga.app/Contents/Library/SystemExtensions/app.duyarga.desktop.ne.systemextension

codesign --verify --deep --strict --verbose=2 Duyarga.app
codesign -d --entitlements :- Duyarga.app/Contents/Library/SystemExtensions/app.duyarga.desktop.ne.systemextension
```

The embedded extension must be signed **before** the host app is signed.

## 8. Notarization

```sh
ditto -c -k --keepParent Duyarga.app Duyarga.zip
xcrun notarytool submit Duyarga.zip --keychain-profile "<notary-profile>" --wait
xcrun stapler staple Duyarga.app
spctl --assess --type execute --verbose Duyarga.app
```

For a `.pkg`, sign with `productsign --sign "Developer ID Installer: ..."`
and notarize/staple the package instead of the zip.

## 9. Activation and user approval

A filter data provider cannot be enabled from a CLI. The containing app must
request activation at runtime (Swift, in the desktop app target):

```swift
let request = OSSystemExtensionRequest.activationRequest(
    forExtensionWithIdentifier: "app.duyarga.desktop.ne",
    on: .main)
request.delegate = <app delegate conforming to OSSystemExtensionRequestDelegate>
OSSystemExtensionRequest.submitRequest(request)
```

The user then approves the system extension in **System Settings → Privacy &
Security** (and enables the Duyarga network filter when prompted). For local
development, `systemextensionsctl developer on` allows loading an unsigned or
ad-hoc extension from a Development build.

`d_client/src/install/macos.rs` checks activation with
`systemextensionsctl list` and requires the line for `app.duyarga.desktop.ne`
to show `[activated enabled]`; otherwise install fails with
`D_PERMISSION_REQUIRED`. The launchd daemon `app.duyarga.d-service`
(`crates/d_service/src/platform_macos.rs`) is installed/uninstalled with
administrator authorization (`osascript ... with administrator privileges`).

## 10. Not verified on this machine (⚠)

- Swift compilation of the three source files (in particular
  `NEFilterSocketFlow.remoteHostname`, `socketType`, `remoteEndpoint`,
  `NEFilterReport.flowClosed` / `bytesOutboundCount` / `bytesInboundCount`
  API availability on the chosen deployment target);
- `NEFilterDataProvider` allow-all behavior and `handleReport` delivery;
- app-group socket connectivity between the sandboxed extension and the
  launchd daemon (including the team-prefixed container path note in §3);
- signing, notarization, stapling and system extension activation;
- the real `systemextensionsctl` / `launchctl` / `osascript` flows in
  `install/macos.rs` and `platform_macos.rs` (their command construction and
  decision logic are unit-tested with fakes on Windows only).
