import Foundation

public enum AppLanguage: String, CaseIterable, Identifiable, Sendable {
    case english = "en"
    case japanese = "ja"

    public var id: String { rawValue }

    public var shortLabel: String {
        switch self {
        case .english: "EN"
        case .japanese: "日本語"
        }
    }

    public var displayName: String {
        switch self {
        case .english: "English"
        case .japanese: "日本語"
        }
    }

    public var toggled: AppLanguage {
        switch self {
        case .english: .japanese
        case .japanese: .english
        }
    }

    public static let storageKey = "annex.appLanguage"

    public static func resolveInitial(
        storedRawValue: String?,
        preferredLanguages: [String] = Locale.preferredLanguages
    ) -> AppLanguage {
        if let storedRawValue, let stored = AppLanguage(rawValue: storedRawValue) {
            return stored
        }
        if let first = preferredLanguages.first?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased(),
           first.hasPrefix("ja") {
            return .japanese
        }
        return .english
    }

    public static func load(
        from defaults: UserDefaults = .standard,
        preferredLanguages: [String] = Locale.preferredLanguages
    ) -> AppLanguage {
        resolveInitial(
            storedRawValue: defaults.string(forKey: storageKey),
            preferredLanguages: preferredLanguages
        )
    }

    public func save(to defaults: UserDefaults = .standard) {
        defaults.set(rawValue, forKey: Self.storageKey)
    }
}

public struct AppStrings: Sendable {
    public let language: AppLanguage

    public init(language: AppLanguage) {
        self.language = language
    }

    private var isJa: Bool { language == .japanese }

    // MARK: - Lobby Header & Toolbar

    public func appVersionAccessibility(_ version: String) -> String {
        isJa ? "アプリバージョン \(version)" : "App version \(version)"
    }

    public var languagePickerAccessibility: String {
        isJa ? "言語" : "Language"
    }

    public var headerTitle: String {
        isJa ? "Windows 11 拡張ディスプレイ" : "Windows 11 Extended Display"
    }

    public var headerSubtitle: String {
        isJa
            ? "iPad Air 11-inch (M4) • 2360×1640 @ 60Hz • 超低遅延 VideoToolbox + Metal"
            : "iPad Air 11-inch (M4) • 2360×1640 @ 60Hz • Ultra-low-latency VideoToolbox + Metal"
    }

    // MARK: - USB-C Status Banner

    public var usbReadyTitle: String {
        isJa ? "USB-C 有線待機中 (最速モード)" : "USB-C Wired Ready (Fastest)"
    }

    public var usbInitializingTitle: String {
        isJa ? "USB-C 待機ポートを初期化中…" : "Initializing USB-C listener…"
    }

    public var usbBannerDescription: String {
        isJa
            ? "USB-C ケーブルで Windows PC に接続し、ホストアプリを起動すると自動で画面拡張が始まります。"
            : "Connect your iPad to your Windows PC with a USB-C cable and launch the host app to extend automatically."
    }

    // MARK: - Profile Picker

    public var profileSectionTitle: String {
        isJa ? "希望解像度プロファイル" : "Preferred Resolution Profile"
    }

    // MARK: - Wi-Fi PIN

    public var wifiPinSectionTitle: String {
        isJa ? "Wi-Fi 接続用 PIN" : "Wi-Fi Connection PIN"
    }

    public var wifiPinDescription: String {
        isJa
            ? "Wi-Fi 接続時のみ必要（USB-C では不要）。Windows ホスト起動時に表示される PIN を入力してください。"
            : "Required for Wi-Fi only (not needed for USB-C). Enter the PIN shown by the Windows host."
    }

    public var wifiPinPlaceholder: String {
        isJa ? "例: 123456" : "e.g. 123456"
    }

    public var hidePinAccessibility: String {
        isJa ? "PIN を隠す" : "Hide PIN"
    }

    public var showPinAccessibility: String {
        isJa ? "PIN を表示" : "Show PIN"
    }

    // MARK: - Discovered Hosts

    public var discoveredHostsTitle: String {
        isJa ? "同じ Wi-Fi 上の Windows PC" : "Windows PCs on This Wi-Fi"
    }

    public var searchingHosts: String {
        isJa
            ? "ホストを検索中…（Windows 側で annex-host.exe を起動してください）"
            : "Searching for hosts… (Start annex-host.exe on Windows with Wi-Fi enabled)"
    }

    public var connectButton: String {
        isJa ? "接続" : "Connect"
    }

    // MARK: - Manual Connect

    public var manualConnectTitle: String {
        isJa ? "手動接続 (IP アドレス指定)" : "Manual Connect (IP Address)"
    }

    public var manualAddressPlaceholder: String {
        isJa ? "例: 192.168.1.25" : "e.g. 192.168.1.25"
    }

    // MARK: - Connection Status & Errors

    public func connectingTo(_ target: String) -> String {
        isJa ? "\(target) に接続中…" : "Connecting to \(target)…"
    }

    public var errorEmptyHostAddress: String {
        isJa ? "ホストのIPアドレスを入力してください。" : "Please enter the host IP address."
    }

    public func errorConnectionFailed(_ detail: String) -> String {
        isJa ? "接続に失敗しました: \(detail)" : "Connection failed: \(detail)"
    }

    public var errorProtocolError: String {
        isJa ? "プロトコルエラーで切断しました。" : "Disconnected due to a protocol error."
    }

    public var errorInvalidAuthChallenge: String {
        isJa ? "認証チャレンジの形式が不正です。" : "Invalid authentication challenge format."
    }

    public var errorPinRequired: String {
        isJa
            ? "ホストが Wi-Fi PIN 認証を要求しています。Windows ホストに表示された PIN を入力してから再接続してください。"
            : "This host requires Wi-Fi PIN authentication. Enter the PIN shown on the Windows host and reconnect."
    }

    public var errorPinAuthFailed: String {
        isJa
            ? "PIN 認証に失敗しました。Windows ホストに表示されている PIN を確認してください。"
            : "PIN authentication failed. Please check the PIN shown on the Windows host."
    }

    // MARK: - Floating HUD

    public var hudConnectedFallback: String {
        isJa ? "接続中" : "Connected"
    }

    public var hudRequestKeyframe: String {
        isJa ? "キーフレームを再要求" : "Request Keyframe"
    }

    public var hudToggleTouchInput: String {
        isJa ? "タッチ入力の切替" : "Toggle Touch Input"
    }

    public var hudToggleLanguage: String {
        isJa ? "言語を切替" : "Switch Language"
    }

    public var hudDisconnect: String {
        isJa ? "切断" : "Disconnect"
    }
}
