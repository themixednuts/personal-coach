import SwiftUI

struct ProbeView: View {
    @State private var rust = CheckResult.notRun
    @State private var health = CheckResult.notRun
    @State private var lidar = CheckResult.notRun
    @State private var server = CheckResult.notRun
    // Saved so a renewal can be seen to keep the app's data.
    @AppStorage("serverAddress") private var address = ""

    private let profile = SigningProfile.ofThisApp()

    var body: some View {
        NavigationStack {
            Form {
                Section("Rust core") {
                    ResultRow(result: rust)
                    Button("Check Rust") { rust = checkRust() }
                }
                Section("Apple Health") {
                    ResultRow(result: health)
                    Button("Read steps") {
                        health = .running
                        Task { health = await checkHealth() }
                    }
                    .disabled(health == .running)
                }
                Section("LiDAR") {
                    ResultRow(result: lidar)
                    Button("Check LiDAR") { lidar = checkLidar() }
                }
                Section("Server") {
                    TextField("http://my-pc:4330", text: $address)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                    ResultRow(result: server)
                    Button("Connect") {
                        server = .running
                        Task { server = await checkServer(address) }
                    }
                    .disabled(server == .running || address.isEmpty)
                }
                Section("This install") {
                    if let profile {
                        LabeledContent("Stops opening") {
                            Text(profile.expires, format: .dateTime.weekday().day().month().hour().minute())
                        }
                        LabeledContent("Health", value: allowed(profile.allowsHealth))
                        LabeledContent("Health in background", value: allowed(profile.allowsHealthInBackground))
                        LabeledContent("Health Records", value: allowed(profile.allowsClinicalRecords))
                    } else {
                        Text("No signing profile found in the app.")
                    }
                }
            }
            .navigationTitle("Coach Probe")
        }
    }

    private func allowed(_ value: Bool) -> String {
        value ? "Allowed" : "Not allowed"
    }
}

private struct ResultRow: View {
    let result: CheckResult

    var body: some View {
        switch result {
        case .notRun:
            Label("Not run yet", systemImage: "circle").foregroundStyle(.secondary)
        case .running:
            HStack {
                ProgressView()
                Text("Checking…")
            }
        case .passed(let detail):
            row("Pass", detail, "checkmark.circle.fill", .green)
        case .failed(let detail):
            row("Fail", detail, "xmark.octagon.fill", .red)
        case .notAvailable(let detail):
            row("Not available", detail, "minus.circle.fill", .orange)
        }
    }

    private func row(_ title: String, _ detail: String, _ icon: String, _ color: Color) -> some View {
        Label {
            VStack(alignment: .leading) {
                Text(title).font(.headline)
                Text(detail).font(.callout).textSelection(.enabled)
            }
        } icon: {
            Image(systemName: icon).foregroundStyle(color)
        }
    }
}
