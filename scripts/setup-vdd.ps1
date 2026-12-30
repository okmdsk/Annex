<#
.SYNOPSIS
  Miller Display Host 用 Windows 11 Pro セットアップスクリプト。
  - Virtual Display Driver (VDD) に iPad Air 11-inch (M4) 用解像度を追加
  - VDD デバイスを再起動して即時反映
  - Windows Defender Firewall ルール (TCP 9876 / UDP 9877, Private) を追加
  - Apple Mobile Device Service (USB-C usbmuxd 127.0.0.1:27015) を確認

.PARAMETER VddDir
  Virtual Display Driver の設定ディレクトリ（既定: C:\VirtualDisplayDriver）

.PARAMETER Port
  Miller ホスト TCP ポート（既定: 9876）

.PARAMETER DiscoveryPort
  UDP ディスカバリーポート（既定: 9877）
#>
[CmdletBinding()]
param(
    [string]$VddDir = "C:\VirtualDisplayDriver",
    [int]$Port = 9876,
    [int]$DiscoveryPort = 9877
)

$ErrorActionPreference = "Stop"

# 1. 管理者権限チェック
$currentIdentity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = New-Object Security.Principal.WindowsPrincipal($currentIdentity)
if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    Write-Error "このスクリプトは管理者権限の PowerShell で実行してください。"
    exit 1
}

Write-Host "=== Miller Windows 11 Pro セットアップ ===" -ForegroundColor Cyan

# 2. Virtual Display Driver 設定の配置 / マージ
$templatePath = Join-Path $PSScriptRoot "vdd_settings.ipad-air-11.xml"
$targetXmlPath = Join-Path $VddDir "vdd_settings.xml"

$targetResolutions = @(
    @{ width = "2360"; height = "1640"; refresh_rate = "60"; label = "Native Liquid Retina" },
    @{ width = "1770"; height = "1230"; refresh_rate = "60"; label = "Balanced 1.5x" },
    @{ width = "1180"; height = "820";  refresh_rate = "60"; label = "Crisp 2x" },
    @{ width = "1920"; height = "1200"; refresh_rate = "60"; label = "Fallback 16:10" }
)

if (-not (Test-Path $VddDir)) {
    Write-Warning "Virtual Display Driver フォルダが見つかりません: $VddDir"
    Write-Host ""
    Write-Host "次の手順で Virtual Display Driver (IddCx / Secure Boot 対応) をインストールしてから、このスクリプトを再実行してください:" -ForegroundColor Yellow
    Write-Host "  1. https://github.com/VirtualDrivers/Virtual-Display-Driver/releases を開く"
    Write-Host "  2. 最新インストーラー (.exe / .zip) をダウンロードしてインストール"
    Write-Host "  3. 既定のインストール先 ($VddDir) が作成されたことを確認"
    Write-Host "  4. 別フォルダにインストールした場合は -VddDir オプションを指定して再実行"
    Write-Host ""
} else {
    if (-not (Test-Path $targetXmlPath)) {
        if (Test-Path $templatePath) {
            Copy-Item -Path $templatePath -Destination $targetXmlPath -Force
            Write-Host "[OK] テンプレートをコピーしました: $targetXmlPath" -ForegroundColor Green
        } else {
            Write-Warning "テンプレート XML が見つかりません: $templatePath"
        }
    } else {
        # 既存設定をバックアップしてから不足解像度をマージ
        $timestamp = Get-Date -Format "yyyyMMdd-HHmmss"
        $backupPath = "$targetXmlPath.bak.$timestamp"
        Copy-Item -Path $targetXmlPath -Destination $backupPath -Force
        Write-Host "[OK] 既存設定をバックアップしました: $backupPath" -ForegroundColor Green

        [xml]$doc = Get-Content -Path $targetXmlPath -Raw -Encoding UTF8
        $resNode = $doc.SelectSingleNode("//resolutions")

        if ($null -eq $resNode) {
            $root = $doc.DocumentElement
            $resNode = $doc.CreateElement("resolutions")
            [void]$root.AppendChild($resNode)
        }

        $added = 0
        foreach ($r in $targetResolutions) {
            $exists = $false
            foreach ($child in $resNode.ChildNodes) {
                if ($child.NodeType -ne [System.Xml.XmlNodeType]::Element) { continue }
                if ($child.Name -ne "resolution") { continue }

                # 属性形式 (<resolution width="..." height="..." refreshRate="..." />) と
                # 子要素形式 (<width>...</width><height>...</height><refresh_rate>...</refresh_rate>) の両方を確認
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
                # 既存ノードの書式に合わせて追加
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
                Write-Host "  + 解像度を追加: $($r.width)x$($r.height)@$($r.refresh_rate)Hz ($($r.label))"
            }
        }

        if ($added -gt 0) {
            $doc.Save($targetXmlPath)
            Write-Host "[OK] $added 件の解像度を $targetXmlPath に追加しました。" -ForegroundColor Green
        } else {
            Write-Host "[OK] iPad Air 11-inch (M4) 用解像度はすべて登録済みです。" -ForegroundColor Green
        }
    }

    # 3. VDD PnP デバイスを再起動して即時反映
    $vddDevices = Get-PnpDevice -Class Display -ErrorAction SilentlyContinue | Where-Object {
        $_.FriendlyName -like "*Virtual Display*" -or
        $_.FriendlyName -like "*IddSampleDriver*" -or
        $_.FriendlyName -like "*MttVDD*"
    }

    if ($vddDevices) {
        foreach ($dev in $vddDevices) {
            Write-Host "VDD デバイスを再起動中: $($dev.FriendlyName) ($($dev.InstanceId))"
            try {
                Disable-PnpDevice -InstanceId $dev.InstanceId -Confirm:$false
                Start-Sleep -Seconds 2
                Enable-PnpDevice -InstanceId $dev.InstanceId -Confirm:$false
                Write-Host "[OK] 再起動完了: $($dev.FriendlyName)" -ForegroundColor Green
            } catch {
                Write-Warning "デバイス再起動に失敗しました: $($_.Exception.Message)。デバイスマネージャーから手動で無効化→有効化してください。"
            }
        }
    } else {
        Write-Warning "Display クラスに Virtual Display Driver デバイスが見つかりません。インストール状態を確認してください。"
    }
}

# 4. Windows Defender Firewall ルール設定 (Private プロファイルのみ)
Write-Host ""
Write-Host "Windows Defender Firewall ルールを確認・設定中..." -ForegroundColor Cyan

$tcpRuleName = "Miller Display Host (TCP)"
$udpRuleName = "Miller Display Host Discovery (UDP)"

if (-not (Get-NetFirewallRule -DisplayName $tcpRuleName -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule `
        -DisplayName $tcpRuleName `
        -Direction Inbound `
        -Action Allow `
        -Protocol TCP `
        -LocalPort $Port `
        -Profile Private | Out-Null
    Write-Host "[OK] 追加: $tcpRuleName (TCP $Port, Private)" -ForegroundColor Green
} else {
    Write-Host "[OK] 既存: $tcpRuleName" -ForegroundColor Green
}

if (-not (Get-NetFirewallRule -DisplayName $udpRuleName -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule `
        -DisplayName $udpRuleName `
        -Direction Inbound `
        -Action Allow `
        -Protocol UDP `
        -LocalPort $DiscoveryPort `
        -Profile Private | Out-Null
    Write-Host "[OK] 追加: $udpRuleName (UDP $DiscoveryPort, Private)" -ForegroundColor Green
} else {
    Write-Host "[OK] 既存: $udpRuleName" -ForegroundColor Green
}

# 5. Apple Mobile Device Service (USB-C usbmuxd) 状態確認
Write-Host ""
Write-Host "USB-C 有線モード (Apple Mobile Device Service) を確認中..." -ForegroundColor Cyan
$amds = Get-Service -Name "Apple Mobile Device Service" -ErrorAction SilentlyContinue
if ($null -eq $amds) {
    Write-Warning "Apple Mobile Device Service が見つかりません。"
    Write-Host "  USB-C 有線接続を使う場合は、Microsoft Store から「Apple Devices」アプリ、またはデスクトップ版 iTunes をインストールしてください。" -ForegroundColor Yellow
} else {
    Write-Host "  サービス状態: $($amds.Status)"
    if ($amds.Status -ne "Running") {
        Write-Warning "Apple Mobile Device Service が停止しています。'Start-Service \"Apple Mobile Device Service\"' で起動できます。"
    }
}

$muxListening = Test-NetConnection -ComputerName "127.0.0.1" -Port 27015 -WarningAction SilentlyContinue
if ($muxListening.TcpTestSucceeded) {
    Write-Host "[OK] usbmuxd (127.0.0.1:27015) 応答あり — USB-C 有線接続を利用できます。" -ForegroundColor Green
} else {
    Write-Warning "127.0.0.1:27015 に接続できませんでした。USB-C 有線モードを使うには Apple Mobile Device Service を起動してください。"
}

Write-Host ""
Write-Host "=== 完了 ===" -ForegroundColor Cyan
Write-Host "Windows 設定 > システム > ディスプレイ で仮想モニターを選び、"
Write-Host "  - マルチディスプレイ: 「表示画面を拡張する」"
Write-Host "  - 解像度: 2360 x 1640 (iPad Air 11-inch M4 ネイティブ)"
Write-Host "  - 拡大縮小: 150% または 200% (見やすいサイズに調整)"
Write-Host "を設定してから miller-host.exe を起動してください。"
