import SwiftUI

struct SettingsView: View {
    @ObservedObject var bridge: SlateLinkBridge
    @State private var diagnosticsCopied = false
    @State private var copyFeedbackTask: Task<Void, Never>?
    @State private var licenseInput = ""

    var body: some View {
        TabView {
            Form {
                if let snap = bridge.snapshot {
                    Section("Network") {
                        LabeledContent("Server URL", value: snap.server_url)
                        LabeledContent("Short .local URL", value: snap.local_url)
                        LabeledContent("Mode", value: snap.bind_mode == "usb_only_loopback" ? "USB-Only (127.0.0.1)" : "RFC 1918 Local Wi-Fi (\(snap.bind_ip))")
                        LabeledContent("Transport", value: snap.transport_security == "loopback_usb" ? "Isolated Loopback" : "Plain HTTP LAN")
                        Text(snap.diagnostics.ap_isolation_hint)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Toggle("Public Wi-Fi / USB-Only isolation", isOn: Binding(
                            get: { snap.bind_mode == "usb_only_loopback" },
                            set: { bridge.setUsbOnly($0) }
                        ))
                        Toggle("Launch SlateLink at login", isOn: Binding(
                            get: { bridge.launchAtLogin },
                            set: { bridge.setLaunchAtLogin($0) }
                        ))
                        if let err = bridge.launchAtLoginError {
                            Text(err)
                                .font(.caption)
                                .foregroundStyle(WarmPalette.amberText)
                        }
                    }
                    Section("Permissions") {
                        LabeledContent("Screen Recording", value: bridge.screenRecordingGranted ? "Granted" : "Required")
                        LabeledContent("Accessibility Input", value: bridge.accessibilityGranted ? "Granted" : "Required")
                        HStack {
                            Button("Grant Screen Recording") {
                                MediaEngine.requestScreenRecording()
                                bridge.refreshPermissions(force: true)
                            }
                            Button("Grant Accessibility") {
                                MediaEngine.requestAccessibility()
                                bridge.refreshPermissions(force: true)
                            }
                        }
                        if !bridge.screenRecordingGranted {
                            HStack(spacing: 8) {
                                Text("macOS requires relaunching SlateLink once after granting Screen Recording.")
                                    .font(.caption)
                                    .foregroundStyle(.secondary)
                                Spacer()
                                Button("Relaunch SlateLink") {
                                    bridge.relaunchApp()
                                }
                                .controlSize(.small)
                            }
                        }
                    }
                }
            }
            .formStyle(.grouped)
            .tabItem { Label("General", systemImage: "gearshape") }

            Form {
                if let snap = bridge.snapshot {
                    Section("Virtual Display") {
                        LabeledContent("Runtime Probe", value: snap.virtual_display_probe.supported ? "Supported" : "Fallback only")
                        Text(snap.virtual_display_probe.note)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        Toggle("Enable HiDPI Extended Display", isOn: Binding(
                            get: { snap.virtual_display_enabled },
                            set: { bridge.setVirtualDisplay(enabled: $0, placement: snap.display_placement) }
                        ))
                        .disabled(!snap.virtual_display_probe.supported)
                        Picker("Placement", selection: Binding(
                            get: { snap.display_placement },
                            set: { bridge.setVirtualDisplay(enabled: snap.virtual_display_enabled, placement: $0) }
                        )) {
                            Text("Left").tag("left")
                            Text("Right").tag("right")
                            Text("Above").tag("above")
                            Text("Below").tag("below")
                        }
                    }
                    Section("Sharpness & Audio") {
                        Toggle("Hybrid 4:4:4 static-frame text sharpen (150 ms)", isOn: Binding(
                            get: { snap.static_sharpen_enabled },
                            set: { bridge.setStaticSharpen($0) }
                        ))
                        Toggle("Keep Mac awake while connected", isOn: Binding(
                            get: { snap.keep_awake_enabled },
                            set: { bridge.setKeepAwake($0) }
                        ))
                        Toggle("Stream Mac Sound to connected devices", isOn: Binding(
                            get: { snap.audio_stream_enabled },
                            set: { bridge.setAudioStream($0) }
                        ))
                        Toggle("Mute local Mac speakers while streaming", isOn: Binding(
                            get: { snap.mute_local_speakers },
                            set: { bridge.setMuteLocalSpeakers($0) }
                        ))
                        .disabled(!snap.audio_stream_enabled)
                        LabeledContent("Audio Backend", value: bridge.audioTapActive ? "Core Audio Process Tap (Active)" : snap.audio_capability.backend)
                        Text(bridge.audioTapActive ? "Streaming 48 kHz stereo PCM with live local mute control." : "Driverless capture via Core Audio Process Tap (macOS 14.2+) with ScreenCaptureKit fallback.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .formStyle(.grouped)
            .tabItem { Label("Display & Audio", systemImage: "display") }

            Form {
                if let snap = bridge.snapshot {
                    Section("Privacy & Diagnostics") {
                        Toggle("Enable bidirectional clipboard sync (opt-in)", isOn: Binding(
                            get: { snap.clipboard_sync_enabled },
                            set: { bridge.setClipboardSync($0) }
                        ))
                        Toggle("Check for updates automatically (opt-in)", isOn: Binding(
                            get: { snap.update_check_opt_in },
                            set: { bridge.setUpdateCheckOptIn($0) }
                        ))
                        LabeledContent("License Tier", value: snap.license_tier)
                        HStack {
                            TextField("SL1.<payload>.<sig>", text: $licenseInput)
                                .textFieldStyle(.roundedBorder)
                            Button("Activate") { bridge.activateLicense(licenseInput) }
                        }
                        if let fb = bridge.licenseFeedback {
                            Text(fb).font(.caption).foregroundStyle(.secondary)
                        }
                        LabeledContent("Telemetry", value: "Disabled")
                        LabeledContent("Cloud relay", value: "None (local only)")
                        HStack {
                            Text("Copy a local-only troubleshooting summary to clipboard.")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            Spacer()
                            Button {
                                bridge.copyDiagnostics()
                                diagnosticsCopied = true
                                copyFeedbackTask?.cancel()
                                copyFeedbackTask = Task { @MainActor in
                                    try? await Task.sleep(for: .seconds(2))
                                    if !Task.isCancelled {
                                        diagnosticsCopied = false
                                    }
                                }
                            } label: {
                                Label(
                                    diagnosticsCopied ? "Copied" : "Copy Diagnostics",
                                    systemImage: diagnosticsCopied ? "checkmark" : "doc.on.doc"
                                )
                            }
                            .controlSize(.small)
                        }
                    }
                    Section("Trusted Devices") {
                        if snap.trusted_devices.isEmpty {
                            Text("No paired devices yet.")
                                .foregroundStyle(.secondary)
                        } else {
                            ForEach(snap.trusted_devices) { dev in
                                HStack {
                                    VStack(alignment: .leading) {
                                        Text(dev.device_name)
                                        Text(dev.last_ip).font(.caption).foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button("Revoke") { bridge.revokeDevice(dev.device_id) }
                                        .foregroundStyle(WarmPalette.err)
                                }
                            }
                        }
                    }
                    Section("Live Counters & SLOs") {
                        LabeledContent("Host Memory (RSS)", value: String(format: "%.1f MB (SLO ≤%d/%d MB)", snap.metrics.rss_mb, snap.metrics.idle_rss_slo_mb, snap.metrics.active_rss_slo_mb))
                        LabeledContent("Capture Backend", value: snap.metrics.capture_backend)
                        LabeledContent("Hardware Encoder", value: snap.metrics.hardware_encoder)
                        LabeledContent("Bonjour (_slatelink._tcp)", value: snap.metrics.bonjour_advertised ? "Published" : "LAN IP / USB-Only")
                        LabeledContent("Trial Remaining", value: "\(snap.trial_days_remaining) days")
                        LabeledContent("Live Frames Sent", value: "\(snap.frames_sent)")
                        LabeledContent("4:4:4 Sharp Frames", value: "\(snap.sharp_frames_sent)")
                        LabeledContent("Static Idle Suppressed", value: "\(snap.static_suppressed_frames)")
                        LabeledContent("Stylus Watchdog Releases", value: "\(snap.watchdog_auto_releases)")
                    }
                }
            }
            .formStyle(.grouped)
            .tabItem { Label("Privacy", systemImage: "lock.shield") }
        }
        .padding(12)
        .frame(width: 520, height: 480)
        .tint(WarmPalette.accent)
        .onDisappear {
            copyFeedbackTask?.cancel()
            copyFeedbackTask = nil
        }
    }
}
