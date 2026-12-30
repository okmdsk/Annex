<#
.SYNOPSIS
  One-command installer / updater for Annex Windows 11 Pro host.
  - Installs Virtual Display Driver (if missing)
  - Adds iPad Air 11-inch (M4) resolutions to vdd_settings.xml and restarts VDD
  - Adds Windows Defender Firewall rules (TCP 9876 / UDP 9877, Private profile)
  - Installs Apple Devices via winget for USB-C wired mode (if missing)
  - Downloads annex-host.exe from GitHub Releases (with SHA-256 verification) or copies -LocalExe
  - Registers a Start Menu shortcut (and optional Startup shortcut with -AutoStart)

.EXAMPLE
  irm https://raw.githubusercontent.com/okmdsk/Annex/main/scripts/install.ps1 | iex

.EXAMPLE
  .\scripts\install.ps1 -AutoStart
  .\scripts\install.ps1 -LocalExe .\windows-host\target\release\annex-host.exe
#>
[CmdletBinding()]
param(
    [string]$Repo = "okmdsk/Annex",
    [string]$Branch = "main",
    [string]$Version = "latest",
    [string]$LocalExe = "",
    [string]$InstallDir = "",
    [string]$VddDir = "C:\VirtualDisplayDriver",
    [int]$Port = 9876,
    [int]$DiscoveryPort = 9877,
    [switch]$AutoStart,
    [switch]$SkipVdd,
    [switch]$SkipAppleDevices,
    [switch]$SkipFirewall,
    [ValidateSet("", "en", "ja")]
    [string]$Lang = "",
    [string]$StartMenuDir = "",
    [string]$StartupDir = "",
    [switch]$ElevatedChild
)

$ErrorActionPreference = "Stop"

try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
} catch {
}

try {
    [Console]::OutputEncoding = [System.Text.Encoding]::UTF8
} catch {
}

function ConvertTo-BoolEnv {
    param([string]$Value)
    if ([string]::IsNullOrWhiteSpace($Value)) {
        return $false
    }
    $n = $Value.Trim().ToLowerInvariant()
    return ($n -eq "1" -or $n -eq "true" -or $n -eq "yes")
}

# Environment variable overrides (useful with: irm ... | iex)
if (-not $PSBoundParameters.ContainsKey("Repo") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_REPO)) {
    $Repo = $env:ANNEX_REPO.Trim()
}
if (-not $PSBoundParameters.ContainsKey("Branch") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_BRANCH)) {
    $Branch = $env:ANNEX_BRANCH.Trim()
}
if (-not $PSBoundParameters.ContainsKey("Version") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_VERSION)) {
    $Version = $env:ANNEX_VERSION.Trim()
}
if (-not $PSBoundParameters.ContainsKey("LocalExe") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_LOCAL_EXE)) {
    $LocalExe = $env:ANNEX_LOCAL_EXE.Trim()
}
if (-not $PSBoundParameters.ContainsKey("InstallDir") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_INSTALL_DIR)) {
    $InstallDir = $env:ANNEX_INSTALL_DIR.Trim()
}
if (-not $PSBoundParameters.ContainsKey("VddDir") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_VDD_DIR)) {
    $VddDir = $env:ANNEX_VDD_DIR.Trim()
}
if (-not $PSBoundParameters.ContainsKey("Lang") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_LANG)) {
    $envLang = $env:ANNEX_LANG.Trim().ToLowerInvariant()
    if ($envLang -eq "en" -or $envLang -eq "ja") {
        $Lang = $envLang
    }
}
if (-not $PSBoundParameters.ContainsKey("AutoStart") -and (ConvertTo-BoolEnv $env:ANNEX_AUTO_START)) {
    $AutoStart = $true
}
if (-not $PSBoundParameters.ContainsKey("SkipVdd") -and (ConvertTo-BoolEnv $env:ANNEX_SKIP_VDD)) {
    $SkipVdd = $true
}
if (-not $PSBoundParameters.ContainsKey("SkipAppleDevices") -and (ConvertTo-BoolEnv $env:ANNEX_SKIP_APPLE_DEVICES)) {
    $SkipAppleDevices = $true
}
if (-not $PSBoundParameters.ContainsKey("SkipFirewall") -and (ConvertTo-BoolEnv $env:ANNEX_SKIP_FIREWALL)) {
    $SkipFirewall = $true
}

# Built-in ASCII English message table (Japanese overrides loaded from scripts/i18n/ja.json)
$script:Messages = @{
    "title"                    = "=== Annex Windows 11 Pro Installer ==="
    "press_enter"              = "Press Enter to exit"
    "elevating"                = "Restarting with Administrator privileges (please accept the UAC prompt)..."
    "elevate_failed"           = "Failed to elevate privileges: {0}"
    "local_exe_missing"        = "Specified local executable was not found: {0}"
    "install_failed"           = "ERROR: Installation failed: {0}"
    "step_vdd"                 = "[1/6] Checking Virtual Display Driver..."
    "vdd_skipped"              = "[SKIP] Skipping Virtual Display Driver install and configuration."
    "vdd_already_installed"    = "[OK] Virtual Display Driver is already installed."
    "vdd_downloading"          = "Fetching latest Virtual Display Driver release..."
    "vdd_running_installer"    = "Running Virtual Display Driver installer: {0}"
    "vdd_installer_exit"       = "[WARN] Virtual Display Driver installer exited with code {0}."
    "vdd_install_failed"       = "[WARN] Automatic Virtual Display Driver install failed: {0}"
    "vdd_manual_hint"          = "  To install manually, visit: https://github.com/VirtualDrivers/Virtual-Display-Driver/releases"
    "vdd_no_asset"             = "No suitable x64 .exe installer asset was found in the latest release."
    "step_vdd_config"          = "[2/6] Configuring iPad Air 11-inch (M4) resolutions..."
    "vdd_dir_missing"          = "[WARN] Virtual Display Driver folder not found: {0}"
    "vdd_dir_missing_hint"     = "  Install Virtual Display Driver and re-run this script."
    "vdd_template_written"     = "[OK] Installed template config: {0}"
    "vdd_backup_created"       = "[OK] Backed up existing config: {0}"
    "vdd_res_added"            = "  + Added resolution: {0}x{1}@{2}Hz ({3})"
    "vdd_res_saved"            = "[OK] Added {0} resolution(s) to {1}."
    "vdd_res_all_present"      = "[OK] All iPad Air 11-inch (M4) resolutions are already configured."
    "vdd_restarting"           = "Restarting VDD device: {0} ({1})"
    "vdd_restarted"            = "[OK] Restarted: {0}"
    "vdd_restart_failed"       = "[WARN] Failed to restart device: {0}. Disable and re-enable it manually in Device Manager."
    "vdd_device_missing"       = "[WARN] No Virtual Display Driver device found in Display class. Check installation status."
    "step_firewall"            = "[3/6] Configuring Windows Defender Firewall rules..."
    "fw_skipped"               = "[SKIP] Skipping Windows Defender Firewall configuration."
    "fw_added"                 = "[OK] Added: {0} ({1} {2}, Private)"
    "fw_exists"                = "[OK] Exists: {0}"
    "step_apple"               = "[4/6] Checking USB-C wired mode (Apple Devices / Apple Mobile Device Service)..."
    "apple_skipped"            = "[SKIP] Skipping Apple Devices check and install."
    "apple_already_ok"         = "[OK] Apple Mobile Device Service / usbmuxd (127.0.0.1:27015) is ready."
    "apple_installing"         = "Installing Apple Devices from Microsoft Store via winget..."
    "apple_winget_missing"     = "[WARN] winget was not found, cannot install Apple Devices automatically."
    "apple_winget_failed"      = "[WARN] Apple Devices install exited with code {0}."
    "apple_manual_hint"        = "  Please install 'Apple Devices' from the Microsoft Store or desktop iTunes manually."
    "apple_starting_service"   = "Starting Apple Mobile Device Service..."
    "apple_service_ok"         = "[OK] usbmuxd (127.0.0.1:27015) responded - USB-C wired mode is ready."
    "apple_service_pending"    = "[INFO] 127.0.0.1:27015 is not listening yet. Launch Apple Devices once or connect your iPad to start it."
    "step_binary"              = "[5/6] Installing / updating annex-host.exe..."
    "stopping_existing"        = "Stopping running annex-host process..."
    "binary_local_copied"      = "[OK] Copied local executable: {0}"
    "binary_fetching"          = "Fetching annex-host.exe from GitHub Releases ({0}, {1})..."
    "binary_release_missing"   = "annex-host.exe was not found in GitHub Releases ({0}, {1}). Confirm a release is published or pass -LocalExe."
    "binary_verifying"         = "Verifying SHA-256 checksum..."
    "binary_hash_ok"           = "[OK] SHA-256 checksum verified ({0})"
    "binary_hash_mismatch"     = "SHA-256 checksum mismatch (expected: {0} / actual: {1}). Discarded downloaded file."
    "binary_hash_parse_failed" = "[WARN] Could not parse SHA-256 hash from checksum file. Skipping verification."
    "binary_installed"         = "[OK] Installed: {0}"
    "step_shortcut"            = "[6/6] Creating shortcuts..."
    "shortcut_startmenu"       = "[OK] Added Start Menu shortcut: {0}"
    "shortcut_startup"         = "[OK] Added Startup shortcut: {0}"
    "done_title"               = "=== Installation Complete ==="
    "next_steps_header"        = "Next steps:"
    "next_step_1"              = "  1. Open Settings > System > Display, select the virtual monitor,"
    "next_step_1_detail"       = "     and set 'Extend these displays', resolution '2360 x 1640', scale '150% or 200%'."
    "next_step_2"              = "  2. Launch 'Annex Display Host' from the Start Menu (runs in the system tray)."
    "next_step_3"              = "  3. Connect your iPad via USB-C (tap 'Trust This Computer' on first connect) and open Annex."
}

function Load-JaTranslations {
    param(
        [string]$RepoName,
        [string]$BranchName,
        [string]$Section
    )
    $jsonText = $null
    if (-not [string]::IsNullOrWhiteSpace($PSScriptRoot)) {
        $localPath = Join-Path $PSScriptRoot "i18n\ja.json"
        if (Test-Path -LiteralPath $localPath) {
            try {
                $jsonText = [System.IO.File]::ReadAllText($localPath, [System.Text.Encoding]::UTF8)
            } catch {
            }
        }
    }
    if ([string]::IsNullOrWhiteSpace($jsonText)) {
        try {
            $url = "https://raw.githubusercontent.com/$RepoName/$BranchName/scripts/i18n/ja.json"
            $wc = New-Object System.Net.WebClient
            $wc.Encoding = [System.Text.Encoding]::UTF8
            $wc.Headers.Add("User-Agent", "Annex-Installer")
            $jsonText = $wc.DownloadString($url)
            $wc.Dispose()
        } catch {
            return
        }
    }
    try {
        $data = $jsonText | ConvertFrom-Json
        $sectionObj = $data.$Section
        if ($null -ne $sectionObj) {
            foreach ($prop in $sectionObj.PSObject.Properties) {
                if ($null -ne $prop.Value -and $script:Messages.ContainsKey($prop.Name)) {
                    $script:Messages[$prop.Name] = [string]$prop.Value
                }
            }
        }
    } catch {
    }
}

function T {
    param(
        [string]$Key,
        [Parameter(ValueFromRemainingArguments = $true)]
        [object[]]$FormatArgs
    )
    $msg = if ($script:Messages.ContainsKey($Key)) { $script:Messages[$Key] } else { $Key }
    if ($null -ne $FormatArgs -and $FormatArgs.Count -gt 0) {
        return [string]::Format($msg, [object[]]$FormatArgs)
    }
    return $msg
}

function Format-WinArg {
    param([string]$Value)
    if ($null -eq $Value) {
        return '""'
    }
    if ($Value -notmatch '[\s"]') {
        return $Value
    }
    $escaped = $Value -replace '(\\*)"', '$1$1\"'
    $escaped = $escaped -replace '(\\+)$', '$1$1'
    return '"' + $escaped + '"'
}

function Test-TcpPort {
    param(
        [string]$HostName = "127.0.0.1",
        [int]$TargetPort = 27015,
        [int]$TimeoutMs = 1000
    )
    $client = New-Object System.Net.Sockets.TcpClient
    try {
        $iar = $client.BeginConnect($HostName, $TargetPort, $null, $null)
        if (-not $iar.AsyncWaitHandle.WaitOne($TimeoutMs, $false)) {
            return $false
        }
        $client.EndConnect($iar)
        return $client.Connected
    } catch {
        return $false
    } finally {
        $client.Close()
    }
}

function Get-VddDevices {
    return Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Where-Object {
        $_.FriendlyName -like "*Virtual Display*" -or
        $_.FriendlyName -like "*IddSampleDriver*" -or
        $_.FriendlyName -like "*MttVDD*"
    }
}

function New-ShortcutFile {
    param(
        [string]$ShortcutPath,
        [string]$TargetPath,
        [string]$Arguments,
        [string]$WorkingDirectory,
        [string]$Description
    )
    $dir = Split-Path -Path $ShortcutPath -Parent
    if (-not [string]::IsNullOrWhiteSpace($dir) -and -not (Test-Path -LiteralPath $dir)) {
        New-Item -ItemType Directory -Force -Path $dir | Out-Null
    }
    $shell = New-Object -ComObject WScript.Shell
    $shortcut = $shell.CreateShortcut($ShortcutPath)
    $shortcut.TargetPath = $TargetPath
    $shortcut.Arguments = $Arguments
    $shortcut.WorkingDirectory = $WorkingDirectory
    $shortcut.Description = $Description
    $shortcut.Save()
}

# Resolve UI language
if ([string]::IsNullOrWhiteSpace($Lang)) {
    try {
        if ((Get-UICulture).TwoLetterISOLanguageName -eq "ja") {
            $Lang = "ja"
        } else {
            $Lang = "en"
        }
    } catch {
        $Lang = "en"
    }
}
if ($Lang -eq "ja") {
    Load-JaTranslations -RepoName $Repo -BranchName $Branch -Section "install"
}

# Resolve invoking user paths BEFORE UAC elevation
if ([string]::IsNullOrWhiteSpace($InstallDir)) {
    $InstallDir = Join-Path $env:LOCALAPPDATA "Annex"
}
if ([string]::IsNullOrWhiteSpace($StartMenuDir)) {
    $StartMenuDir = [Environment]::GetFolderPath("Programs")
}
if ([string]::IsNullOrWhiteSpace($StartupDir)) {
    $StartupDir = [Environment]::GetFolderPath("Startup")
}
if (-not [string]::IsNullOrWhiteSpace($LocalExe)) {
    if (-not (Test-Path -LiteralPath $LocalExe)) {
        Write-Host (T "local_exe_missing" $LocalExe) -ForegroundColor Red
        exit 1
    }
    $LocalExe = (Resolve-Path -LiteralPath $LocalExe).Path
}

# Self-elevate to Administrator if needed
$currentIdentity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($currentIdentity)
$isAdmin = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)

if (-not $isAdmin) {
    Write-Host (T "elevating") -ForegroundColor Yellow
    $pwshPath = (Get-Process -Id $PID).Path
    if ([string]::IsNullOrWhiteSpace($pwshPath)) {
        $pwshPath = "powershell.exe"
    }

    $tempScript = $null
    $scriptToRun = $null
    try {
        if (-not [string]::IsNullOrWhiteSpace($PSCommandPath) -and (Test-Path -LiteralPath $PSCommandPath)) {
            $scriptToRun = $PSCommandPath
        } else {
            $tempScript = Join-Path $env:TEMP ("annex-install-" + [Guid]::NewGuid().ToString("N") + ".ps1")
            $scriptText = $null
            if ($null -ne $MyInvocation.MyCommand.ScriptBlock) {
                $candidate = $MyInvocation.MyCommand.ScriptBlock.ToString()
                if ($candidate -like "*Annex*" -and $candidate -like "*InstallDir*") {
                    $scriptText = $candidate
                }
            }
            if ([string]::IsNullOrWhiteSpace($scriptText)) {
                $rawUrl = "https://raw.githubusercontent.com/$Repo/$Branch/scripts/install.ps1"
                $wc = New-Object System.Net.WebClient
                $wc.Encoding = [System.Text.Encoding]::ASCII
                $scriptText = $wc.DownloadString($rawUrl)
                $wc.Dispose()
            }
            [System.IO.File]::WriteAllText($tempScript, $scriptText, [System.Text.Encoding]::ASCII)
            $scriptToRun = $tempScript
        }

        $argList = @(
            "-NoProfile",
            "-ExecutionPolicy", "Bypass",
            "-File", (Format-WinArg $scriptToRun),
            "-Repo", (Format-WinArg $Repo),
            "-Branch", (Format-WinArg $Branch),
            "-Version", (Format-WinArg $Version),
            "-InstallDir", (Format-WinArg $InstallDir),
            "-VddDir", (Format-WinArg $VddDir),
            "-Port", $Port,
            "-DiscoveryPort", $DiscoveryPort,
            "-StartMenuDir", (Format-WinArg $StartMenuDir),
            "-StartupDir", (Format-WinArg $StartupDir),
            "-Lang", (Format-WinArg $Lang),
            "-ElevatedChild"
        )
        if (-not [string]::IsNullOrWhiteSpace($LocalExe)) {
            $argList += @("-LocalExe", (Format-WinArg $LocalExe))
        }
        if ($AutoStart) { $argList += "-AutoStart" }
        if ($SkipVdd) { $argList += "-SkipVdd" }
        if ($SkipAppleDevices) { $argList += "-SkipAppleDevices" }
        if ($SkipFirewall) { $argList += "-SkipFirewall" }

        $argString = $argList -join " "
        $proc = Start-Process -FilePath $pwshPath -ArgumentList $argString -Verb RunAs -Wait -PassThru
        exit $proc.ExitCode
    } catch {
        Write-Host (T "elevate_failed" $_.Exception.Message) -ForegroundColor Red
        exit 1
    } finally {
        if ($null -ne $tempScript -and (Test-Path -LiteralPath $tempScript)) {
            Remove-Item -LiteralPath $tempScript -Force -ErrorAction SilentlyContinue
        }
    }
}

$embeddedVddXml = @'
<?xml version="1.0" encoding="utf-8"?>
<vdd_settings>
  <monitors>
    <count>1</count>
  </monitors>
  <gpu>
    <friendlyname>default</friendlyname>
  </gpu>
  <resolutions>
    <!-- iPad Air 11-inch (M4) Native Liquid Retina (264 ppi) -->
    <resolution>
      <width>2360</width>
      <height>1640</height>
      <refresh_rate>60</refresh_rate>
    </resolution>
    <!-- Balanced 1.5x aspect-exact -->
    <resolution>
      <width>1770</width>
      <height>1230</height>
      <refresh_rate>60</refresh_rate>
    </resolution>
    <!-- Crisp 2x integer scale (logical 1x point size) -->
    <resolution>
      <width>1180</width>
      <height>820</height>
      <refresh_rate>60</refresh_rate>
    </resolution>
    <!-- Fallback 16:10 -->
    <resolution>
      <width>1920</width>
      <height>1200</height>
      <refresh_rate>60</refresh_rate>
    </resolution>
  </resolutions>
  <options>
    <CustomEdid>false</CustomEdid>
    <PreventSpoof>false</PreventSpoof>
    <EdidCeaOverride>false</EdidCeaOverride>
    <HardwareCursor>true</HardwareCursor>
    <SDR10bit>false</SDR10bit>
    <HDRPlus>false</HDRPlus>
    <logging>false</logging>
    <debuglogging>false</debuglogging>
  </options>
</vdd_settings>
'@

$exitCode = 0
try {
    Write-Host ""
    Write-Host (T "title") -ForegroundColor Cyan
    Write-Host ""

    # Step 1: Virtual Display Driver
    Write-Host (T "step_vdd") -ForegroundColor Cyan
    if ($SkipVdd) {
        Write-Host (T "vdd_skipped") -ForegroundColor DarkGray
    } else {
        $vddDevices = Get-VddDevices
        if ($vddDevices -and (Test-Path -LiteralPath $VddDir)) {
            Write-Host (T "vdd_already_installed") -ForegroundColor Green
        } elseif (-not $vddDevices) {
            $tmpVddExe = $null
            try {
                Write-Host (T "vdd_downloading")
                $headers = @{ "User-Agent" = "Annex-Installer" }
                $vddRelease = Invoke-RestMethod -Uri "https://api.github.com/repos/VirtualDrivers/Virtual-Display-Driver/releases/latest" -Headers $headers
                $exeAssets = @($vddRelease.assets | Where-Object { $_.name -match '\.exe$' -and $_.name -notmatch 'arm64' })
                $chosenAsset = $exeAssets | Where-Object { $_.name -match '(setup|install|driver)' -and $_.name -notmatch 'x86' } | Select-Object -First 1
                if ($null -eq $chosenAsset) {
                    $chosenAsset = $exeAssets | Where-Object { $_.name -notmatch 'x86' } | Select-Object -First 1
                }
                if ($null -eq $chosenAsset) {
                    $chosenAsset = $exeAssets | Select-Object -First 1
                }
                if ($null -eq $chosenAsset) {
                    throw (T "vdd_no_asset")
                }

                $tmpVddExe = Join-Path $env:TEMP $chosenAsset.name
                Invoke-WebRequest -Uri $chosenAsset.browser_download_url -OutFile $tmpVddExe -Headers $headers -UseBasicParsing
                Unblock-File -LiteralPath $tmpVddExe -ErrorAction SilentlyContinue
                Write-Host (T "vdd_running_installer" $chosenAsset.name)
                $vddProc = Start-Process -FilePath $tmpVddExe -Wait -PassThru
                if ($vddProc.ExitCode -ne 0) {
                    Write-Host (T "vdd_installer_exit" $vddProc.ExitCode) -ForegroundColor Yellow
                }
                Start-Sleep -Seconds 2
            } catch {
                Write-Host (T "vdd_install_failed" $_.Exception.Message) -ForegroundColor Yellow
                Write-Host (T "vdd_manual_hint") -ForegroundColor Yellow
            } finally {
                if ($null -ne $tmpVddExe -and (Test-Path -LiteralPath $tmpVddExe)) {
                    Remove-Item -LiteralPath $tmpVddExe -Force -ErrorAction SilentlyContinue
                }
            }
        } else {
            Write-Host (T "vdd_already_installed") -ForegroundColor Green
        }
    }

    # Step 2: Configure vdd_settings.xml and restart VDD device
    Write-Host ""
    Write-Host (T "step_vdd_config") -ForegroundColor Cyan
    if ($SkipVdd) {
        Write-Host (T "vdd_skipped") -ForegroundColor DarkGray
    } elseif (-not (Test-Path -LiteralPath $VddDir)) {
        Write-Host (T "vdd_dir_missing" $VddDir) -ForegroundColor Yellow
        Write-Host (T "vdd_dir_missing_hint") -ForegroundColor Yellow
    } else {
        $targetXmlPath = Join-Path $VddDir "vdd_settings.xml"
        $targetResolutions = @(
            @{ width = "2360"; height = "1640"; refresh_rate = "60"; label = "Native Liquid Retina" },
            @{ width = "1770"; height = "1230"; refresh_rate = "60"; label = "Balanced 1.5x" },
            @{ width = "1180"; height = "820";  refresh_rate = "60"; label = "Crisp 2x" },
            @{ width = "1920"; height = "1200"; refresh_rate = "60"; label = "Fallback 16:10" }
        )

        if (-not (Test-Path -LiteralPath $targetXmlPath)) {
            $utf8NoBom = New-Object System.Text.UTF8Encoding($false)
            [System.IO.File]::WriteAllText($targetXmlPath, $embeddedVddXml + "`r`n", $utf8NoBom)
            Write-Host (T "vdd_template_written" $targetXmlPath) -ForegroundColor Green
        } else {
            $timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
            $backupPath = "$targetXmlPath.bak.$timestamp"
            Copy-Item -LiteralPath $targetXmlPath -Destination $backupPath -Force
            Write-Host (T "vdd_backup_created" $backupPath) -ForegroundColor Green

            [xml]$doc = Get-Content -LiteralPath $targetXmlPath -Raw -Encoding UTF8
            $resNode = $doc.SelectSingleNode("//resolutions")
            if ($null -eq $resNode) {
                $resNode = $doc.CreateElement("resolutions")
                [void]$doc.DocumentElement.AppendChild($resNode)
            }

            $added = 0
            foreach ($r in $targetResolutions) {
                $exists = $false
                foreach ($child in $resNode.ChildNodes) {
                    if ($child.NodeType -ne [System.Xml.XmlNodeType]::Element) { continue }
                    if ($child.Name -ne "resolution") { continue }

                    $cw = if ($child.HasAttribute("width")) { $child.GetAttribute("width") } else { $child.width }
                    $ch = if ($child.HasAttribute("height")) { $child.GetAttribute("height") } else { $child.height }
                    $cr = if ($child.HasAttribute("refreshRate")) { $child.GetAttribute("refreshRate") }
                          elseif ($child.HasAttribute("refresh_rate")) { $child.GetAttribute("refresh_rate") }
                          elseif ($child.refresh_rate) { $child.refresh_rate }
                          else { $child.refreshRate }

                    if ($cw -eq $r.width -and $ch -eq $r.height -and $cr -eq $r.refresh_rate) {
                        $exists = $true
                        break
                    }
                }

                if (-not $exists) {
                    $useAttributes = $false
                    $firstRes = $resNode.SelectSingleNode("resolution")
                    if ($null -ne $firstRes -and $firstRes.HasAttribute("width")) {
                        $useAttributes = $true
                    }

                    $newElem = $doc.CreateElement("resolution")
                    if ($useAttributes) {
                        $newElem.SetAttribute("width", $r.width)
                        $newElem.SetAttribute("height", $r.height)
                        $newElem.SetAttribute("refreshRate", $r.refresh_rate)
                    } else {
                        $w = $doc.CreateElement("width"); $w.InnerText = $r.width
                        $h = $doc.CreateElement("height"); $h.InnerText = $r.height
                        $rr = $doc.CreateElement("refresh_rate"); $rr.InnerText = $r.refresh_rate
                        [void]$newElem.AppendChild($w)
                        [void]$newElem.AppendChild($h)
                        [void]$newElem.AppendChild($rr)
                    }
                    [void]$resNode.AppendChild($newElem)
                    $added++
                    Write-Host (T "vdd_res_added" $r.width $r.height $r.refresh_rate $r.label)
                }
            }

            if ($added -gt 0) {
                $doc.Save($targetXmlPath)
                Write-Host (T "vdd_res_saved" $added $targetXmlPath) -ForegroundColor Green
            } else {
                Write-Host (T "vdd_res_all_present") -ForegroundColor Green
            }
        }

        $vddDevices = Get-VddDevices
        if ($vddDevices) {
            foreach ($dev in $vddDevices) {
                Write-Host (T "vdd_restarting" $dev.FriendlyName $dev.InstanceId)
                try {
                    Disable-PnpDevice -InstanceId $dev.InstanceId -Confirm:$false
                    Start-Sleep -Seconds 2
                    Enable-PnpDevice -InstanceId $dev.InstanceId -Confirm:$false
                    Write-Host (T "vdd_restarted" $dev.FriendlyName) -ForegroundColor Green
                } catch {
                    Write-Host (T "vdd_restart_failed" $_.Exception.Message) -ForegroundColor Yellow
                }
            }
        } else {
            Write-Host (T "vdd_device_missing") -ForegroundColor Yellow
        }
    }

    # Step 3: Windows Defender Firewall rules (Private profile only)
    Write-Host ""
    Write-Host (T "step_firewall") -ForegroundColor Cyan
    if ($SkipFirewall) {
        Write-Host (T "fw_skipped") -ForegroundColor DarkGray
    } else {
        $tcpRuleName = "Annex Display Host (TCP)"
        $udpRuleName = "Annex Display Host Discovery (UDP)"

        if (-not (Get-NetFirewallRule -DisplayName $tcpRuleName -ErrorAction SilentlyContinue)) {
            New-NetFirewallRule `
                -DisplayName $tcpRuleName `
                -Direction Inbound `
                -Action Allow `
                -Protocol TCP `
                -LocalPort $Port `
                -Profile Private | Out-Null
            Write-Host (T "fw_added" $tcpRuleName "TCP" $Port) -ForegroundColor Green
        } else {
            Write-Host (T "fw_exists" $tcpRuleName) -ForegroundColor Green
        }

        if (-not (Get-NetFirewallRule -DisplayName $udpRuleName -ErrorAction SilentlyContinue)) {
            New-NetFirewallRule `
                -DisplayName $udpRuleName `
                -Direction Inbound `
                -Action Allow `
                -Protocol UDP `
                -LocalPort $DiscoveryPort `
                -Profile Private | Out-Null
            Write-Host (T "fw_added" $udpRuleName "UDP" $DiscoveryPort) -ForegroundColor Green
        } else {
            Write-Host (T "fw_exists" $udpRuleName) -ForegroundColor Green
        }
    }

    # Step 4: USB-C support (Apple Devices / Apple Mobile Device Service)
    Write-Host ""
    Write-Host (T "step_apple") -ForegroundColor Cyan
    if ($SkipAppleDevices) {
        Write-Host (T "apple_skipped") -ForegroundColor DarkGray
    } else {
        $amds = Get-Service -Name "Apple Mobile Device Service" -ErrorAction SilentlyContinue
        $muxOk = Test-TcpPort -HostName "127.0.0.1" -TargetPort 27015 -TimeoutMs 1000
        if ($null -ne $amds -and $muxOk) {
            Write-Host (T "apple_already_ok") -ForegroundColor Green
        } else {
            if ($null -eq $amds -and -not $muxOk) {
                $wingetCmd = Get-Command winget -ErrorAction SilentlyContinue
                if ($null -ne $wingetCmd) {
                    Write-Host (T "apple_installing")
                    & $wingetCmd.Source install --id 9NP83LWLPZ9K --source msstore --accept-package-agreements --accept-source-agreements
                    if ($LASTEXITCODE -ne 0) {
                        Write-Host (T "apple_winget_failed" $LASTEXITCODE) -ForegroundColor Yellow
                        Write-Host (T "apple_manual_hint") -ForegroundColor Yellow
                    }
                } else {
                    Write-Host (T "apple_winget_missing") -ForegroundColor Yellow
                    Write-Host (T "apple_manual_hint") -ForegroundColor Yellow
                }
            }

            $amds = Get-Service -Name "Apple Mobile Device Service" -ErrorAction SilentlyContinue
            if ($null -ne $amds -and $amds.Status -ne "Running") {
                try {
                    Write-Host (T "apple_starting_service")
                    Start-Service -Name "Apple Mobile Device Service" -ErrorAction Stop
                    Start-Sleep -Seconds 1
                } catch {
                }
            }
            if (Test-TcpPort -HostName "127.0.0.1" -TargetPort 27015 -TimeoutMs 1000) {
                Write-Host (T "apple_service_ok") -ForegroundColor Green
            } else {
                Write-Host (T "apple_service_pending") -ForegroundColor Yellow
            }
        }
    }

    # Step 5: Install / update annex-host.exe
    Write-Host ""
    Write-Host (T "step_binary") -ForegroundColor Cyan
    if (-not (Test-Path -LiteralPath $InstallDir)) {
        New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
    }
    $targetExe = Join-Path $InstallDir "annex-host.exe"

    $runningProcs = Get-Process -Name "annex-host" -ErrorAction SilentlyContinue
    if ($runningProcs) {
        Write-Host (T "stopping_existing")
        $runningProcs | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 500
    }

    if (-not [string]::IsNullOrWhiteSpace($LocalExe)) {
        Copy-Item -LiteralPath $LocalExe -Destination $targetExe -Force
        Unblock-File -LiteralPath $targetExe -ErrorAction SilentlyContinue
        Write-Host (T "binary_local_copied" $targetExe) -ForegroundColor Green
    } else {
        Write-Host (T "binary_fetching" $Repo $Version)
        $headers = @{ "User-Agent" = "Annex-Installer" }
        $releaseApi = if ($Version -eq "latest") {
            "https://api.github.com/repos/$Repo/releases/latest"
        } else {
            "https://api.github.com/repos/$Repo/releases/tags/$Version"
        }

        $releaseInfo = $null
        try {
            $releaseInfo = Invoke-RestMethod -Uri $releaseApi -Headers $headers
        } catch {
            throw (T "binary_release_missing" $Repo $Version)
        }

        $exeAsset = $releaseInfo.assets | Where-Object { $_.name -eq "annex-host.exe" } | Select-Object -First 1
        if ($null -eq $exeAsset) {
            throw (T "binary_release_missing" $Repo $Version)
        }

        $tmpExe = Join-Path $env:TEMP ("annex-host-" + [Guid]::NewGuid().ToString("N") + ".exe")
        $tmpSha = $null
        try {
            Invoke-WebRequest -Uri $exeAsset.browser_download_url -OutFile $tmpExe -Headers $headers -UseBasicParsing

            $shaAsset = $releaseInfo.assets | Where-Object { $_.name -eq "annex-host.exe.sha256" } | Select-Object -First 1
            if ($null -ne $shaAsset) {
                Write-Host (T "binary_verifying")
                $tmpSha = Join-Path $env:TEMP ("annex-host-" + [Guid]::NewGuid().ToString("N") + ".sha256")
                Invoke-WebRequest -Uri $shaAsset.browser_download_url -OutFile $tmpSha -Headers $headers -UseBasicParsing
                $shaText = Get-Content -LiteralPath $tmpSha -Raw -Encoding UTF8
                if ($shaText -match '([0-9a-fA-F]{64})') {
                    $expectedHash = $Matches[1].ToLowerInvariant()
                    $actualHash = (Get-FileHash -LiteralPath $tmpExe -Algorithm SHA256).Hash.ToLowerInvariant()
                    if ($actualHash -ne $expectedHash) {
                        Remove-Item -LiteralPath $tmpExe -Force -ErrorAction SilentlyContinue
                        throw (T "binary_hash_mismatch" $expectedHash $actualHash)
                    }
                    Write-Host (T "binary_hash_ok" $actualHash.Substring(0, 12)) -ForegroundColor Green
                } else {
                    Write-Host (T "binary_hash_parse_failed") -ForegroundColor Yellow
                }
            }

            Move-Item -LiteralPath $tmpExe -Destination $targetExe -Force
            Unblock-File -LiteralPath $targetExe -ErrorAction SilentlyContinue
            Write-Host (T "binary_installed" $targetExe) -ForegroundColor Green
        } finally {
            if ($null -ne $tmpExe -and (Test-Path -LiteralPath $tmpExe)) {
                Remove-Item -LiteralPath $tmpExe -Force -ErrorAction SilentlyContinue
            }
            if ($null -ne $tmpSha -and (Test-Path -LiteralPath $tmpSha)) {
                Remove-Item -LiteralPath $tmpSha -Force -ErrorAction SilentlyContinue
            }
        }
    }

    # Step 6: Shortcuts
    Write-Host ""
    Write-Host (T "step_shortcut") -ForegroundColor Cyan
    $startMenuShortcut = Join-Path $StartMenuDir "Annex Display Host.lnk"
    New-ShortcutFile `
        -ShortcutPath $startMenuShortcut `
        -TargetPath $targetExe `
        -Arguments "--tray" `
        -WorkingDirectory $InstallDir `
        -Description "Annex Display Host"
    Write-Host (T "shortcut_startmenu" $startMenuShortcut) -ForegroundColor Green

    if ($AutoStart) {
        $startupShortcut = Join-Path $StartupDir "Annex Display Host.lnk"
        New-ShortcutFile `
            -ShortcutPath $startupShortcut `
            -TargetPath $targetExe `
            -Arguments "--tray" `
            -WorkingDirectory $InstallDir `
            -Description "Annex Display Host"
        Write-Host (T "shortcut_startup" $startupShortcut) -ForegroundColor Green
    }

    Write-Host ""
    Write-Host (T "done_title") -ForegroundColor Cyan
    Write-Host (T "next_steps_header")
    Write-Host (T "next_step_1")
    Write-Host (T "next_step_1_detail")
    Write-Host (T "next_step_2")
    Write-Host (T "next_step_3")
} catch {
    Write-Host ""
    Write-Host (T "install_failed" $_.Exception.Message) -ForegroundColor Red
    $exitCode = 1
} finally {
    if ($ElevatedChild) {
        Write-Host ""
        [void](Read-Host (T "press_enter"))
    }
}

exit $exitCode
