<#
.SYNOPSIS
  Builds the Duyarga Windows package (#29): version check, UI dist check/build,
  workspace tests, runner stage (packages/runner + optional Playwright vendor),
  Tauri release build (NSIS, per-user, no admin) and output collection.

.DESCRIPTION
  Steps (in order):
   1. Version consistency: Cargo.toml [workspace.package].version,
      crates/app/tauri.conf.json, packages/ui/package.json and
      packages/runner/package.json must all be the same.
   2. UI: unless -SkipUiBuild, runs `npm ci` + `npm run build` in packages/ui
      and verifies packages/ui/dist/index.html exists.
   3. Tests: unless -SkipTests, runs `cargo test --workspace` with the MSVC
      toolchain inside the vcvars64 environment.
   4. Helper binaries: `cargo build --release -p duyarga-d-service
      -p duyarga-nm-host` and stages target\release\duyarga-d-service.exe and
      duyarga-nm-host.exe into crates/app/bundle/bin (gitignored except .keep).
      They are bundled next to duyarga.exe through bundle.resources: the core
      resolves both as siblings of its own executable (D service installer
      copies the service exe to %ProgramFiles%\Duyarga; the extension native
      messaging manifest points at <exe dir>\duyarga-nm-host.exe).
   5. Runner stage: fills crates/app/bundle/runner (gitignored except .keep)
      with packages/runner/{runner.js,package.json,src/**} (test/ excluded).
      With -WithPlaywright (default) also installs @playwright/test from the
      locked dependency tree (crates/app/bundle/runner-vendor.lock.json, via
      `npm ci`) and the Chromium headless shell into runner/vendor/. Every
      staged runner file gets a SHA-256 entry in runner\SHA256SUMS.txt
      (bundled into the installer and copied to -OutDir).
   6. Preflight (security S3-06): a publishable build (no -DryRun) requires
      WINDOWS_CERTIFICATE + WINDOWS_CERTIFICATE_PASSWORD (Authenticode),
      TAURI_SIGNING_PRIVATE_KEY (updater .sig) and a real (non-placeholder)
      plugins.updater.pubkey in tauri.conf.json; otherwise the script stops
      before building. -DryRun relaxes these checks for local, unsigned test
      builds (never publishable).
   7. Tauri build: `npx -y @tauri-apps/cli@<version> build --bundles nsis` from
      crates/app, inside the x64 MSVC environment. Updater artifacts (.sig) are
      produced only when TAURI_SIGNING_PRIVATE_KEY is set; otherwise
      createUpdaterArtifacts is disabled for this local build. Authenticode
      signing is enabled only when WINDOWS_CERTIFICATE (base64 PFX) and
      WINDOWS_CERTIFICATE_PASSWORD are set.
   8. Outputs: copies the NSIS installer, .sig (if present), the two helper
      executables and the runner manifest to -OutDir with SHA256SUMS.txt and
      checks that the generated NSIS script bundles runner\runner.js and both
      helper executables into the install root.

  Secrets are read from the environment only; no secret is ever written to disk
  except the temporary PFX used for Authenticode import (deleted in finally).

  Internal layout honours CARGO_TARGET_DIR when set (absolute path recommended);
  otherwise target/ in the repository root is used.

.EXAMPLE
  # Local, unsigned test build (no Authenticode, no updater .sig, placeholder pubkey allowed)
  .\scripts\package-windows.ps1 -DryRun -WithPlaywright:$false -SkipUiBuild
  # CI / release build (requires Authenticode + updater signing + real pubkey)
  .\scripts\package-windows.ps1
#>
[CmdletBinding()]
param(
  # Install @playwright/test + Chromium headless shell into runner/vendor.
  [bool]$WithPlaywright = $true,
  # Reuse the existing packages/ui/dist instead of running npm ci + npm run build.
  [switch]$SkipUiBuild,
  # Skip `cargo test --workspace` (still validates version, stages runner, builds).
  [switch]$SkipTests,
  # Local unsigned test build: relax the Authenticode/updater-signing/pubkey
  # preflight. The output is never publishable (release.yml never publishes a
  # dry run and the release job requires a .sig + signed installer).
  [switch]$DryRun,
  # Output directory for installer + SHA256SUMS.txt (relative to the repo root).
  [string]$OutDir = "dist-release",
  [string]$TauriCliVersion = "2.13.1",
  [string]$PlaywrightVersion = "1.66.1"
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path -Parent $PSScriptRoot
$targetToolchain = "stable-x86_64-pc-windows-msvc"

function Step([string]$Message) {
  Write-Host ""
  Write-Host "==> $Message"
}

function Invoke-Checked([string]$What) {
  if ($LASTEXITCODE -ne 0) {
    throw "$What failed with exit code $LASTEXITCODE"
  }
}

# Loads the vcvars64.bat environment into this process so cargo/npx children
# inherit INCLUDE/LIB/PATH. Filtered the same way cargo-msvc.cmd does by using
# vswhere with -requires VC.Tools (SSMS 21 also matches an unfiltered -latest).
function Import-VcVars64([string]$VcVarsPath) {
  $lines = & cmd.exe /d /c "call `"$VcVarsPath`" >nul 2>&1 && set"
  if ($LASTEXITCODE -ne 0) {
    throw "vcvars64.bat failed: $VcVarsPath"
  }
  foreach ($line in $lines) {
    if ($line -match '^([^=]+)=(.*)$') {
      $name = $Matches[1]
      $value = $Matches[2]
      if ($name -match '[\(\)]') { continue }
      if ($name -in @("ERRORLEVEL", "CMDEXTVERSION", "PROMPT", "PSModulePath", "TIMEOUT")) { continue }
      [System.Environment]::SetEnvironmentVariable($name, $value, "Process")
    }
  }
}

function Get-WorkspaceVersion([string]$CargoToml) {
  $inPackage = $false
  foreach ($line in Get-Content -LiteralPath $CargoToml) {
    if ($line -match '^\s*\[workspace\.package\]\s*$') { $inPackage = $true; continue }
    if ($inPackage -and $line -match '^\s*\[') { break }
    if ($inPackage -and $line -match '^\s*version\s*=\s*"([^"]+)"') { return $Matches[1] }
  }
  throw "could not read [workspace.package] version from $CargoToml"
}

# Reads plugins.updater.pubkey from crates/app/tauri.conf.json.
function Get-UpdatePubkey([string]$TauriConfPath) {
  $conf = Get-Content -Raw -LiteralPath $TauriConfPath | ConvertFrom-Json
  return [string]$conf.plugins.updater.pubkey
}

# A publishable updater public key is a base64-encoded minisign public key
# ("untrusted comment: minisign public key ...\nRW..."), as printed by
# `tauri signer generate`. Placeholders (APP_UPDATE_PUBKEY, REPLACE_ME, ...),
# empty values and anything that is not a minisign public key are rejected.
function Test-UpdatePubkeyPlaceholder([string]$Pubkey) {
  if ([string]::IsNullOrWhiteSpace($Pubkey)) { return $true }
  if ($Pubkey -match '^(APP_UPDATE_PUBKEY|REPLACE_ME|PLACEHOLDER|CHANGEME|TODO)$') { return $true }
  if ($Pubkey -notmatch '^[A-Za-z0-9+/]+={0,2}$') { return $true }
  try {
    $decoded = [System.Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($Pubkey))
  } catch {
    return $true
  }
  return -not ($decoded -match 'untrusted comment:' -or $decoded -match '^RW')
}

# Writes "<sha256>  <relative/path>" for every file under $Root (the manifest
# itself excluded), sorted, forward-slash relative paths, UTF-8 without BOM.
# Returns the number of hashed files.
function New-Sha256Manifest([string]$Root, [string]$ManifestPath) {
  $rootFull = [System.IO.Path]::GetFullPath($Root).TrimEnd('\') + '\'
  $manifestFull = [System.IO.Path]::GetFullPath($ManifestPath)
  $lines = @(Get-ChildItem -LiteralPath $Root -Recurse -File |
    Where-Object { $_.FullName -ne $manifestFull } |
    Sort-Object FullName |
    ForEach-Object {
      $rel = $_.FullName.Substring($rootFull.Length).Replace('\', '/')
      $hash = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
      "$hash  $rel"
    })
  [System.IO.File]::WriteAllText($ManifestPath, (($lines -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding($false)))
  return $lines.Count
}

try {
  Set-Location $repoRoot

  # ---------------------------------------------------------------- 1. versions
  Step "Checking version consistency"
  $cargoVersion = Get-WorkspaceVersion (Join-Path $repoRoot "Cargo.toml")
  $tauriVersion = (Get-Content -Raw -LiteralPath (Join-Path $repoRoot "crates\app\tauri.conf.json") | ConvertFrom-Json).version
  $uiVersion = (Get-Content -Raw -LiteralPath (Join-Path $repoRoot "packages\ui\package.json") | ConvertFrom-Json).version
  $runnerVersion = (Get-Content -Raw -LiteralPath (Join-Path $repoRoot "packages\runner\package.json") | ConvertFrom-Json).version
  Write-Host "Cargo=$cargoVersion tauri.conf=$tauriVersion ui=$uiVersion runner=$runnerVersion"
  $uniqueVersions = @($cargoVersion, $tauriVersion, $uiVersion, $runnerVersion) | Sort-Object -Unique
  if ($uniqueVersions.Count -ne 1) {
    throw "version mismatch: Cargo.toml [workspace.package] ($cargoVersion), crates/app/tauri.conf.json ($tauriVersion), packages/ui/package.json ($uiVersion), packages/runner/package.json ($runnerVersion) must all be the same"
  }
  $version = $cargoVersion

  # ------------------------------------------------------- signing preflight
  # Security S3-06: a publishable build must be Authenticode-signed, carry an
  # updater minisign signature and embed a real updater public key. Without
  # these the script stops here (before the tests and the Tauri build).
  Step "Signing preflight (Authenticode, updater signature, updater pubkey)"
  $signingKey = $env:TAURI_SIGNING_PRIVATE_KEY
  $certBase64 = $env:WINDOWS_CERTIFICATE
  $certPassword = $env:WINDOWS_CERTIFICATE_PASSWORD
  $pubkey = Get-UpdatePubkey (Join-Path $repoRoot "crates\app\tauri.conf.json")
  $missing = @()
  if (-not ($certBase64 -and $certPassword)) {
    $missing += "WINDOWS_CERTIFICATE + WINDOWS_CERTIFICATE_PASSWORD (Authenticode)"
  }
  if (-not $signingKey) {
    $missing += "TAURI_SIGNING_PRIVATE_KEY (updater .sig)"
  }
  if (Test-UpdatePubkeyPlaceholder $pubkey) {
    $missing += "plugins.updater.pubkey in crates/app/tauri.conf.json (empty, placeholder or not a minisign public key)"
  }
  if ($DryRun) {
    Write-Host "DRY RUN (-DryRun): local unsigned test build; output is NOT publishable"
    foreach ($item in $missing) { Write-Warning "-DryRun: missing $item" }
  } elseif ($missing.Count -gt 0) {
    throw ("a publishable build requires: " + ($missing -join "; ") + ". Set the release secrets and the real updater pubkey, or pass -DryRun for a local unsigned test build.")
  } else {
    Write-Host "Publishable build inputs present: Authenticode certificate, updater signing key, real updater pubkey"
  }

  # ---------------------------------------------------------------------- 2. UI
  $distDir = Join-Path $repoRoot "packages\ui\dist"
  if (-not $SkipUiBuild) {
    Step "Building the UI (npm ci + npm run build in packages/ui)"
    Push-Location (Join-Path $repoRoot "packages\ui")
    try {
      & npm.cmd ci
      Invoke-Checked "npm ci"
      & npm.cmd run build
      Invoke-Checked "npm run build"
    } finally {
      Pop-Location
    }
  } else {
    Step "UI build skipped (-SkipUiBuild): using existing packages/ui/dist"
  }
  if (-not (Test-Path (Join-Path $distDir "index.html"))) {
    throw "packages/ui/dist/index.html is missing; run without -SkipUiBuild (or `npm run build -w @duyarga/ui`) first"
  }

  # ------------------------------------------------------------------ MSVC env
  Step "Locating Visual Studio C++ build tools (vswhere -requires VC.Tools)"
  $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
  if (-not (Test-Path $vswhere)) { throw "vswhere.exe not found at $vswhere" }
  $vsInstall = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath | Select-Object -First 1
  if (-not $vsInstall) { throw "no Visual Studio installation with the MSVC C++ build tools (Microsoft.VisualStudio.Component.VC.Tools.x86.x64)" }
  $vcvars = Join-Path $vsInstall "VC\Auxiliary\Build\vcvars64.bat"
  if (-not (Test-Path $vcvars)) { throw "vcvars64.bat not found at $vcvars" }
  Write-Host "Visual Studio: $vsInstall"
  Import-VcVars64 $vcvars
  $env:RUSTUP_TOOLCHAIN = $targetToolchain

  # Release output directory shared by the helper binary build and the Tauri
  # release build (CARGO_TARGET_DIR wins when set; must be absolute).
  $targetDir = if ($env:CARGO_TARGET_DIR) {
    $env:CARGO_TARGET_DIR
  } else {
    Join-Path $repoRoot "target"
  }
  if (-not [System.IO.Path]::IsPathRooted($targetDir)) {
    throw "CARGO_TARGET_DIR must be an absolute path when set (got '$targetDir')"
  }

  # -------------------------------------------------------------------- 3. tests
  if (-not $SkipTests) {
    Step "Running cargo test --workspace (MSVC toolchain)"
    & cargo.exe test --workspace
    Invoke-Checked "cargo test --workspace"
  } else {
    Step "cargo test --workspace skipped (-SkipTests)"
  }

  # ------------------------------------------- 3b. helper binaries (D + nm-host)
  # The core expects these two executables next to duyarga.exe:
  #   <exe dir>\duyarga-d-service.exe  (D service installer copies it to
  #                                     %ProgramFiles%\Duyarga and registers it)
  #   <exe dir>\duyarga-nm-host.exe    (browser extension native messaging host)
  # They are bundled through bundle.resources in crates/app/tauri.conf.json
  # (./bundle/bin/<exe> -> <exe>), staged here from the release build.
  Step "Building the D service and native-messaging host binaries (cargo build --release -p duyarga-d-service -p duyarga-nm-host)"
  & cargo.exe build --release -p duyarga-d-service -p duyarga-nm-host
  Invoke-Checked "cargo build --release -p duyarga-d-service -p duyarga-nm-host"
  $binStage = Join-Path $repoRoot "crates\app\bundle\bin"
  New-Item -ItemType Directory -Force -Path $binStage | Out-Null
  Get-ChildItem -LiteralPath $binStage -Force | Where-Object { $_.Name -ne ".keep" } | Remove-Item -Recurse -Force
  $helperBins = @("duyarga-d-service.exe", "duyarga-nm-host.exe")
  foreach ($binName in $helperBins) {
    $builtBin = Join-Path $targetDir "release\$binName"
    if (-not (Test-Path -LiteralPath $builtBin)) {
      throw "helper binary not found after the release build: $builtBin"
    }
    Copy-Item -LiteralPath $builtBin -Destination (Join-Path $binStage $binName) -Force
    $binHash = (Get-FileHash -LiteralPath $builtBin -Algorithm SHA256).Hash.ToLowerInvariant()
    Write-Host ("Staged {0}: {1} bytes, sha256 {2}" -f $binName, (Get-Item -LiteralPath $builtBin).Length, $binHash)
  }

  # ------------------------------------------------------------- 4. runner stage
  $runnerSrc = Join-Path $repoRoot "packages\runner"
  $runnerStage = Join-Path $repoRoot "crates\app\bundle\runner"
  Step "Staging packages/runner into crates/app/bundle/runner (test/ and node_modules excluded)"
  New-Item -ItemType Directory -Force -Path $runnerStage | Out-Null
  Get-ChildItem -LiteralPath $runnerStage -Force | Where-Object { $_.Name -ne ".keep" } | Remove-Item -Recurse -Force
  Copy-Item -LiteralPath (Join-Path $runnerSrc "runner.js") -Destination $runnerStage
  Copy-Item -LiteralPath (Join-Path $runnerSrc "package.json") -Destination $runnerStage
  Copy-Item -LiteralPath (Join-Path $runnerSrc "src") -Destination (Join-Path $runnerStage "src") -Recurse
  Write-Host "Staged: runner.js, package.json, src/*"

  $vendorRoot = Join-Path $runnerStage "vendor"
  if ($WithPlaywright) {
    Step "Installing @playwright/test@$PlaywrightVersion from the locked vendor tree + Chromium headless shell into runner/vendor"
    $pwDir = Join-Path $vendorRoot "playwright"
    New-Item -ItemType Directory -Force -Path $pwDir | Out-Null
    # Security S3-11: the Playwright dependency tree is installed from a
    # committed lock file (`npm ci` verifies every package's integrity hash)
    # instead of an unlocked `npm install @playwright/test@x`, which resolved
    # transitive dependencies at build time.
    $vendorLock = Join-Path $repoRoot "crates\app\bundle\runner-vendor.lock.json"
    if (-not (Test-Path -LiteralPath $vendorLock)) {
      throw "runner vendor lock file not found: $vendorLock (regenerate it with `npm install --package-lock-only` for @playwright/test@$PlaywrightVersion and copy package-lock.json there)"
    }
    # An npm lockfile v3 stores the root project under the empty key "" in
    # "packages"; ConvertFrom-Json rejects an empty-named property (Windows
    # PowerShell 5.1 always, PowerShell 7 without -AsHashtable). Read the one
    # field we need with node, which this step already requires.
    $lockedVersion = [string](& node.exe -e "const fs=require('fs');const l=JSON.parse(fs.readFileSync(process.argv[1],'utf8'));const e=l.packages&&l.packages['node_modules/@playwright/test'];process.stdout.write((e&&e.version)||'')" $vendorLock)
    Invoke-Checked "reading the locked @playwright/test version from $vendorLock with node"
    $lockedVersion = $lockedVersion.Trim()
    if ([string]::IsNullOrWhiteSpace($lockedVersion)) { $lockedVersion = $null }
    if ($lockedVersion -ne $PlaywrightVersion) {
      throw "Playwright version mismatch: -PlaywrightVersion is $PlaywrightVersion but $vendorLock locks @playwright/test '$lockedVersion'; regenerate the lock file instead of overriding the version"
    }
    $pkgJson = '{ "name": "duyarga-runner-vendor-playwright", "private": true, "dependencies": { "@playwright/test": "' + $PlaywrightVersion + '" } }'
    [System.IO.File]::WriteAllText(
      (Join-Path $pwDir "package.json"),
      $pkgJson,
      (New-Object System.Text.UTF8Encoding($false))
    )
    Copy-Item -LiteralPath $vendorLock -Destination (Join-Path $pwDir "package-lock.json") -Force
    & npm.cmd ci --prefix $pwDir --no-audit --no-fund --omit=dev
    Invoke-Checked "npm ci (Playwright vendor)"
    $pwCli = Join-Path $pwDir "node_modules\@playwright\test\cli.js"
    if (-not (Test-Path $pwCli)) { throw "Playwright CLI not found at $pwCli after npm ci" }
    # Chromium headless shell: downloaded by Playwright's own installer. The
    # npm package pins the browser revision/build in playwright-core's
    # browsers.json, but Playwright does not publish a per-file checksum we
    # could verify here; the staged tree is recorded file-by-file in
    # runner\SHA256SUMS.txt below and in the release checksums.
    $env:PLAYWRIGHT_BROWSERS_PATH = Join-Path $vendorRoot "ms-playwright"
    & node.exe $pwCli install --only-shell chromium
    Invoke-Checked "Playwright chromium headless shell install"
    Remove-Item Env:PLAYWRIGHT_BROWSERS_PATH -ErrorAction SilentlyContinue
  } else {
    Step "Playwright vendor skipped (-WithPlaywright:`$false): installer ships the runner without vendor Playwright/Chromium"
  }

  Step "Writing the staged runner SHA-256 manifest (crates/app/bundle/runner/SHA256SUMS.txt)"
  $runnerManifest = Join-Path $runnerStage "SHA256SUMS.txt"
  $manifestCount = New-Sha256Manifest $runnerStage $runnerManifest
  Write-Host "Runner stage manifest: $manifestCount files hashed (bundled into the installer and copied to the output directory)"

  # --------------------------------------------------------- 5. Tauri NSIS build
  # ($targetDir was resolved above, before the helper binary build.)

  # $signingKey / $certBase64 / $certPassword were read in the preflight step.
  $override = @{ bundle = @{} }
  $thumbprint = $null
  $pfxPath = $null
  $overrideFile = $null

  if (-not $signingKey) {
    Write-Host "TAURI_SIGNING_PRIVATE_KEY not set: building WITHOUT updater artifacts (.sig) for this local build"
    $override.bundle["createUpdaterArtifacts"] = $false
  } else {
    Write-Host "TAURI_SIGNING_PRIVATE_KEY is set: updater artifact signatures will be produced"
  }

  try {
    if ($certBase64 -and $certPassword) {
      Step "Authenticode: importing WINDOWS_CERTIFICATE into Cert:\CurrentUser\My"
      $pfxPath = Join-Path $env:TEMP ("duyarga-cert-" + [guid]::NewGuid().ToString("N") + ".pfx")
      [System.IO.File]::WriteAllBytes($pfxPath, [Convert]::FromBase64String($certBase64))
      $secure = ConvertTo-SecureString $certPassword -AsPlainText -Force
      $cert = Import-PfxCertificate -FilePath $pfxPath -CertStoreLocation "Cert:\CurrentUser\My" -Password $secure
      $thumbprint = $cert.Thumbprint
      Write-Host "Imported certificate thumbprint: $thumbprint (removed from the store at the end of this script)"
      $override.bundle["windows"] = @{
        certificateThumbprint = $thumbprint
        digestAlgorithm       = "sha256"
        timestampUrl          = "http://timestamp.digicert.com"
      }
    } elseif ($certBase64 -or $certPassword) {
      Write-Warning "WINDOWS_CERTIFICATE and WINDOWS_CERTIFICATE_PASSWORD must both be set to sign; continuing unsigned (-DryRun only)"
    } elseif ($DryRun) {
      Write-Host "WINDOWS_CERTIFICATE not set: building UNSIGNED installer (-DryRun local test build only; never publishable)"
    } else {
      # Unreachable: the preflight step already stopped a non-dry-run build.
      throw "WINDOWS_CERTIFICATE / WINDOWS_CERTIFICATE_PASSWORD are required for a publishable build"
    }

    $overrideJson = $override | ConvertTo-Json -Depth 8
    if ($overrideJson -notmatch '"createUpdaterArtifacts"\s*:\s*false' -and -not $override.bundle.ContainsKey("windows")) {
      $overrideFile = $null
    } else {
      $overrideFile = Join-Path $env:TEMP ("duyarga-tauri-override-" + [guid]::NewGuid().ToString("N") + ".json")
      [System.IO.File]::WriteAllText($overrideFile, $overrideJson, (New-Object System.Text.UTF8Encoding($false)))
      Write-Host "Tauri config override: $overrideJson"
    }

    Step "Running Tauri build (NSIS, x64) with @tauri-apps/cli@$TauriCliVersion"
    Push-Location (Join-Path $repoRoot "crates\app")
    try {
      $npxArgs = @("-y", "@tauri-apps/cli@$TauriCliVersion", "build", "--bundles", "nsis")
      if ($overrideFile) {
        $npxArgs += @("--config", $overrideFile)
      }
      & npx.cmd @npxArgs
      Invoke-Checked "tauri build"
    } finally {
      Pop-Location
    }
  } finally {
    if ($overrideFile -and (Test-Path $overrideFile)) { Remove-Item -LiteralPath $overrideFile -Force -ErrorAction SilentlyContinue }
    if ($pfxPath -and (Test-Path $pfxPath)) { Remove-Item -LiteralPath $pfxPath -Force -ErrorAction SilentlyContinue }
    if ($thumbprint) {
      Remove-Item -LiteralPath ("Cert:\CurrentUser\My\" + $thumbprint) -Force -ErrorAction SilentlyContinue
    }
  }

  # ----------------------------------------------------------- 6. outputs/checks
  Step "Collecting build outputs"
  $releaseDir = Join-Path $targetDir "release"
  $exePath = Join-Path $releaseDir "duyarga.exe"
  $nsisDir = Join-Path $releaseDir "bundle\nsis"
  if (-not (Test-Path $exePath)) { throw "built executable not found: $exePath" }
  if (-not (Test-Path $nsisDir)) { throw "NSIS output directory not found: $nsisDir" }
  $installer = Get-ChildItem -LiteralPath $nsisDir -Filter "*-setup.exe" -File |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $installer) { throw "no NSIS installer (*-setup.exe) found in $nsisDir" }
  $sigPath = $installer.FullName + ".sig"

  # The generated NSIS script must stage runner\runner.js (bundle.resources
  # "./bundle/runner/" -> "runner/"); catch a broken resource map at build time.
  $nsisScript = Get-ChildItem -LiteralPath $releaseDir -Recurse -Filter "installer.nsi" -File -ErrorAction SilentlyContinue |
    Sort-Object LastWriteTime -Descending | Select-Object -First 1
  if (-not $nsisScript) {
    Write-Warning "generated installer.nsi not found under $releaseDir; skipping the runner resource check"
  } else {
    $nsiText = Get-Content -Raw -LiteralPath $nsisScript.FullName
    $stagedRunner = Join-Path $runnerStage "runner.js"
    if ($nsiText -notmatch [regex]::Escape($stagedRunner)) {
      throw "the generated NSIS script ($($nsisScript.FullName)) does not reference $stagedRunner; bundle.resources './bundle/runner/' -> 'runner/' is not bundled"
    }
    Write-Host "NSIS script stages runner\runner.js ($($nsisScript.FullName))"
    $vendorIndex = Join-Path $runnerStage "vendor\ms-playwright"
    if ($WithPlaywright -and -not ($nsiText -match [regex]::Escape((Join-Path $runnerStage "vendor")))) {
      throw "the generated NSIS script does not bundle runner/vendor although -WithPlaywright was requested"
    }
    if ($WithPlaywright -and (Test-Path $vendorIndex)) {
      Write-Host "Playwright vendor (npm + Chromium headless shell) is part of the bundle"
    }
    # The D service and native-messaging host must be installed next to
    # duyarga.exe ($INSTDIR\duyarga-d-service.exe, $INSTDIR\duyarga-nm-host.exe):
    # the core resolves both as siblings of its own executable.
    foreach ($binName in $helperBins) {
      $stagedBin = Join-Path $binStage $binName
      $onamePattern = '/oname=' + [regex]::Escape($binName) + '"'
      if ($nsiText -notmatch [regex]::Escape($stagedBin) -or $nsiText -notmatch $onamePattern) {
        throw "the generated NSIS script ($($nsisScript.FullName)) does not stage $binName into `$INSTDIR; bundle.resources './bundle/bin/$binName' -> '$binName' is not bundled"
      }
      Write-Host "NSIS script stages $binName into `$INSTDIR (`$oname=$binName)"
    }
  }

  $outPath = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $repoRoot $OutDir }
  New-Item -ItemType Directory -Force -Path $outPath | Out-Null
  Get-ChildItem -LiteralPath $outPath -Force | Remove-Item -Recurse -Force
  $artifacts = @($installer.FullName)
  Copy-Item -LiteralPath $installer.FullName -Destination $outPath
  if (Test-Path $sigPath) {
    Copy-Item -LiteralPath $sigPath -Destination $outPath
    $artifacts += $sigPath
  } else {
    Write-Host "No .sig produced (unsigned updater artifacts): latest.json cannot reference this build"
  }
  if (Test-Path -LiteralPath $runnerManifest) {
    $manifestOut = Join-Path $outPath "runner-SHA256SUMS.txt"
    Copy-Item -LiteralPath $runnerManifest -Destination $manifestOut -Force
    $artifacts += $manifestOut
  }
  # The two helper executables are bundled inside the installer AND published
  # as separate files so their hashes are in SHA256SUMS.txt and can be checked
  # against the installed copies (%LOCALAPPDATA%\Duyarga\<name>.exe).
  foreach ($binName in $helperBins) {
    $stagedBin = Join-Path $binStage $binName
    $binOut = Join-Path $outPath $binName
    Copy-Item -LiteralPath $stagedBin -Destination $binOut -Force
    $artifacts += $binOut
  }
  $lines = foreach ($artifact in $artifacts) {
    $hash = (Get-FileHash -LiteralPath $artifact -Algorithm SHA256).Hash.ToLowerInvariant()
    $name = Split-Path -Leaf $artifact
    "$hash  $name"
  }
  [System.IO.File]::WriteAllText((Join-Path $outPath "SHA256SUMS.txt"), (($lines -join "`n") + "`n"), (New-Object System.Text.UTF8Encoding($false)))

  if ($certBase64 -and $certPassword -and $thumbprint) {
    Step "Verifying Authenticode signature on the installer"
    $sig = Get-AuthenticodeSignature -LiteralPath (Join-Path $outPath $installer.Name)
    Write-Host "Signature status: $($sig.Status) ($($sig.SignerCertificate.Subject))"
    if ($sig.Status -ne "Valid") { throw "installer Authenticode signature is not valid: $($sig.Status)" }
  }

  Step "Done"
  Write-Host "Version:      $version"
  Write-Host "Target dir:   $targetDir"
  Write-Host "Executable:   $exePath"
  Write-Host "Installer:    $($installer.FullName)"
  if (Test-Path $sigPath) { Write-Host "Signature:    $sigPath" }
  Write-Host "Output dir:   $outPath"
  $instSize = [math]::Round($installer.Length / 1MB, 1)
  Write-Host "Installer size: $instSize MB"
  $runnerFiles = if (Test-Path $runnerStage) { Get-ChildItem -LiteralPath $runnerStage -Recurse -File | Measure-Object -Property Length -Sum } else { $null }
  if ($runnerFiles) {
    Write-Host ("Runner stage: {0} files, {1} MB" -f $runnerFiles.Count, [math]::Round($runnerFiles.Sum / 1MB, 1))
  }
  foreach ($binName in $helperBins) {
    $stagedBin = Join-Path $binStage $binName
    if (Test-Path -LiteralPath $stagedBin) {
      $binItem = Get-Item -LiteralPath $stagedBin
      $binHash = (Get-FileHash -LiteralPath $stagedBin -Algorithm SHA256).Hash.ToLowerInvariant()
      Write-Host ("Helper binary: {0} ({1} bytes, sha256 {2})" -f $binName, $binItem.Length, $binHash)
    }
  }
  Write-Host "Next: install per-user (no admin) with `"$outPath\$($installer.Name)`" on a clean Windows VM and verify"
  Write-Host "  %LOCALAPPDATA%\Duyarga\duyarga.exe + runner\runner.js (see crates/app/bundle/UPDATE.md, .team/15-packaging-plan.md 4.7)."
} catch {
  Write-Host "ERROR: $($_.Exception.Message)" -ForegroundColor Red
  exit 1
}
