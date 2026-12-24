; What Tauri's Windows installer does not clean up on its own.

; 0.5.0 installed a separate agent server. Closing it first lets the delete
; through; an agent may have it running.
!macro NSIS_HOOK_PREINSTALL
  ${If} ${FileExists} "$INSTDIR\maleficium-mcp.exe"
    !insertmacro CheckIfAppIsRunning "$INSTDIR\maleficium-mcp.exe" "${PRODUCTNAME}"
    Delete "$INSTDIR\maleficium-mcp.exe"
  ${EndIf}
!macroend

; Cached TeX files can have paths past 260 characters, which only a \\?\ path
; reaches. The installer's own delete leaves them.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RMDir /r "\\?\$LOCALAPPDATA\${BUNDLEID}"
    RMDir /r "\\?\$APPDATA\${BUNDLEID}"
  ${EndIf}
!macroend
