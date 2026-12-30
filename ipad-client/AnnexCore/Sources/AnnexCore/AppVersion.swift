import Foundation

public struct AppVersion: Equatable, Sendable {
    public let marketingVersion: String
    public let buildNumber: String

    public init(marketingVersion: String, buildNumber: String) {
        self.marketingVersion = marketingVersion
        self.buildNumber = buildNumber
    }

    public init(infoDictionary: [String: Any]?) {
        let short = (infoDictionary?["CFBundleShortVersionString"] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let build = (infoDictionary?["CFBundleVersion"] as? String)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        self.marketingVersion = (short?.isEmpty == false) ? short! : "0.0.0"
        self.buildNumber = (build?.isEmpty == false) ? build! : "0"
    }

    public init(bundle: Bundle = .main) {
        self.init(infoDictionary: bundle.infoDictionary)
    }

    public static var current: AppVersion {
        AppVersion(bundle: .main)
    }

    /// Compact label e.g. "v0.1.1 (2)"
    public var displayString: String {
        "v\(marketingVersion) (\(buildNumber))"
    }

    /// Short label e.g. "v0.1.1"
    public var shortString: String {
        "v\(marketingVersion)"
    }
}
