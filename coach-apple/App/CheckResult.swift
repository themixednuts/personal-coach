import Foundation

enum CheckResult: Equatable {
    case notRun
    case running
    case passed(String)
    case failed(String)
    case notAvailable(String)

    static func failed(_ error: Error) -> CheckResult {
        .failed(describe(error))
    }
}

/// The message plus its domain and code, which is what identifies a signing or permission fault.
func describe(_ error: Error) -> String {
    let nsError = error as NSError
    var text = "\(nsError.localizedDescription) [\(nsError.domain) \(nsError.code)]"
    if let cause = nsError.userInfo[NSUnderlyingErrorKey] as? NSError {
        text += "\nCaused by: \(cause.localizedDescription) [\(cause.domain) \(cause.code)]"
    }
    return text
}
