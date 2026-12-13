; Nimble Browser NSIS installer & uninstaller hooks (included by Tauri's installer.nsi).
;
; Keep this file ASCII-only and guard all data-removal logic with `$UpdateMode <> 1`
; so passive/silent in-app updates never wipe user browsing profiles or preferences.

!macro NSIS_HOOK_POSTINSTALL
  ; Populate silent uninstall command alongside UninstallString for Windows
  ; Settings -> Apps -> Installed apps and Control Panel -> Programs and Features.
  WriteRegStr SHCTX "${UNINSTKEY}" "QuietUninstallString" "$\"$INSTDIR\uninstall.exe$\" /S"

  ; Remove any prior script/portable Control Panel entries so Control Panel never
  ; shows duplicate "Nimble" rows after installing the official Windows installer.
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble-Local"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\NimbleBrowser"

  ; Register Nimble as a Windows web browser so it appears in
  ; Settings -> Apps -> Default apps.
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble" "" "Nimble"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\""
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities" "ApplicationName" "Nimble"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities" "ApplicationDescription" "Nimble - Lightweight personal desktop browser"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities" "ApplicationIcon" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities\Startmenu" "StartMenuInternet" "Nimble"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities\URLAssociations" "http" "NimbleHTML"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities\URLAssociations" "https" "NimbleHTML"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities\FileAssociations" ".htm" "NimbleHTML"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities\FileAssociations" ".html" "NimbleHTML"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities\FileAssociations" ".xhtml" "NimbleHTML"
  WriteRegStr HKCU "Software\Clients\StartMenuInternet\Nimble\Capabilities\FileAssociations" ".pdf" "NimbleHTML"
  WriteRegStr HKCU "Software\RegisteredApplications" "Nimble" "Software\Clients\StartMenuInternet\Nimble\Capabilities"

  WriteRegStr HKCU "Software\Classes\NimbleHTML" "" "Nimble HTML Document"
  WriteRegStr HKCU "Software\Classes\NimbleHTML\DefaultIcon" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\",0"
  WriteRegStr HKCU "Software\Classes\NimbleHTML\shell\open\command" "" "$\"$INSTDIR\${MAINBINARYNAME}.exe$\" $\"%1$\""
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; Gracefully close running Nimble instances before Tauri's Restart Manager runs.
  nsExec::Exec 'taskkill /IM "${MAINBINARYNAME}.exe" /T /F'
  Pop $0
  Sleep 250
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Never wipe local Nimble profiles or preferences during an in-app update.
  ${If} $UpdateMode <> 1
    SetShellVarContext current

    ; Remove Default Apps browser registration.
    DeleteRegValue HKCU "Software\RegisteredApplications" "Nimble"
    DeleteRegKey HKCU "Software\Clients\StartMenuInternet\Nimble"
    DeleteRegKey HKCU "Software\Classes\NimbleHTML"

    ; When the user checked "Delete app data" (or passed /DELETEAPPDATA), also
    ; purge Nimble's local browsing profile, preferences, and caches.
    ${If} $DeleteAppDataCheckboxState = 1
      RMDir /r "$APPDATA\io.github.itzevhyx.nimble"
      RMDir /r "$LOCALAPPDATA\io.github.itzevhyx.nimble"
      RMDir "$INSTDIR"
    ${EndIf}

    ; Clean up any stale script-install Control Panel entries if local binary is gone.
    ${IfNot} ${FileExists} "$PROFILE\.local\bin\nimble.exe"
      DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Nimble-Local"
      DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\NimbleBrowser"
    ${EndIf}
  ${EndIf}
!macroend
