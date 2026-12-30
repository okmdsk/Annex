import MillerCore
import SwiftUI

struct ContentView: View {
    @EnvironmentObject private var state: ConnectionState
    @State private var showWiFiPin = false
    private let appVersion = AppVersion.current

    var body: some View {
        Group {
            if state.isConnected {
                DisplayCanvasView()
            } else {
                lobbyView
            }
        }
    }

    private var lobbyView: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 22) {
                    headerCard
                    usbStatusBanner
                    profilePickerSection
                    wifiPinSection
                    discoveredHostsSection
                    manualConnectSection

                    if case .connecting(let target) = state.phase {
                        HStack(spacing: 10) {
                            ProgressView()
                            Text("\(target) に接続中…")
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .center)
                        .padding(.top, 4)
                    }

                    if case .failed(let message) = state.phase {
                        Label(message, systemImage: "exclamationmark.triangle.fill")
                            .font(.subheadline)
                            .foregroundStyle(.orange)
                            .padding()
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: 12))
                    }
                }
                .padding(24)
                .frame(maxWidth: 760)
                .frame(maxWidth: .infinity)
            }
            .background(Color(uiColor: .systemGroupedBackground))
            .navigationTitle("Miller")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    Text(appVersion.displayString)
                        .font(.caption.monospaced().weight(.semibold))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                        .background(Color.secondary.opacity(0.16), in: Capsule())
                        .accessibilityLabel("アプリバージョン \(appVersion.displayString)")
                }
            }
        }
    }

    private var headerCard: some View {
        HStack(spacing: 16) {
            Image(systemName: "rectangle.on.rectangle.angled")
                .font(.system(size: 38))
                .foregroundStyle(.blue)
                .frame(width: 60, height: 60)
                .background(Color.blue.opacity(0.15), in: RoundedRectangle(cornerRadius: 14))

            VStack(alignment: .leading, spacing: 4) {
                Text("Windows 11 拡張ディスプレイ")
                    .font(.title2.weight(.bold))
                Text("iPad Air 11-inch (M4) • 2360×1640 @ 60Hz • 超低遅延 VideoToolbox + Metal")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var usbStatusBanner: some View {
        HStack(spacing: 14) {
            Image(systemName: "cable.connector")
                .font(.title2)
                .foregroundStyle(state.isUSBListenerReady ? .green : .secondary)

            VStack(alignment: .leading, spacing: 3) {
                Text(state.isUSBListenerReady ? "USB-C 有線待機中 (最速モード)" : "USB-C 待機ポートを初期化中…")
                    .font(.headline)
                Text("USB-C ケーブルで Windows PC に接続し、ホストアプリを起動すると自動で画面拡張が始まります。")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }
            Spacer()
            if state.isUSBListenerReady {
                Circle()
                    .fill(.green)
                    .frame(width: 10, height: 10)
            }
        }
        .padding(16)
        .background(
            RoundedRectangle(cornerRadius: 14)
                .fill(state.isUSBListenerReady ? Color.green.opacity(0.10) : Color(uiColor: .secondarySystemGroupedBackground))
        )
        .overlay(
            RoundedRectangle(cornerRadius: 14)
                .strokeBorder(state.isUSBListenerReady ? Color.green.opacity(0.35) : Color.clear, lineWidth: 1)
        )
    }

    private var profilePickerSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("希望解像度プロファイル")
                .font(.headline)

            HStack(spacing: 12) {
                ForEach(DisplayProfile.presets) { profile in
                    let selected = (profile == state.selectedProfile)
                    Button {
                        state.selectedProfile = profile
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(profile.title)
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(.primary)
                            Text(profile.subtitle)
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .multilineTextAlignment(.leading)
                        }
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(12)
                        .background(
                            RoundedRectangle(cornerRadius: 12)
                                .fill(selected ? Color.blue.opacity(0.18) : Color(uiColor: .secondarySystemGroupedBackground))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 12)
                                .strokeBorder(selected ? Color.blue : Color.clear, lineWidth: 1.5)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private var wifiPinSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("Wi-Fi 接続用 PIN")
                .font(.headline)

            Text("Wi-Fi 接続時のみ必要（USB-C では不要）。Windows ホスト起動時に表示される PIN を入力してください。")
                .font(.caption)
                .foregroundStyle(.secondary)

            HStack(spacing: 10) {
                Group {
                    if showWiFiPin {
                        TextField("例: 123456", text: $state.wifiPin)
                    } else {
                        SecureField("例: 123456", text: $state.wifiPin)
                    }
                }
                .font(.body.monospaced())
                .textFieldStyle(.roundedBorder)
                .keyboardType(.asciiCapable)
                .autocorrectionDisabled()
                .textInputAutocapitalization(.never)

                Button {
                    showWiFiPin.toggle()
                } label: {
                    Image(systemName: showWiFiPin ? "eye.slash" : "eye")
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.bordered)
                .accessibilityLabel(showWiFiPin ? "PIN を隠す" : "PIN を表示")
            }
        }
    }

    private var discoveredHostsSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text("同じ Wi-Fi 上の Windows PC")
                    .font(.headline)
                Spacer()
                ProgressView()
                    .scaleEffect(0.8)
            }

            if state.discoveredHosts.isEmpty {
                HStack(spacing: 10) {
                    Image(systemName: "wifi")
                        .foregroundStyle(.secondary)
                    Text("ホストを検索中…（Windows 側で miller-host.exe を起動してください）")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                }
                .padding(16)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
            } else {
                VStack(spacing: 8) {
                    ForEach(state.discoveredHosts) { host in
                        Button {
                            state.connectToWiFi(address: host.address, port: host.port, label: host.hostname)
                        } label: {
                            HStack {
                                Image(systemName: "desktopcomputer")
                                    .font(.title3)
                                    .foregroundStyle(.blue)
                                VStack(alignment: .leading, spacing: 2) {
                                    Text(host.hostname)
                                        .font(.headline)
                                        .foregroundStyle(.primary)
                                    Text("\(host.address):\(host.port) • \(host.resolution)")
                                        .font(.caption.monospaced())
                                        .foregroundStyle(.secondary)
                                }
                                Spacer()
                                Text("接続")
                                    .font(.subheadline.weight(.semibold))
                                    .foregroundStyle(.blue)
                            }
                            .padding(14)
                            .background(Color(uiColor: .secondarySystemGroupedBackground), in: RoundedRectangle(cornerRadius: 12))
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    private var manualConnectSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("手動接続 (IP アドレス指定)")
                .font(.headline)

            HStack(spacing: 10) {
                TextField("例: 192.168.1.25", text: $state.manualAddress)
                    .textFieldStyle(.roundedBorder)
                    .keyboardType(.decimalPad)
                    .autocorrectionDisabled()
                    .textInputAutocapitalization(.never)

                TextField("9876", text: $state.manualPort)
                    .textFieldStyle(.roundedBorder)
                    .keyboardType(.numberPad)
                    .frame(width: 90)

                Button {
                    state.connectManual()
                } label: {
                    Text("接続")
                        .font(.subheadline.weight(.semibold))
                        .padding(.horizontal, 18)
                        .padding(.vertical, 8)
                }
                .buttonStyle(.borderedProminent)
            }
        }
    }
}
