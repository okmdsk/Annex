import AnnexCore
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
        let s = state.strings
        return NavigationStack {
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
                            Text(s.connectingTo(target))
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, alignment: .center)
                        .padding(.top, 4)
                    }

                    if case .failed(let error) = state.phase {
                        Label(error.localizedMessage(using: s), systemImage: "exclamationmark.triangle.fill")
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
            .navigationTitle("Annex")
            .toolbar {
                ToolbarItem(placement: .topBarTrailing) {
                    languageSwitcher
                }
            }
        }
    }

    private var languageSwitcher: some View {
        HStack(spacing: 2) {
            ForEach(AppLanguage.allCases) { lang in
                let selected = (state.language == lang)
                Button {
                    state.language = lang
                } label: {
                    Text(lang.shortLabel)
                        .font(.caption.weight(.semibold))
                        .lineLimit(1)
                        .fixedSize()
                        .foregroundStyle(selected ? .primary : .secondary)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 4)
                        .background(selected ? Color.blue.opacity(0.28) : Color.clear, in: Capsule())
                }
                .buttonStyle(.plain)
            }
        }
        .fixedSize()
        .padding(2)
        .background(Color.secondary.opacity(0.16), in: Capsule())
        .accessibilityElement(children: .contain)
        .accessibilityLabel(state.strings.languagePickerAccessibility)
    }

    private var versionBadge: some View {
        Text(appVersion.displayString)
            .font(.caption.monospaced().weight(.semibold))
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .fixedSize()
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(Color.secondary.opacity(0.16), in: Capsule())
            .accessibilityLabel(state.strings.appVersionAccessibility(appVersion.displayString))
    }

    private var headerCard: some View {
        let s = state.strings
        return HStack(alignment: .center, spacing: 16) {
            Image(systemName: "rectangle.on.rectangle.angled")
                .font(.system(size: 38))
                .foregroundStyle(.blue)
                .frame(width: 60, height: 60)
                .background(Color.blue.opacity(0.15), in: RoundedRectangle(cornerRadius: 14))

            VStack(alignment: .leading, spacing: 4) {
                Text(s.headerTitle)
                    .font(.title2.weight(.bold))
                Text(s.headerSubtitle)
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
            }

            Spacer(minLength: 12)

            versionBadge
        }
    }

    private var usbStatusBanner: some View {
        let s = state.strings
        return HStack(spacing: 14) {
            Image(systemName: "cable.connector")
                .font(.title2)
                .foregroundStyle(state.isUSBListenerReady ? .green : .secondary)

            VStack(alignment: .leading, spacing: 3) {
                Text(state.isUSBListenerReady ? s.usbReadyTitle : s.usbInitializingTitle)
                    .font(.headline)
                Text(s.usbBannerDescription)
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
        let s = state.strings
        return VStack(alignment: .leading, spacing: 10) {
            Text(s.profileSectionTitle)
                .font(.headline)

            HStack(spacing: 12) {
                ForEach(DisplayProfile.presets) { profile in
                    let selected = (profile == state.selectedProfile)
                    Button {
                        state.selectedProfile = profile
                    } label: {
                        VStack(alignment: .leading, spacing: 4) {
                            Text(profile.localizedTitle(for: state.language))
                                .font(.subheadline.weight(.semibold))
                                .foregroundStyle(.primary)
                            Text(profile.localizedSubtitle(for: state.language))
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
        let s = state.strings
        return VStack(alignment: .leading, spacing: 8) {
            Text(s.wifiPinSectionTitle)
                .font(.headline)

            Text(s.wifiPinDescription)
                .font(.caption)
                .foregroundStyle(.secondary)

            HStack(spacing: 10) {
                Group {
                    if showWiFiPin {
                        TextField(s.wifiPinPlaceholder, text: $state.wifiPin)
                    } else {
                        SecureField(s.wifiPinPlaceholder, text: $state.wifiPin)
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
                .accessibilityLabel(showWiFiPin ? s.hidePinAccessibility : s.showPinAccessibility)
            }
        }
    }

    private var discoveredHostsSection: some View {
        let s = state.strings
        return VStack(alignment: .leading, spacing: 10) {
            HStack {
                Text(s.discoveredHostsTitle)
                    .font(.headline)
                Spacer()
                ProgressView()
                    .scaleEffect(0.8)
            }

            if state.discoveredHosts.isEmpty {
                HStack(spacing: 10) {
                    Image(systemName: "wifi")
                        .foregroundStyle(.secondary)
                    Text(s.searchingHosts)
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
                                Text(s.connectButton)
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
        let s = state.strings
        return VStack(alignment: .leading, spacing: 10) {
            Text(s.manualConnectTitle)
                .font(.headline)

            HStack(spacing: 10) {
                TextField(s.manualAddressPlaceholder, text: $state.manualAddress)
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
                    Text(s.connectButton)
                        .font(.subheadline.weight(.semibold))
                        .padding(.horizontal, 18)
                        .padding(.vertical, 8)
                }
                .buttonStyle(.borderedProminent)
            }
        }
    }
}
