import SwiftUI

struct MenuBarView: View {
    @ObservedObject var bridge: SlateLinkBridge
    let openDashboard: () -> Void
    let openSettings: () -> Void
    @State private var copied = false

    private var statusIndicatorColor: Color {
        WarmPalette.statusColor(for: bridge)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(spacing: 10) {
                BrandIconView(size: 28)
                VStack(alignment: .leading, spacing: 1) {
                    Text("SlateLink")
                        .font(.system(size: 14, weight: .bold))
                    Text(bridge.statusSummary)
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                Spacer()
                Circle()
                    .fill(statusIndicatorColor)
                    .frame(width: 8, height: 8)
            }

            if let pending = bridge.snapshot?.pending_pairings.first {
                VStack(alignment: .leading, spacing: 6) {
                    Text("Allow \(pending.device_name)?")
                        .font(.caption.weight(.semibold))
                    HStack {
                        Text(pending.sas_code)
                            .font(.system(size: 20, weight: .bold, design: .rounded).monospacedDigit())
                            .foregroundStyle(WarmPalette.accent)
                        Spacer()
                        Button("Reject") { bridge.rejectPairing(pending.request_id) }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        Button("Allow") { bridge.approvePairing(pending.request_id) }
                            .buttonStyle(.borderedProminent)
                            .tint(WarmPalette.accent)
                            .controlSize(.small)
                    }
                }
                .padding(8)
                .background(WarmPalette.accentSoft, in: RoundedRectangle(cornerRadius: 10))
            }

            if let snap = bridge.snapshot {
                HStack(spacing: 12) {
                    if let qr = bridge.qrImage {
                        Image(nsImage: qr)
                            .interpolation(.none)
                            .resizable()
                            .frame(width: 88, height: 88)
                            .padding(4)
                            .background(Color.white, in: RoundedRectangle(cornerRadius: 8))
                            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.black.opacity(0.08), lineWidth: 1))
                    }
                    VStack(alignment: .leading, spacing: 5) {
                        Text(snap.server_url)
                            .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                            .lineLimit(2)
                        Text(snap.local_url)
                            .font(.system(size: 10, design: .monospaced))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                        HStack(spacing: 6) {
                            Button(copied ? "Copied" : "Copy") {
                                bridge.copyUrl()
                                copied = true
                                DispatchQueue.main.asyncAfter(deadline: .now() + 1.6) { copied = false }
                            }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                            Button("New code") { bridge.rotatePairingCode() }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                        }
                        Text("Refreshes in \(bridge.formattedPairingCountdown)")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                }

                Divider()

                HStack {
                    Button {
                        bridge.setPaused(!bridge.isPaused)
                    } label: {
                        Label(bridge.isPaused ? "Resume" : "Pause", systemImage: bridge.isPaused ? "play.fill" : "pause.fill")
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Toggle("Keep awake", isOn: Binding(
                        get: { snap.keep_awake_enabled },
                        set: { bridge.setKeepAwake($0) }
                    ))
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .tint(WarmPalette.accent)
                }

                Toggle("Use as Second Display", isOn: Binding(
                    get: { snap.virtual_display_enabled },
                    set: { bridge.setVirtualDisplay(enabled: $0, placement: snap.display_placement) }
                ))
                .font(.caption)
                .tint(WarmPalette.accent)
                .disabled(!snap.virtual_display_probe.supported)

                if !snap.active_sessions.isEmpty {
                    Divider()
                    ForEach(snap.active_sessions) { sess in
                        HStack {
                            Circle().fill(WarmPalette.accent).frame(width: 6, height: 6)
                            Text(sess.device_name).font(.caption.weight(.medium))
                            Spacer()
                            Button("Revoke") { bridge.revokeDevice(sess.device_id) }
                                .buttonStyle(.borderless)
                                .font(.caption2)
                                .foregroundStyle(WarmPalette.err)
                        }
                    }
                }
            }

            Divider()

            HStack {
                Button("Open Dashboard") { openDashboard() }
                    .buttonStyle(.borderedProminent)
                    .tint(WarmPalette.accent)
                    .controlSize(.small)
                Spacer()
                Button("Settings") { openSettings() }
                    .buttonStyle(.borderless)
                    .font(.caption)
                Button("Quit") { NSApplication.shared.terminate(nil) }
                    .buttonStyle(.borderless)
                    .font(.caption)
            }
        }
        .padding(14)
        .frame(width: 316)
    }
}
