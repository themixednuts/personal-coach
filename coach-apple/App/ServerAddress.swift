import Foundation

/// Reads an address the way people type one: `my-pc:4330` means `http://my-pc:4330`.
func serverURL(from typed: String) -> URL? {
    let text = typed.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty else { return nil }
    let full = text.contains("://") ? text : "http://\(text)"
    guard let url = URL(string: full),
        let scheme = url.scheme?.lowercased(), scheme == "http" || scheme == "https",
        let host = url.host, !host.isEmpty
    else { return nil }
    return url
}
