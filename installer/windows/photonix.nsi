; Photonix Windows installer (NSIS)
Unicode true

!include "MUI2.nsh"
!include "nsDialogs.nsh"
!include "FileFunc.nsh"
!insertmacro GetSize

!ifndef PRODUCT_VERSION
  !define PRODUCT_VERSION "0.1.0"
!endif
!ifndef STAGING_DIR
  !define STAGING_DIR "dist\installer-staging"
!endif
!ifndef OUT_DIR
  !define OUT_DIR "dist"
!endif

Var ContextMenuCheckbox

Name "Photonix ${PRODUCT_VERSION}"
OutFile "${OUT_DIR}\Photonix-setup-${PRODUCT_VERSION}-win64.exe"
InstallDir "$LOCALAPPDATA\Photonix"
RequestExecutionLevel user

!define MUI_ICON "..\..\crates\photonix\assets\app-icon.ico"
!define MUI_UNICON "..\..\crates\photonix\assets\app-icon.ico"

!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES

; Finish page settings: run app, desktop shortcut, context menu (all checked by default)
!define MUI_FINISHPAGE_RUN "$INSTDIR\photonix.exe"
!define MUI_FINISHPAGE_RUN_CHECKED
!define MUI_FINISHPAGE_SHOWREADME ""
!define MUI_FINISHPAGE_SHOWREADME_CHECKED
!define MUI_FINISHPAGE_SHOWREADME_TEXT "$(DESC_CreateDesktopShortcut)"
!define MUI_FINISHPAGE_SHOWREADME_FUNCTION CreateDesktopShortcut

!define MUI_PAGE_CUSTOMFUNCTION_SHOW FinishPageShow
!define MUI_PAGE_CUSTOMFUNCTION_LEAVE FinishPageLeave
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "SimpChinese"
!insertmacro MUI_LANGUAGE "TradChinese"
!insertmacro MUI_LANGUAGE "Japanese"
!insertmacro MUI_LANGUAGE "English"
!insertmacro MUI_LANGUAGE "Spanish"
!insertmacro MUI_LANGUAGE "French"
!insertmacro MUI_LANGUAGE "German"
!insertmacro MUI_LANGUAGE "Korean"
!insertmacro MUI_LANGUAGE "PortugueseBR"
!insertmacro MUI_LANGUAGE "Russian"

LangString DESC_CreateDesktopShortcut ${LANG_SIMPCHINESE} "在桌面添加图标"
LangString DESC_CreateDesktopShortcut ${LANG_TRADCHINESE} "在桌面新增圖示"
LangString DESC_CreateDesktopShortcut ${LANG_JAPANESE} "デスクトップにショートカットを作成"
LangString DESC_CreateDesktopShortcut ${LANG_ENGLISH} "Create desktop shortcut"
LangString DESC_CreateDesktopShortcut ${LANG_SPANISH} "Crear acceso directo en el escritorio"
LangString DESC_CreateDesktopShortcut ${LANG_FRENCH} "Créer un raccourci sur le bureau"
LangString DESC_CreateDesktopShortcut ${LANG_GERMAN} "Desktop-Verknüpfung erstellen"
LangString DESC_CreateDesktopShortcut ${LANG_KOREAN} "바탕 화면에 바로 가기 만들기"
LangString DESC_CreateDesktopShortcut ${LANG_PORTUGUESEBR} "Criar atalho na área de trabalho"
LangString DESC_CreateDesktopShortcut ${LANG_RUSSIAN} "Создать ярлык на рабочем столе"

LangString DESC_ContextMenu ${LANG_SIMPCHINESE} "添加到系统右键菜单（Edit with Photonix）"
LangString DESC_ContextMenu ${LANG_TRADCHINESE} "加入系統右鍵選單（Edit with Photonix）"
LangString DESC_ContextMenu ${LANG_JAPANESE} "システムのコンテキストメニューに追加（Edit with Photonix）"
LangString DESC_ContextMenu ${LANG_ENGLISH} "Add to system context menu (Edit with Photonix)"
LangString DESC_ContextMenu ${LANG_SPANISH} "Añadir al menú contextual (Edit with Photonix)"
LangString DESC_ContextMenu ${LANG_FRENCH} "Ajouter au menu contextuel (Edit with Photonix)"
LangString DESC_ContextMenu ${LANG_GERMAN} "Zum Kontextmenü hinzufügen (Edit with Photonix)"
LangString DESC_ContextMenu ${LANG_KOREAN} "시스템 컨텍스트 메뉴에 추가 (Edit with Photonix)"
LangString DESC_ContextMenu ${LANG_PORTUGUESEBR} "Adicionar ao menu de contexto (Edit with Photonix)"
LangString DESC_ContextMenu ${LANG_RUSSIAN} "Добавить в контекстное меню (Edit with Photonix)"

LangString DESC_MenuEditWithPhotonix ${LANG_SIMPCHINESE} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_TRADCHINESE} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_JAPANESE} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_ENGLISH} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_SPANISH} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_FRENCH} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_GERMAN} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_KOREAN} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_PORTUGUESEBR} "Edit with Photonix"
LangString DESC_MenuEditWithPhotonix ${LANG_RUSSIAN} "Edit with Photonix"

LangString DESC_MenuOpenWithPhotonix ${LANG_SIMPCHINESE} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_TRADCHINESE} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_JAPANESE} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_ENGLISH} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_SPANISH} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_FRENCH} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_GERMAN} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_KOREAN} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_PORTUGUESEBR} "Open with Photonix"
LangString DESC_MenuOpenWithPhotonix ${LANG_RUSSIAN} "Open with Photonix"

LangString DESC_MarkdownDocument ${LANG_SIMPCHINESE} "Markdown 文档"
LangString DESC_MarkdownDocument ${LANG_TRADCHINESE} "Markdown 文件"
LangString DESC_MarkdownDocument ${LANG_JAPANESE} "Markdown ドキュメント"
LangString DESC_MarkdownDocument ${LANG_ENGLISH} "Markdown Document"
LangString DESC_MarkdownDocument ${LANG_SPANISH} "Documento Markdown"
LangString DESC_MarkdownDocument ${LANG_FRENCH} "Document Markdown"
LangString DESC_MarkdownDocument ${LANG_GERMAN} "Markdown-Dokument"
LangString DESC_MarkdownDocument ${LANG_KOREAN} "Markdown 문서"
LangString DESC_MarkdownDocument ${LANG_PORTUGUESEBR} "Documento Markdown"
LangString DESC_MarkdownDocument ${LANG_RUSSIAN} "Документ Markdown"

LangString DESC_TextDocument ${LANG_SIMPCHINESE} "文本文档"
LangString DESC_TextDocument ${LANG_TRADCHINESE} "文字文件"
LangString DESC_TextDocument ${LANG_JAPANESE} "テキスト ドキュメント"
LangString DESC_TextDocument ${LANG_ENGLISH} "Text Document"
LangString DESC_TextDocument ${LANG_SPANISH} "Documento de texto"
LangString DESC_TextDocument ${LANG_FRENCH} "Document texte"
LangString DESC_TextDocument ${LANG_GERMAN} "Textdokument"
LangString DESC_TextDocument ${LANG_KOREAN} "텍스트 문서"
LangString DESC_TextDocument ${LANG_PORTUGUESEBR} "Documento de texto"
LangString DESC_TextDocument ${LANG_RUSSIAN} "Текстовый документ"

Section "Photonix" SecMain
  SetShellVarContext current
  ; Ensure running instance is closed so files are not locked during installation/upgrade
  nsExec::Exec 'taskkill /F /IM photonix.exe /T'
  nsExec::Exec 'taskkill /F /IM photonix-update-helper.exe /T'
  Sleep 500

  SetOutPath "$INSTDIR"
  File /r "${STAGING_DIR}\*.*"
  CreateDirectory "$SMPROGRAMS\Photonix"
  CreateShortCut "$SMPROGRAMS\Photonix\Photonix.lnk" "$INSTDIR\photonix.exe"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  ; Add/Remove Programs (Installed Apps) registration
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "DisplayName" "Photonix"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "DisplayIcon" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "DisplayVersion" "${PRODUCT_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "Publisher" "NexusTools"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "UninstallString" "$INSTDIR\Uninstall.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "URLInfoAbout" "https://github.com/nexus-tools-tech/photonix"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "HelpLink" "https://github.com/nexus-tools-tech/photonix"
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "NoModify" 1
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix" "EstimatedSize" "$0"

  ; Per-user file associations
  WriteRegStr HKCU "Software\Classes\.md" "" "Photonix.Markdown"
  WriteRegStr HKCU "Software\Classes\Photonix.Markdown" "" "$(DESC_MarkdownDocument)"
  WriteRegStr HKCU "Software\Classes\Photonix.Markdown\DefaultIcon" "" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Classes\Photonix.Markdown\shell\open\command" "" '"$INSTDIR\photonix.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.md\OpenWithProgids" "Photonix.Markdown" ""

  WriteRegStr HKCU "Software\Classes\.txt" "" "Photonix.Text"
  WriteRegStr HKCU "Software\Classes\Photonix.Text" "" "$(DESC_TextDocument)"
  WriteRegStr HKCU "Software\Classes\Photonix.Text\DefaultIcon" "" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Classes\Photonix.Text\shell\open\command" "" '"$INSTDIR\photonix.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\.txt\OpenWithProgids" "Photonix.Text" ""

  ; Applications registration for "Open with" and Windows Shell integration
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe" "FriendlyAppName" "Photonix"
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\DefaultIcon" "" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\shell\open\command" "" '"$INSTDIR\photonix.exe" "%1"'
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".txt" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".md" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".markdown" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".json" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".log" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".rs" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".js" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".ts" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".py" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".toml" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".yaml" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".yml" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".c" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".cpp" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".h" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".html" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".css" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".sh" ""
  WriteRegStr HKCU "Software\Classes\Applications\photonix.exe\SupportedTypes" ".bat" ""

  ; Register OpenWithProgids across common editable text/code types
  WriteRegStr HKCU "Software\Classes\.json\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.log\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.rs\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.js\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.ts\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.py\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.toml\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.yaml\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.yml\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.c\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.cpp\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.h\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.html\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.css\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.sh\OpenWithProgids" "Photonix.Text" ""
  WriteRegStr HKCU "Software\Classes\.bat\OpenWithProgids" "Photonix.Text" ""

  ; photonix:// URL protocol (desktop login)
  WriteRegStr HKCU "Software\Classes\photonix" "" "URL:Photonix Protocol"
  WriteRegStr HKCU "Software\Classes\photonix" "URL Protocol" ""
  WriteRegStr HKCU "Software\Classes\photonix\DefaultIcon" "" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Classes\photonix\shell\open\command" "" '"$INSTDIR\photonix.exe" "%1"'

  ; Register context menu automatically in silent mode; interactive mode uses Finish page checkbox
  ${If} ${Silent}
    Call RegisterContextMenu
  ${EndIf}
SectionEnd

!macro RemoveContextMenu
  ; Unregister Windows 11 context menu package
  nsExec::Exec `powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -Command "try { Get-AppxPackage -Name Photonix | Remove-AppxPackage -ErrorAction SilentlyContinue } catch {}"`

  ; Delete legacy & COM context menu keys
  DeleteRegKey HKCU "Software\Classes\*\shell\Photonix"
  DeleteRegKey HKCU "Software\Classes\Directory\shell\Photonix"
  DeleteRegKey HKCU "Software\Classes\Directory\Background\shell\Photonix"
  DeleteRegKey HKCU "Software\Classes\CLSID\{ae6071cf-bf0f-4ad0-a94b-59aa85815c9e}"
!macroend

Section "Uninstall"
  SetShellVarContext current
  ; Ensure running instance is closed so files are not locked during uninstallation
  nsExec::Exec 'taskkill /F /IM photonix.exe /T'
  nsExec::Exec 'taskkill /F /IM photonix-update-helper.exe /T'
  Sleep 500

  !insertmacro RemoveContextMenu
  DeleteRegKey HKCU "Software\Classes\Applications\photonix.exe"
  DeleteRegKey HKCU "Software\Classes\Photonix.Markdown"
  DeleteRegKey HKCU "Software\Classes\Photonix.Text"
  DeleteRegKey HKCU "Software\Classes\photonix"
  DeleteRegValue HKCU "Software\Classes\.md" ""
  DeleteRegValue HKCU "Software\Classes\.txt" ""
  DeleteRegValue HKCU "Software\Classes\.md\OpenWithProgids" "Photonix.Markdown"
  DeleteRegValue HKCU "Software\Classes\.txt\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.json\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.log\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.rs\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.js\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.ts\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.py\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.toml\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.yaml\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.yml\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.c\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.cpp\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.h\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.html\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.css\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.sh\OpenWithProgids" "Photonix.Text"
  DeleteRegValue HKCU "Software\Classes\.bat\OpenWithProgids" "Photonix.Text"
  Delete "$DESKTOP\Photonix.lnk"
  Delete "$SMPROGRAMS\Photonix\Photonix.lnk"
  RMDir "$SMPROGRAMS\Photonix"
  RMDir /r "$INSTDIR"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\Photonix"
SectionEnd

Function CreateDesktopShortcut
  CreateShortCut "$DESKTOP\Photonix.lnk" "$INSTDIR\photonix.exe"
FunctionEnd

Function FinishPageShow
  ${NSD_CreateCheckbox} 120u 130u 195u 10u "$(DESC_ContextMenu)"
  Pop $ContextMenuCheckbox
  SetCtlColors $ContextMenuCheckbox "" "${MUI_BGCOLOR}"
  SendMessage $ContextMenuCheckbox ${BM_SETCHECK} ${BST_CHECKED} 0
FunctionEnd

Function FinishPageLeave
  ${NSD_GetState} $ContextMenuCheckbox $0
  ${If} $0 == ${BST_CHECKED}
    Call RegisterContextMenu
  ${Else}
    !insertmacro RemoveContextMenu
  ${EndIf}
FunctionEnd

Function RegisterContextMenu
  ; File context menu (Edit with Photonix) - matching Notepad++
  WriteRegStr HKCU "Software\Classes\*\shell\Photonix" "" "$(DESC_MenuEditWithPhotonix)"
  WriteRegStr HKCU "Software\Classes\*\shell\Photonix" "MUIVerb" "$(DESC_MenuEditWithPhotonix)"
  WriteRegStr HKCU "Software\Classes\*\shell\Photonix" "Icon" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Classes\*\shell\Photonix\command" "" '"$INSTDIR\photonix.exe" "%1"'

  ; Directory context menu (Open with Photonix)
  WriteRegStr HKCU "Software\Classes\Directory\shell\Photonix" "" "$(DESC_MenuOpenWithPhotonix)"
  WriteRegStr HKCU "Software\Classes\Directory\shell\Photonix" "MUIVerb" "$(DESC_MenuOpenWithPhotonix)"
  WriteRegStr HKCU "Software\Classes\Directory\shell\Photonix" "Icon" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Classes\Directory\shell\Photonix\command" "" '"$INSTDIR\photonix.exe" "%1"'

  ; Directory background context menu (Open with Photonix)
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\Photonix" "" "$(DESC_MenuOpenWithPhotonix)"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\Photonix" "MUIVerb" "$(DESC_MenuOpenWithPhotonix)"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\Photonix" "Icon" "$INSTDIR\photonix.exe,0"
  WriteRegStr HKCU "Software\Classes\Directory\Background\shell\Photonix\command" "" '"$INSTDIR\photonix.exe" "%V"'

  ; Register Windows 11 context menu sparse package if present
  nsExec::Exec `powershell.exe -NoProfile -NonInteractive -WindowStyle Hidden -Command "if (Test-Path '$INSTDIR\appx\photonix_explorer_command.appx') { try { Add-AppxPackage -Path '$INSTDIR\appx\photonix_explorer_command.appx' -ExternalLocation '$INSTDIR' -ErrorAction SilentlyContinue } catch {} }"`
FunctionEnd


