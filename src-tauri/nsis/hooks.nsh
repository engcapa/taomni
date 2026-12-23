; The SocksCap host owns the helper and Xray lifecycle. Its runtime is outside
; INSTDIR. The legacy application's updater releases its own active capture.

; Remove native libraries installed by pre-module versions.
!macro RemoveLegacyVoiceRuntime
  Delete "$INSTDIR\sherpa-onnx-c-api.dll"
  Delete "$INSTDIR\sherpa-onnx-cxx-api.dll"
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\onnxruntime_providers_shared.dll"
!macroend

; Use the Applications registration for Open With. APP_ASSOCIATE also
; changes the default handler for each extension, including script types.
!define TAOMNI_OPEN_WITH "Software\Classes\Applications\taomni.exe"
!macro RegisterOpenWith
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}" "FriendlyAppName" "Taomni"
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\shell\open\command" "" '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".3gp" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".7z" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".aac" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".apk" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".arw" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".avi" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".avif" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".bash" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".bat" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".bmp" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".bz2" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".c" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cbz" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cc" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cjs" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cmake" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cmd" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".conf" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".config" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cpp" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cr2" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".cs" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".css" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".csv" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".dng" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".doc" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".dockerignore" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".docm" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".docx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".drawio" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".editorconfig" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".env" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".fish" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".flac" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".flv" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".gif" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".gitattributes" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".gitignore" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".go" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".gradle" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".gz" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".h" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".heic" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".heif" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".hpp" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".htm" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".html" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".ico" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".ini" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".jar" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".java" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".jpeg" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".jpg" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".js" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".json" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".jsonc" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".jsx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".kt" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".kts" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".less" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".log" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".m" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".m4a" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".m4v" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".make" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".markdown" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".md" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mdown" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mjs" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mkv" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mm" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mov" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mp3" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mp4" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mppx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".mpx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".nef" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".odp" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".ods" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".odt" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".ogg" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".pdf" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".php" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".png" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".ppt" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".pptx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".properties" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".ps1" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".psd" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".py" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".pyi" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".rar" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".rb" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".rm" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".rmvb" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".rs" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".rtf" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".sass" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".scss" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".sh" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".sql" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".svelte" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".svg" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".swift" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".tar" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".text" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".tgz" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".tif" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".tiff" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".toml" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".ts" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".tsv" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".tsx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".txt" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".vsd" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".vsdm" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".vsdx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".vss" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".vst" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".vstx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".vue" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".wav" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".webm" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".webp" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".wmv" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".xls" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".xlsb" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".xlsm" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".xlsx" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".xml" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".xz" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".yaml" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".yml" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".zip" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".zsh" ""
  WriteRegStr SHCTX "${TAOMNI_OPEN_WITH}\SupportedTypes" ".zst" ""
!macroend

!macro NSIS_HOOK_POSTINSTALL
  !if "${PRODUCTNAME}" == "Taomni"
    !insertmacro RegisterOpenWith
    System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
  !endif
  !insertmacro RemoveLegacyVoiceRuntime
  ; The stock Tauri /P /UPDATE /R handler starts the new executable from
  ; this installer. Identify that single launch so it can use Explorer's
  ; current desktop environment even when the old app has a stale PATH.
  ${If} $UpdateMode = 1
    ClearErrors
    ${GetOptions} $CMDLINE "/R" $0
    ${IfNot} ${Errors}
      System::Call 'kernel32::GetCurrentProcessId() i.r0'
      System::Call 'kernel32::SetEnvironmentVariableW(w "TAOMNI_UPDATE_INSTALLER_PID", w r0) i'
    ${EndIf}
    ClearErrors
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  !if "${PRODUCTNAME}" == "Taomni"
    ReadRegStr $0 SHCTX "${TAOMNI_OPEN_WITH}\shell\open\command" ""
    ${If} $0 == '"$INSTDIR\${MAINBINARYNAME}.exe" "%1"'
      DeleteRegKey SHCTX "${TAOMNI_OPEN_WITH}"
      System::Call 'shell32::SHChangeNotify(i 0x08000000, i 0, p 0, p 0)'
    ${EndIf}
  !endif
  !insertmacro RemoveLegacyVoiceRuntime
  RMDir "$INSTDIR"
!macroend
