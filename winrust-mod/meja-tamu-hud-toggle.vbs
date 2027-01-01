Option Explicit

' Toggle Meja Tamu HUD cleanly without flashing a console window.
Dim fso, shell, pidFile, hudScript, pidText, cmd
Set fso = CreateObject("Scripting.FileSystemObject")
Set shell = CreateObject("WScript.Shell")

pidFile = shell.ExpandEnvironmentStrings("%TEMP%") & "\meja-tamu-hud.pid"
hudScript = "d:\Downloads\Production APP\winrust-mod\meja-tamu-hud.ps1"

If fso.FileExists(pidFile) Then
    On Error Resume Next
    pidText = Trim(fso.OpenTextFile(pidFile, 1).ReadAll)
    fso.DeleteFile pidFile, True
    On Error GoTo 0
    If IsNumeric(pidText) Then
        shell.Run "taskkill /PID " & pidText & " /F /T", 0, True
        WScript.Quit 0
    End If
End If

cmd = "powershell.exe -NoProfile -ExecutionPolicy Bypass -WindowStyle Hidden -File """ & hudScript & """"
shell.Run cmd, 0, False
