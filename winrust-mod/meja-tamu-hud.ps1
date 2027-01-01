# Meja Tamu — Lightweight Always-On-Top Status Overlay HUD for WinRust
# Designed for borderless-fullscreen gaming: does not steal focus (WS_EX_NOACTIVATE),
# low CPU/RAM, refreshes live project & server status every 3 seconds.

param(
    [string]$ProjectDir = "d:\Downloads\Production APP"
)

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

# Single-instance mutex so toggling cleanly shows/closes only one HUD
$mutexName = "Local\MejaTamuWinRustHud"
$pidFile = Join-Path $env:TEMP "meja-tamu-hud.pid"
Set-Content -Path $pidFile -Value $PID -Encoding ascii -Force

# C# subclass so the overlay NEVER steals keyboard/mouse focus from your game
$typeDef = @"
using System;
using System.Windows.Forms;

public class NoActivateForm : Form {
    protected override bool ShowWithoutActivation {
        get { return true; }
    }
    protected override CreateParams CreateParams {
        get {
            CreateParams cp = base.CreateParams;
            cp.ExStyle |= 0x08000000; // WS_EX_NOACTIVATE
            cp.ExStyle |= 0x00000080; // WS_EX_TOOLWINDOW (hide from Alt+Tab)
            cp.ExStyle |= 0x00000008; // WS_EX_TOPMOST
            return cp;
        }
    }
}
"@
Add-Type -TypeDefinition $typeDef -ReferencedAssemblies System.Windows.Forms, System.Drawing

$form = New-Object NoActivateForm
$form.Text = "Meja Tamu HUD"
$form.FormBorderStyle = [System.Windows.Forms.FormBorderStyle]::None
$form.StartPosition = [System.Windows.Forms.FormStartPosition]::Manual
$form.TopMost = $true
$form.ShowInTaskbar = $false
$form.Opacity = 0.90
$form.BackColor = [System.Drawing.Color]::FromArgb(15, 23, 42)   # Slate-900
$form.ForeColor = [System.Drawing.Color]::FromArgb(241, 245, 249)
$form.Width = 290
$form.Height = 166

# Position top-right corner with small margin
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.WorkingArea
$form.Left = $screen.Right - $form.Width - 16
$form.Top = $screen.Top + 16

# Subtle border
$form.Add_Paint({
    param($s, $e)
    $pen = New-Object System.Drawing.Pen([System.Drawing.Color]::FromArgb(51, 65, 85), 1)
    $e.Graphics.DrawRectangle($pen, 0, 0, $s.Width - 1, $s.Height - 1)
    $pen.Dispose()
})

# Drag support on header
$script:dragging = $false
$script:dragOffset = New-Object System.Drawing.Point(0, 0)

$fontTitle = New-Object System.Drawing.Font("Segoe UI", 9.5, [System.Drawing.FontStyle]::Bold)
$fontSmall = New-Object System.Drawing.Font("Segoe UI", 8.2, [System.Drawing.FontStyle]::Regular)
$fontBold  = New-Object System.Drawing.Font("Segoe UI", 8.2, [System.Drawing.FontStyle]::Bold)

$lblTitle = New-Object System.Windows.Forms.Label
$lblTitle.Text = "MEJA TAMU  •  WINRUST HUD"
$lblTitle.Font = $fontTitle
$lblTitle.ForeColor = [System.Drawing.Color]::FromArgb(56, 189, 248) # Sky-400
$lblTitle.Location = New-Object System.Drawing.Point(12, 9)
$lblTitle.Size = New-Object System.Drawing.Size(220, 20)
$lblTitle.Cursor = [System.Windows.Forms.Cursors]::SizeAll
$form.Controls.Add($lblTitle)

$btnClose = New-Object System.Windows.Forms.Label
$btnClose.Text = "×"
$btnClose.Font = New-Object System.Drawing.Font("Segoe UI", 12, [System.Drawing.FontStyle]::Bold)
$btnClose.ForeColor = [System.Drawing.Color]::FromArgb(148, 163, 184)
$btnClose.TextAlign = [System.Drawing.ContentAlignment]::MiddleCenter
$btnClose.Location = New-Object System.Drawing.Point(258, 5)
$btnClose.Size = New-Object System.Drawing.Size(24, 24)
$btnClose.Cursor = [System.Windows.Forms.Cursors]::Hand
$btnClose.Add_Click({ $form.Close() })
$form.Controls.Add($btnClose)

$lblPhase = New-Object System.Windows.Forms.Label
$lblPhase.Font = $fontBold
$lblPhase.ForeColor = [System.Drawing.Color]::FromArgb(226, 232, 240)
$lblPhase.Location = New-Object System.Drawing.Point(12, 34)
$lblPhase.Size = New-Object System.Drawing.Size(266, 18)
$lblPhase.Text = "Fase 2/5: Event & Tamu"
$form.Controls.Add($lblPhase)

$lblNext = New-Object System.Windows.Forms.Label
$lblNext.Font = $fontSmall
$lblNext.ForeColor = [System.Drawing.Color]::FromArgb(148, 163, 184)
$lblNext.Location = New-Object System.Drawing.Point(12, 52)
$lblNext.Size = New-Object System.Drawing.Size(266, 16)
$lblNext.Text = "Berikutnya: Fase 3 (Venue & Denah)"
$form.Controls.Add($lblNext)

$lblStats = New-Object System.Windows.Forms.Label
$lblStats.Font = $fontSmall
$lblStats.ForeColor = [System.Drawing.Color]::FromArgb(203, 213, 225)
$lblStats.Location = New-Object System.Drawing.Point(12, 74)
$lblStats.Size = New-Object System.Drawing.Size(266, 18)
$lblStats.Text = "Memuat status file..."
$form.Controls.Add($lblStats)

$lblServers = New-Object System.Windows.Forms.Label
$lblServers.Font = $fontBold
$lblServers.ForeColor = [System.Drawing.Color]::FromArgb(134, 239, 172)
$lblServers.Location = New-Object System.Drawing.Point(12, 94)
$lblServers.Size = New-Object System.Drawing.Size(266, 18)
$lblServers.Text = "Web: ...  |  API: ..."
$form.Controls.Add($lblServers)

$lblTime = New-Object System.Windows.Forms.Label
$lblTime.Font = $fontSmall
$lblTime.ForeColor = [System.Drawing.Color]::FromArgb(100, 116, 139)
$lblTime.Location = New-Object System.Drawing.Point(12, 114)
$lblTime.Size = New-Object System.Drawing.Size(266, 16)
$lblTime.Text = ""
$form.Controls.Add($lblTime)

function Make-ChipButton($text, $x, $width, $onClick) {
    $b = New-Object System.Windows.Forms.Button
    $b.Text = $text
    $b.Font = $fontSmall
    $b.FlatStyle = [System.Windows.Forms.FlatStyle]::Flat
    $b.FlatAppearance.BorderColor = [System.Drawing.Color]::FromArgb(51, 65, 85)
    $b.FlatAppearance.BorderSize = 1
    $b.BackColor = [System.Drawing.Color]::FromArgb(30, 41, 59)
    $b.ForeColor = [System.Drawing.Color]::FromArgb(226, 232, 240)
    $b.Location = New-Object System.Drawing.Point($x, 134)
    $b.Size = New-Object System.Drawing.Size($width, 23)
    $b.Cursor = [System.Windows.Forms.Cursors]::Hand
    $b.Add_Click($onClick)
    return $b
}

$form.Controls.Add((Make-ChipButton "Buka Web" 12 82 { Start-Process "http://localhost:5173" }))
$form.Controls.Add((Make-ChipButton "Folder" 100 68 { Start-Process explorer.exe "`"$ProjectDir`"" }))
$btnOpacity = Make-ChipButton "Transparan" 174 104 {
    if ($form.Opacity -gt 0.7) { $form.Opacity = 0.55 } else { $form.Opacity = 0.90 }
}
$form.Controls.Add($btnOpacity)

# Attach drag handlers to form & title label
foreach ($ctrl in @($form, $lblTitle)) {
    $ctrl.Add_MouseDown({
        param($s, $e)
        if ($e.Button -eq [System.Windows.Forms.MouseButtons]::Left) {
            $script:dragging = $true
            $script:dragOffset = New-Object System.Drawing.Point($e.X, $e.Y)
        }
    })
    $ctrl.Add_MouseMove({
        param($s, $e)
        if ($script:dragging) {
            $pos = [System.Windows.Forms.Cursor]::Position
            $form.Location = New-Object System.Drawing.Point(($pos.X - $script:dragOffset.X), ($pos.Y - $script:dragOffset.Y))
        }
    })
    $ctrl.Add_MouseUp({ $script:dragging = $false })
}

function Test-LocalPort([int]$Port) {
    $client = New-Object System.Net.Sockets.TcpClient
    try {
        $iar = $client.BeginConnect("127.0.0.1", $Port, $null, $null)
        if ($iar.AsyncWaitHandle.WaitOne(80, $false) -and $client.Connected) {
            $client.EndConnect($iar)
            return $true
        }
        return $false
    } catch {
        return $false
    } finally {
        $client.Close()
    }
}

$updateStatus = {
    $distOk = Test-Path (Join-Path $ProjectDir "frontend\dist\index.html")
    $rsCount = (Get-ChildItem (Join-Path $ProjectDir "backend\src") -Recurse -Filter "*.rs" -ErrorAction SilentlyContinue | Measure-Object).Count
    $vueCount = (Get-ChildItem (Join-Path $ProjectDir "frontend\src") -Recurse -Filter "*.vue" -ErrorAction SilentlyContinue | Measure-Object).Count
    $distLabel = if ($distOk) { "Build OK" } else { "Belum" }
    $lblStats.Text = "Rust: $rsCount file  •  Vue: $vueCount file  •  $distLabel"

    $webOn = Test-LocalPort 5173
    $apiOn = Test-LocalPort 8080
    $webTxt = if ($webOn) { "ON" } else { "OFF" }
    $apiTxt = if ($apiOn) { "ON" } else { "OFF" }
    $lblServers.Text = "Web :5173 [$webTxt]   |   API :8080 [$apiTxt]"
    if ($webOn -and $apiOn) {
        $lblServers.ForeColor = [System.Drawing.Color]::FromArgb(134, 239, 172)
    } elseif ($webOn -or $apiOn) {
        $lblServers.ForeColor = [System.Drawing.Color]::FromArgb(253, 224, 71)
    } else {
        $lblServers.ForeColor = [System.Drawing.Color]::FromArgb(248, 113, 113)
    }

    $lblTime.Text = "Update: $(Get-Date -Format 'HH:mm:ss')  •  Drag judul untuk geser"
}

$timer = New-Object System.Windows.Forms.Timer
$timer.Interval = 3000
$timer.Add_Tick($updateStatus)

$form.Add_Shown({
    & $updateStatus
    $timer.Start()
})

$form.Add_FormClosing({
    $timer.Stop()
    Remove-Item $pidFile -ErrorAction SilentlyContinue
})

[System.Windows.Forms.Application]::Run($form)
