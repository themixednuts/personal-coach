import Foundation

/// The provisioning profile the signing tool put in the app. It says when this install stops
/// opening and which Health permissions Apple allowed for the account.
struct SigningProfile {
    let expires: Date
    let entitlements: [String: Any]

    /// The profile is a signed envelope with a plain property list inside it.
    init?(data: Data) {
        guard let start = data.range(of: Data("<?xml".utf8)),
            let end = data.range(of: Data("</plist>".utf8), in: start.lowerBound..<data.endIndex),
            let plist = try? PropertyListSerialization.propertyList(
                from: Data(data[start.lowerBound..<end.upperBound]), format: nil) as? [String: Any],
            let expires = plist["ExpirationDate"] as? Date
        else { return nil }
        self.expires = expires
        self.entitlements = plist["Entitlements"] as? [String: Any] ?? [:]
    }

    static func ofThisApp() -> SigningProfile? {
        guard let url = Bundle.main.url(forResource: "embedded", withExtension: "mobileprovision"),
            let data = try? Data(contentsOf: url)
        else { return nil }
        return SigningProfile(data: data)
    }

    var allowsHealth: Bool {
        entitlements["com.apple.developer.healthkit"] as? Bool == true
    }

    var allowsHealthInBackground: Bool {
        entitlements["com.apple.developer.healthkit.background-delivery"] as? Bool == true
    }

    /// Apple uses a list of names here, but a profile can also hold a single wildcard string.
    var allowsClinicalRecords: Bool {
        let value = entitlements["com.apple.developer.healthkit.access"]
        let names = value as? [String] ?? (value as? String).map { [$0] } ?? []
        return names.contains("health-records") || names.contains("*")
    }
}
