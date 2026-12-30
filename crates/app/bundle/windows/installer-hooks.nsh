; Duyarga Windows NSIS installer hooks (#29).
; Included by Tauri's generated installer.nsi through
; bundle.windows.nsis.installerHooks in tauri.windows.conf.json.
;
; Scope: per-user install (bundle.windows.nsis.installMode = "currentUser"),
; no elevation for the install itself. The only elevated action is the removal
; of the D data-egress Windows service (#24) in an interactive uninstall, and
; it runs ONLY Windows system binaries by absolute path ($SYSDIR\sc.exe,
; $SYSDIR\taskkill.exe) - never an executable from the user-writable $INSTDIR
; (security S3-01).
;
; Local-data choice on uninstall (#29): Tauri's NSIS template already renders
; an uninstaller confirmation page with a localized "Delete the application
; data" checkbox (Turkish: "Uygulama verilerini sil") that is UNCHECKED by
; default (keep data) and deletes %APPDATA%\app.duyarga.desktop and
; %LOCALAPPDATA%\app.duyarga.desktop only when checked. Silent uninstalls and
; updater runs (/UPDATE) never tick it. This file therefore does NOT ask a
; second time; the uninstaller page is the data-choice UI. User project
; folders are never touched. Windows Credential Manager entries (AI keys,
; GitHub tokens) are not removed by the uninstaller (see bundle/UPDATE.md).
;
; Keep this file ASCII-only: NSIS reads included scripts as ANSI unless they
; carry a UTF-8 BOM; ASCII avoids mojibake in the installer UI.

!macro NSIS_HOOK_PREINSTALL
  ; Stop a running Duyarga before files are replaced (upgrade / reinstall).
  ; The test-runner node.exe child exits on its own when its stdin pipe closes.
  nsExec::Exec '"$SYSDIR\taskkill.exe" /IM duyarga.exe /F'
  Pop $0
  Sleep 300
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Sanity check only: the sidecar runner must be staged next to duyarga.exe
  ; (bundle.resources "./bundle/runner/" -> "runner/" in tauri.conf.json).
  ; Never abort the install.
  IfFileExists "$INSTDIR\runner\runner.js" duyarga_runner_ok
    DetailPrint "WARNING: runner\runner.js is missing from $INSTDIR; Angular test runs will report RUNNER_MISSING."
  duyarga_runner_ok:
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; 1) Stop Duyarga so no file in $INSTDIR is locked during removal.
  DetailPrint "Stopping Duyarga..."
  nsExec::Exec '"$SYSDIR\taskkill.exe" /IM duyarga.exe /F'
  Pop $0
  Sleep 300

  ; 2) D data-egress Windows service (#24). Security S3-01: the per-user
  ;    $INSTDIR is user-writable, so nothing from it is executed or elevated
  ;    during removal. Only the Windows system sc.exe is called, by absolute
  ;    path, with fixed arguments:
  ;      sc query  duyarga-d-service   -> skip when the service is not registered
  ;      sc stop   duyarga-d-service   -> best effort, no elevation
  ;      sc delete duyarga-d-service   -> removes the registration; needs an
  ;                                       elevated token, so it is retried with
  ;                                       UAC ("runas") in interactive mode.
  ;    Best effort only: a missing service, a non-zero exit or a cancelled
  ;    elevation prompt never stops the uninstall; silent uninstalls never
  ;    show a UAC prompt. No user data is deleted here.
  DetailPrint "Checking the Duyarga data-egress service..."
  nsExec::ExecToLog '"$SYSDIR\sc.exe" query duyarga-d-service'
  Pop $0
  StrCmp $0 "0" duyarga_d_service_present duyarga_d_hook_done
  duyarga_d_service_present:
    DetailPrint "Stopping the Duyarga data-egress service..."
    nsExec::ExecToLog '"$SYSDIR\sc.exe" stop duyarga-d-service'
    Pop $0
    nsExec::ExecToLog '"$SYSDIR\sc.exe" delete duyarga-d-service'
    Pop $0
    StrCmp $0 "0" duyarga_d_hook_done
    IfSilent duyarga_d_hook_done
    DetailPrint "Removing the Duyarga data-egress service requires administrator approval..."
    ExecShellWait "runas" "$SYSDIR\sc.exe" "delete duyarga-d-service" SW_HIDE
  duyarga_d_hook_done:
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Nothing to do: Tauri's uninstaller removes $INSTDIR, shortcuts, the HKCU
  ; uninstall entry and (only when the uninstaller checkbox was ticked) the app
  ; data directories. Windows Credential Manager entries are left in place
  ; (documented in bundle/UPDATE.md).
!macroend
