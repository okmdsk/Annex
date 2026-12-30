<#
.SYNOPSIS
  Uninstaller for Annex Windows 11 Pro host.
  - Stops running annex-host processes
  - Removes Start Menu and Startup shortcuts
  - Removes %LOCALAPPDATA%\Annex (or keeps logs/config with -KeepData)
  - Removes Windows Defender Firewall rules added by Annex

.EXAMPLE
  irm https://raw.githubusercontent.com/okmdsk/Annex/main/scripts/uninstall.ps1 | iex

.EXAMPLE
  .\scripts\uninstall.ps1 -KeepData
#>
[CmdletBinding()]
param(
    [string]$Repo = "okmdsk/Annex",
    [string]$Branch = "main",
    [string]$InstallDir = "",
    [switch]$KeepData,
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
if (-not $PSBoundParameters.ContainsKey("InstallDir") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_INSTALL_DIR)) {
    $InstallDir = $env:ANNEX_INSTALL_DIR.Trim()
}
if (-not $PSBoundParameters.ContainsKey("Lang") -and -not [string]::IsNullOrWhiteSpace($env:ANNEX_LANG)) {
    $envLang = $env:ANNEX_LANG.Trim().ToLowerInvariant()
    if ($envLang -eq "en" -or $envLang -eq "ja") {
        $Lang = $envLang
    }
}
if (-not $PSBoundParameters.ContainsKey("KeepData") -and (ConvertTo-BoolEnv $env:ANNEX_KEEP_DATA)) {
    $KeepData = $true
}
if (-not $PSBoundParameters.ContainsKey("SkipFirewall") -and (ConvertTo-BoolEnv $env:ANNEX_SKIP_FIREWALL)) {
    $SkipFirewall = $true
}

# Built-in ASCII English message table (Japanese overrides loaded from scripts/i18n/ja.json)
$script:Messages = @{
    "title"            = "=== Annex Windows 11 Pro Uninstaller ==="
    "press_enter"      = "Press Enter to exit"
    "elevating"        = "Restarting with Administrator privileges to remove firewall rules (please accept the UAC prompt)..."
    "elevate_failed"   = "Failed to elevate privileges: {0}"
    "step_stop"        = "[1/4] Stopping running annex-host processes..."
    "stopped_proc"     = "[OK] Stopped annex-host process."
    "not_running"      = "[OK] No running annex-host process found."
    "step_shortcuts"   = "[2/4] Removing shortcuts..."
    "removed_shortcut" = "[OK] Removed shortcut: {0}"
    "no_shortcut"      = "[OK] No shortcuts found to remove."
    "step_files"       = "[3/4] Removing installed files..."
    "removed_exe"      = "[OK] Removed executable: {0}"
    "removed_dir"      = "[OK] Removed install directory: {0}"
    "kept_data"        = "[INFO] -KeepData specified; kept settings and logs in: {0}"
    "dir_not_found"    = "[OK] Install directory not found: {0}"
    "step_firewall"    = "[4/4] Removing Windows Defender Firewall rules..."
    "fw_skipped"       = "[SKIP] Skipping firewall rule removal."
    "fw_removed"       = "[OK] Removed: {0}"
    "fw_not_found"     = "[OK] Not found: {0}"
    "done_title"       = "=== Uninstall Complete ==="
    "kept_deps_note"   = "Note: Virtual Display Driver and Apple Devices were kept in case other apps depend on them."
    "kept_deps_hint"   = "  To remove them, open Windows Settings > Apps > Installed apps."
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
            $wc.Headers.Add("User-Agent", "Annex-Uninstaller")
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
    Load-JaTranslations -RepoName $Repo -BranchName $Branch -Section "uninstall"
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

# Elevate only if firewall rules need to be removed
if (-not $SkipFirewall) {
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
                $tempScript = Join-Path $env:TEMP ("annex-uninstall-" + [Guid]::NewGuid().ToString("N") + ".ps1")
                $scriptText = $null
                if ($null -ne $MyInvocation.MyCommand.ScriptBlock) {
                    $candidate = $MyInvocation.MyCommand.ScriptBlock.ToString()
                    if ($candidate -like "*Annex*" -and $candidate -like "*InstallDir*" -and $candidate -like "*KeepData*") {
                        $scriptText = $candidate
                    }
                }
                if ([string]::IsNullOrWhiteSpace($scriptText)) {
                    $rawUrl = "https://raw.githubusercontent.com/$Repo/$Branch/scripts/uninstall.ps1"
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
                "-InstallDir", (Format-WinArg $InstallDir),
                "-StartMenuDir", (Format-WinArg $StartMenuDir),
                "-StartupDir", (Format-WinArg $StartupDir),
                "-Lang", (Format-WinArg $Lang),
                "-ElevatedChild"
            )
            if ($KeepData) { $argList += "-KeepData" }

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
}

$exitCode = 0
try {
    Write-Host ""
    Write-Host (T "title") -ForegroundColor Cyan
    Write-Host ""

    # Step 1: Stop annex-host processes
    Write-Host (T "step_stop") -ForegroundColor Cyan
    $procs = Get-Process -Name "annex-host" -ErrorAction SilentlyContinue
    if ($procs) {
        $procs | Stop-Process -Force -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 500
        Write-Host (T "stopped_proc") -ForegroundColor Green
    } else {
        Write-Host (T "not_running") -ForegroundColor Green
    }

    # Step 2: Remove shortcuts
    Write-Host ""
    Write-Host (T "step_shortcuts") -ForegroundColor Cyan
    $removedAny = $false
    foreach ($lnk in @(
        (Join-Path $StartMenuDir "Annex Display Host.lnk"),
        (Join-Path $StartupDir "Annex Display Host.lnk")
    )) {
        if (Test-Path -LiteralPath $lnk) {
            Remove-Item -LiteralPath $lnk -Force
            Write-Host (T "removed_shortcut" $lnk) -ForegroundColor Green
            $removedAny = $true
        }
    }
    if (-not $removedAny) {
        Write-Host (T "no_shortcut") -ForegroundColor Green
    }

    # Step 3: Remove installed files
    Write-Host ""
    Write-Host (T "step_files") -ForegroundColor Cyan
    if (Test-Path -LiteralPath $InstallDir) {
        $exePath = Join-Path $InstallDir "annex-host.exe"
        if (Test-Path -LiteralPath $exePath) {
            Remove-Item -LiteralPath $exePath -Force
            Write-Host (T "removed_exe" $exePath) -ForegroundColor Green
        }
        if ($KeepData) {
            Write-Host (T "kept_data" $InstallDir) -ForegroundColor Yellow
        } else {
            Remove-Item -LiteralPath $InstallDir -Recurse -Force
            Write-Host (T "removed_dir" $InstallDir) -ForegroundColor Green
        }
    } else {
        Write-Host (T "dir_not_found" $InstallDir) -ForegroundColor Green
    }

    # Step 4: Remove firewall rules
    Write-Host ""
    Write-Host (T "step_firewall") -ForegroundColor Cyan
    if ($SkipFirewall) {
        Write-Host (T "fw_skipped") -ForegroundColor DarkGray
    } else {
        foreach ($ruleName in @("Annex Display Host (TCP)", "Annex Display Host Discovery (UDP)")) {
            $rule = Get-NetFirewallRule -DisplayName $ruleName -ErrorAction SilentlyContinue
            if ($null -ne $rule) {
                Remove-NetFirewallRule -DisplayName $ruleName
                Write-Host (T "fw_removed" $ruleName) -ForegroundColor Green
            } else {
                Write-Host (T "fw_not_found" $ruleName) -ForegroundColor Green
            }
        }
    }

    Write-Host ""
    Write-Host (T "done_title") -ForegroundColor Cyan
    Write-Host (T "kept_deps_note") -ForegroundColor Yellow
    Write-Host (T "kept_deps_hint") -ForegroundColor Yellow
} catch {
    Write-Host ""
    Write-Host $_.Exception.Message -ForegroundColor Red
    $exitCode = 1
} finally {
    if ($ElevatedChild) {
        Write-Host ""
        [void](Read-Host (T "press_enter"))
    }
}

exit $exitCode
