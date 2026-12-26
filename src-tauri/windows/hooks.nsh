; What Tauri's Windows installer does not clean up on its own.

; 0.5.0 installed a separate agent server, and an agent may have it running.
; This runs last and asks nothing: by now the installer may have uninstalled
; 0.5.0, so stopping here would leave no version. What cannot be closed stays.
!macro NSIS_HOOK_POSTINSTALL
  ${If} ${FileExists} "$INSTDIR\maleficium-mcp.exe"
    !insertmacro RestartManager_StartSession $RestartManagerSession
    ${If} $RestartManagerSession != ""
      !insertmacro RestartManager_RegisterFile $RestartManagerSession "$INSTDIR\maleficium-mcp.exe"
      !insertmacro RestartManager_Shutdown $RestartManagerSession
      !insertmacro RestartManager_EndSession $RestartManagerSession
    ${EndIf}
    Delete "$INSTDIR\maleficium-mcp.exe"
  ${EndIf}
!macroend

; The TeX files 0.5.0 cached can have paths past 260 characters, which only a
; \\?\ path reaches. The installer's own delete leaves them.
!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $DeleteAppDataCheckboxState = 1
  ${AndIf} $UpdateMode <> 1
    RMDir /r "\\?\$LOCALAPPDATA\${BUNDLEID}"
    RMDir /r "\\?\$APPDATA\${BUNDLEID}"
  ${EndIf}
!macroend
