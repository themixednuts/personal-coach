import AVFoundation
import Foundation
import HealthKit

/// `coach-core` works out the last digit of the barcode 036000291452, which is 2.
func checkRust() -> CheckResult {
    do {
        let digit = try barcodeCheckDigit(body: "03600029145")
        return digit == 2
            ? .passed("The Rust core returned 2, as expected.")
            : .failed("The Rust core returned \(digit). Expected 2.")
    } catch {
        return .failed(error)
    }
}

func checkHealth() async -> CheckResult {
    guard HKHealthStore.isHealthDataAvailable() else {
        return .notAvailable("This device has no Health data.")
    }
    let store = HKHealthStore()
    let steps = HKQuantityType(.stepCount)
    do {
        try await store.requestAuthorization(toShare: [], read: [steps])
        let latest = HKSampleQueryDescriptor(
            predicates: [.quantitySample(type: steps)],
            sortDescriptors: [SortDescriptor(\.endDate, order: .reverse)],
            limit: 1)
        guard let sample = try await latest.result(for: store).first else {
            // HealthKit never says that reading was refused; it just returns nothing.
            return .notAvailable(
                "Health gave no error and no steps. Either reading is turned off for this app, "
                    + "or Health has no steps yet.")
        }
        let count = Int(sample.quantity.doubleValue(for: .count()))
        let time = sample.endDate.formatted(date: .abbreviated, time: .shortened)
        return .passed("Latest entry: \(count) steps, \(time).")
    } catch {
        return .failed(error)
    }
}

func checkLidar() -> CheckResult {
    AVCaptureDevice.default(.builtInLiDARDepthCamera, for: .video, position: .back) == nil
        ? .notAvailable("This device has no LiDAR camera.")
        : .passed("LiDAR camera found.")
}

/// Any HTTP answer proves the phone can reach the server, so the status is shown, not judged.
func checkServer(_ typed: String) async -> CheckResult {
    guard let url = serverURL(from: typed) else {
        return .failed("\"\(typed)\" is not a web address. Example: http://my-pc:4330")
    }
    let settings = URLSessionConfiguration.ephemeral
    settings.timeoutIntervalForRequest = 10
    let session = URLSession(configuration: settings)
    defer { session.finishTasksAndInvalidate() }
    do {
        let (_, response) = try await session.data(from: url)
        guard let http = response as? HTTPURLResponse else {
            return .failed("The reply from \(url.absoluteString) was not HTTP.")
        }
        return .passed("\(url.absoluteString) answered with HTTP \(http.statusCode).")
    } catch {
        return .failed(error)
    }
}
