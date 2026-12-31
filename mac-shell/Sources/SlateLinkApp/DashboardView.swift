import SwiftUI

enum DashboardTab: String, CaseIterable, Identifiable {
    case overview
    case devices
    case permissions
    case streaming
    case general
    case privacy

    var id: String { rawValue }

    var label: String {
        switch self {
        case .overview: return "Overview"
        case .devices: return "Devices"
        case .permissions: return "Permissions"
        case .streaming: return "Streaming"
        case .general: return "General"
        case .privacy: return "Privacy"
        }
    }

    var icon: String {
        switch self {
        case .overview: return "dot.radiowaves.left.and.right"
        case .devices: return "iphone"
        case .permissions: return "lock.shield"
        case .streaming: return "display"
        case .general: return "gearshape"
        case .privacy: return "hand.raised"
        }
    }
}

struct DashboardView: View {
    @ObservedObject var bridge: SlateLinkBridge
    @State private var selectedTab: DashboardTab = .overview
    @State private var hoveredTab: DashboardTab?
    @State private var copiedUrl = false
    @State private var copiedDiagnostics = false

    private var devicesBadgeCount: Int {
        guard let snap = bridge.snapshot else { return 0 }
        return snap.pending_pairings.count + snap.active_sessions.count
    }

    var body: some View {
        HStack(spacing: 0) {
            sidebar
            Divider().overlay(WarmPalette.border)
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    if let pending = bridge.snapshot?.pending_pairings.first, selectedTab != .devices {
                        pendingApprovalBanner(pending)
                    }
                    content
                }
                .padding(.horizontal, 24)
                .padding(.top, 34)
                .padding(.bottom, 24)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .background(WarmPalette.canvas)
        }
        .frame(minWidth: 840, minHeight: 560)
        .background(WarmPalette.canvas)
    }

    private var sidebar: some View {
        VStack(alignment: .leading, spacing: 18) {
            // Brand header (clears macOS traffic lights in fullSizeContentView window)
            HStack(spacing: 10) {
                BrandIconView(size: 32)
                VStack(alignment: .leading, spacing: 1) {
                    Text("SlateLink")
                        .font(.system(size: 15, weight: .bold))
                        .foregroundStyle(WarmPalette.ink)
                    Text("Touchscreen for Mac")
                        .font(.system(size: 11))
                        .foregroundStyle(WarmPalette.inkSecondary)
                }
            }
            .padding(.horizontal, 8)
            .padding(.top, 30)

            // Navigation items
            VStack(spacing: 4) {
                ForEach(DashboardTab.allCases) { tab in
                    sidebarItem(tab)
                }
            }

            Spacer()

            // Live port & connection footer card
            VStack(alignment: .leading, spacing: 4) {
                HStack(spacing: 6) {
                    Circle()
                        .fill(statusDotColor)
                        .frame(width: 8, height: 8)
                    Text(footerStatusTitle)
                        .font(.system(size: 12, weight: .semibold))
                        .foregroundStyle(WarmPalette.ink)
                }
                if let snap = bridge.snapshot {
                    Text("PORT \(String(snap.port)) · \(snap.bind_mode == "usb_only_loopback" ? "USB-ONLY" : "LOCAL WI-FI")")
                        .font(.system(size: 10, weight: .medium).monospacedDigit())
                        .foregroundStyle(WarmPalette.inkSecondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(12)
            .background(WarmPalette.card, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
        }
        .padding(14)
        .frame(width: 214)
        .background(WarmPalette.sidebar)
    }

    private func sidebarItem(_ tab: DashboardTab) -> some View {
        let isSelected = selectedTab == tab
        let isHovered = hoveredTab == tab
        let badge: (Int, Color)? = {
            if tab == .devices && devicesBadgeCount > 0 {
                return (devicesBadgeCount, WarmPalette.accentDark)
            }
            if tab == .permissions && bridge.missingPermissionsCount > 0 {
                return (bridge.missingPermissionsCount, WarmPalette.amberText)
            }
            return nil
        }()

        return Button {
            selectedTab = tab
        } label: {
            HStack(spacing: 9) {
                Image(systemName: tab.icon)
                    .font(.system(size: 13, weight: isSelected ? .semibold : .medium))
                    .foregroundStyle(isSelected ? WarmPalette.accentDark : WarmPalette.inkSecondary)
                    .frame(width: 18)
                Text(tab.label)
                    .font(.system(size: 13, weight: isSelected ? .semibold : .medium))
                    .foregroundStyle(isSelected ? WarmPalette.ink : WarmPalette.inkSecondary)
                Spacer()
                if let (count, color) = badge {
                    Text("\(count)")
                        .font(.system(size: 10, weight: .bold).monospacedDigit())
                        .foregroundStyle(.white)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(color, in: Capsule())
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .fill(isSelected ? WarmPalette.card : (isHovered ? Color.black.opacity(0.04) : Color.clear))
                    .shadow(color: isSelected ? Color.black.opacity(0.05) : .clear, radius: 4, y: 1)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 9, style: .continuous)
                    .stroke(isSelected ? WarmPalette.border : Color.clear, lineWidth: 1)
            )
            .contentShape(RoundedRectangle(cornerRadius: 9, style: .continuous))
        }
        .buttonStyle(.plain)
        .onHover { inside in
            hoveredTab = inside ? tab : (hoveredTab == tab ? nil : hoveredTab)
        }
    }

    @ViewBuilder
    private var content: some View {
        switch selectedTab {
        case .overview:
            overviewTab
        case .devices:
            devicesTab
        case .permissions:
            permissionsTab
        case .streaming:
            streamingTab
        case .general:
            generalTab
        case .privacy:
            privacyTab
        }
    }

    // MARK: - Overview
    private var overviewTab: some View {
        VStack(alignment: .leading, spacing: 20) {
            heroBanner
            if let snap = bridge.snapshot {
                pairDeviceCard(snap)
            } else {
                pairLoadingCard
            }
            howPairingWorksSection
        }
    }

    private var pairLoadingCard: some View {
        HStack(spacing: 14) {
            ProgressView()
                .controlSize(.small)
            VStack(alignment: .leading, spacing: 2) {
                Text("Starting local pairing server…")
                    .font(.system(size: 13.5, weight: .semibold))
                    .foregroundStyle(WarmPalette.ink)
                Text(bridge.statusLine)
                    .font(.system(size: 12))
                    .foregroundStyle(WarmPalette.inkSecondary)
            }
            Spacer()
        }
        .padding(22)
        .frame(minHeight: 120)
        .background(WarmPalette.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
    }

    private var heroBanner: some View {
        let active = bridge.snapshot?.active_sessions.first
        let isLive = active != nil && !bridge.isPaused
        let fps = bridge.snapshot?.metrics.actual_fps ?? 0
        let bannerTitle: String = {
            if let active, !bridge.isPaused {
                return "In use by \(active.device_name)"
            }
            return bridge.isPaused ? "Sharing paused" : "Ready to connect"
        }()

        let isUsbOnly = bridge.snapshot?.bind_mode == "usb_only_loopback"
        let liveSubtitle = isUsbOnly
            ? "Streaming this Mac's screen over isolated USB loopback"
            : "Streaming this Mac's screen directly over local Wi-Fi"

        return HStack(spacing: 16) {
            Circle()
                .fill(Color.white.opacity(isLive ? 0.22 : 0.16))
                .frame(width: 52, height: 52)
                .overlay(
                    Image(systemName: isLive ? "hand.tap.fill" : (bridge.isPaused ? "pause.fill" : "wifi"))
                        .font(.system(size: 22, weight: .semibold))
                        .foregroundStyle(.white)
                )
            VStack(alignment: .leading, spacing: 4) {
                Text(bannerTitle)
                    .font(.system(size: 19, weight: .bold))
                    .foregroundStyle(.white)
                Text(isLive ? liveSubtitle : (bridge.isPaused ? "Connected devices see a blank screen until you resume" : "Scan the QR code below from any phone, tablet, or browser"))
                    .font(.system(size: 12.5))
                    .foregroundStyle(Color.white.opacity(0.9))
                if let active {
                    HStack(spacing: 8) {
                        HStack(spacing: 5) {
                            Image(systemName: "iphone")
                                .font(.system(size: 10))
                            Text(active.device_name)
                            if fps > 0 {
                                Text("· \(fps) fps")
                                    .monospacedDigit()
                            }
                        }
                        .font(.system(size: 11, weight: .semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3)
                        .background(Color.white.opacity(0.2), in: Capsule())
                    }
                    .padding(.top, 2)
                }
            }
            Spacer()
            Button {
                bridge.setPaused(!bridge.isPaused)
            } label: {
                Label(bridge.isPaused ? "Resume" : "Pause", systemImage: bridge.isPaused ? "play.fill" : "pause.fill")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundStyle(isLive ? WarmPalette.accentDark : WarmPalette.ink)
                    .padding(.horizontal, 14)
                    .padding(.vertical, 7)
                    .background(Color.white, in: Capsule())
                    .contentShape(Capsule())
            }
            .buttonStyle(.plain)
        }
        .padding(20)
        .background(
            RoundedRectangle(cornerRadius: 18, style: .continuous)
                .fill(
                    LinearGradient(
                        colors: isLive
                            ? [WarmPalette.accentDark, Color(red: 0.925, green: 0.408, blue: 0.149)]
                            : (bridge.isPaused
                                ? [Color(red: 0.42, green: 0.38, blue: 0.34), Color(red: 0.52, green: 0.47, blue: 0.43)]
                                : [Color(red: 0.14, green: 0.12, blue: 0.11), Color(red: 0.23, green: 0.20, blue: 0.18)]),
                        startPoint: .topLeading,
                        endPoint: .bottomTrailing
                    )
                )
        )
        .shadow(color: (isLive ? WarmPalette.accent : Color.black).opacity(0.18), radius: 14, y: 6)
    }

    private func pairDeviceCard(_ snap: HostSnapshotModel) -> some View {
        VStack(alignment: .leading, spacing: 16) {
            HStack(alignment: .top, spacing: 22) {
                // QR code with centered SlateLink emblem
                ZStack {
                    RoundedRectangle(cornerRadius: 14, style: .continuous)
                        .fill(Color.white)
                        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
                    if let qr = bridge.qrImage {
                        Image(nsImage: qr)
                            .interpolation(.none)
                            .resizable()
                            .scaledToFit()
                            .padding(12)
                    }
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .fill(Color.white)
                        .frame(width: 36, height: 36)
                        .shadow(color: Color.black.opacity(0.08), radius: 4, y: 1)
                        .overlay(BrandIconView(size: 28))
                }
                .frame(width: 176, height: 176)

                // Instructions + manual URL
                VStack(alignment: .leading, spacing: 10) {
                    HStack {
                        Text("Pair a new device")
                            .font(.system(size: 18, weight: .bold))
                            .foregroundStyle(WarmPalette.ink)
                        Spacer()
                        Text("Browser · Zero Install")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(WarmPalette.accentDark)
                            .padding(.horizontal, 9)
                            .padding(.vertical, 4)
                            .background(WarmPalette.accentSoft, in: Capsule())
                    }

                    Text("Scan this code with your phone or tablet camera. It carries a one-time secret that refreshes after use or every 10 minutes.")
                        .font(.system(size: 12.5))
                        .foregroundStyle(WarmPalette.inkSecondary)

                    VStack(alignment: .leading, spacing: 6) {
                        stepRow(1, "Point your iPhone, iPad, or Android camera at this QR code.")
                        stepRow(2, "Enter a name for the device and tap Request access.")
                        stepRow(3, "Confirm the 6-digit code here and click Allow.")
                    }
                    .padding(.vertical, 2)

                    VStack(alignment: .leading, spacing: 6) {
                        Text("OR CONNECT MANUALLY")
                            .font(.system(size: 10, weight: .bold))
                            .foregroundStyle(WarmPalette.inkSecondary)
                            .tracking(0.6)
                        HStack(spacing: 8) {
                            Text(snap.server_url)
                                .font(.system(size: 12.5, weight: .semibold, design: .monospaced))
                                .foregroundStyle(WarmPalette.ink)
                                .lineLimit(1)
                                .truncationMode(.middle)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(WarmPalette.subtle, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                            Button(copiedUrl ? "Copied" : "Copy") {
                                bridge.copyUrl()
                                copiedUrl = true
                                DispatchQueue.main.asyncAfter(deadline: .now() + 1.8) { copiedUrl = false }
                            }
                            .buttonStyle(WarmSecondaryButtonStyle())
                            .fixedSize(horizontal: true, vertical: false)
                            Button("Open") {
                                if let url = URL(string: snap.server_url) {
                                    NSWorkspace.shared.open(url)
                                }
                            }
                            .buttonStyle(WarmSecondaryButtonStyle())
                            .fixedSize(horizontal: true, vertical: false)
                        }
                    }

                    HStack(spacing: 12) {
                        Button {
                            bridge.rotatePairingCode()
                        } label: {
                            Label("New code", systemImage: "arrow.clockwise")
                        }
                        .buttonStyle(WarmSecondaryButtonStyle())
                        Text("Refreshes in \(bridge.formattedPairingCountdown)")
                            .font(.system(size: 11.5).monospacedDigit())
                            .foregroundStyle(WarmPalette.inkSecondary)
                    }
                    .padding(.top, 2)
                }
            }
        }
        .padding(22)
        .background(WarmPalette.card, in: RoundedRectangle(cornerRadius: 18, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 18, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
        .shadow(color: Color.black.opacity(0.03), radius: 10, y: 3)
    }

    private func stepRow(_ num: Int, _ text: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Text("\(num)")
                .font(.system(size: 10.5, weight: .bold).monospacedDigit())
                .foregroundStyle(WarmPalette.accentDark)
                .frame(width: 18, height: 18)
                .background(WarmPalette.accentSoft, in: Circle())
            Text(text)
                .font(.system(size: 12))
                .foregroundStyle(WarmPalette.ink)
        }
    }

    private var howPairingWorksSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("How pairing works")
                .font(.system(size: 14, weight: .bold))
                .foregroundStyle(WarmPalette.ink)
            HStack(spacing: 12) {
                infoCard(
                    icon: "qrcode.viewfinder",
                    title: "Scan to pair",
                    body: "The QR code carries a one-time nonce so pairing is fast and nobody else can reuse it."
                )
                infoCard(
                    icon: "number.square",
                    title: "Confirm a 6-digit code",
                    body: "Check that the 6-digit SAS code matches on both screens before clicking Allow here."
                )
                infoCard(
                    icon: "lock.fill",
                    title: "Private by design",
                    body: "Direct over your Wi-Fi or USB tunnel. No accounts, no cloud relay. Revoke any device anytime."
                )
            }
        }
    }

    private func infoCard(icon: String, title: String, body: String) -> some View {
        VStack(alignment: .leading, spacing: 7) {
            RoundedRectangle(cornerRadius: 8, style: .continuous)
                .fill(WarmPalette.accentSoft)
                .frame(width: 30, height: 30)
                .overlay(
                    Image(systemName: icon)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(WarmPalette.accentDark)
                )
            Text(title)
                .font(.system(size: 12.5, weight: .bold))
                .foregroundStyle(WarmPalette.ink)
            Text(body)
                .font(.system(size: 11.5))
                .foregroundStyle(WarmPalette.inkSecondary)
                .fixedSize(horizontal: false, vertical: true)
        }
        .frame(maxWidth: .infinity, alignment: .topLeading)
        .padding(14)
        .background(WarmPalette.card, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
    }

    private func pendingApprovalBanner(_ pending: HostSnapshotModel.PairingItem) -> some View {
        HStack(spacing: 14) {
            RoundedRectangle(cornerRadius: 10, style: .continuous)
                .fill(WarmPalette.amberSoft)
                .frame(width: 40, height: 40)
                .overlay(
                    Image(systemName: "person.badge.key.fill")
                        .font(.system(size: 18))
                        .foregroundStyle(WarmPalette.amberText)
                )
            VStack(alignment: .leading, spacing: 2) {
                Text("Allow \(pending.device_name)?")
                    .font(.system(size: 14, weight: .bold))
                    .foregroundStyle(WarmPalette.ink)
                Text("From \(pending.client_ip) · Verify this 6-digit code matches")
                    .font(.system(size: 11.5))
                    .foregroundStyle(WarmPalette.inkSecondary)
            }
            Spacer()
            Text(pending.sas_code)
                .font(.system(size: 22, weight: .bold, design: .rounded).monospacedDigit())
                .foregroundStyle(WarmPalette.accent)
                .padding(.horizontal, 12)
                .padding(.vertical, 5)
                .background(WarmPalette.accentSoft, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
            Button("Reject") {
                bridge.rejectPairing(pending.request_id)
            }
            .buttonStyle(WarmSecondaryButtonStyle())
            Button("Allow") {
                bridge.approvePairing(pending.request_id)
            }
            .buttonStyle(WarmPrimaryButtonStyle())
        }
        .padding(14)
        .background(WarmPalette.card, in: RoundedRectangle(cornerRadius: 14, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 14, style: .continuous).stroke(WarmPalette.amber.opacity(0.6), lineWidth: 1.5))
    }

    // MARK: - Devices
    private var devicesTab: some View {
        VStack(alignment: .leading, spacing: 18) {
            sectionTitle("Devices", subtitle: "Approve new connections, monitor active sessions, or revoke access.")

            if let snap = bridge.snapshot {
                if !snap.pending_pairings.isEmpty {
                    VStack(alignment: .leading, spacing: 10) {
                        Text("WAITING FOR APPROVAL")
                            .font(.system(size: 10.5, weight: .bold))
                            .foregroundStyle(WarmPalette.inkSecondary)
                            .tracking(0.6)
                        ForEach(snap.pending_pairings) { p in
                            pendingApprovalBanner(p)
                        }
                    }
                }

                cardContainer("Connected now") {
                    if snap.active_sessions.isEmpty {
                        Text("No device is currently connected.")
                            .font(.system(size: 12.5))
                            .foregroundStyle(WarmPalette.inkSecondary)
                    } else {
                        ForEach(snap.active_sessions) { sess in
                            HStack {
                                Circle().fill(WarmPalette.ok).frame(width: 8, height: 8)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(sess.device_name).font(.system(size: 13, weight: .semibold)).foregroundStyle(WarmPalette.ink)
                                    Text("\(sess.client_ip) · \(sess.surface.capitalized)").font(.system(size: 11.5)).foregroundStyle(WarmPalette.inkSecondary)
                                }
                                Spacer()
                                Button("Disconnect & Revoke") {
                                    bridge.revokeDevice(sess.device_id)
                                }
                                .buttonStyle(WarmDestructiveButtonStyle())
                            }
                            .padding(.vertical, 4)
                        }
                    }
                }

                cardContainer("Trusted devices") {
                    if snap.trusted_devices.isEmpty {
                        Text("No paired devices yet.")
                            .font(.system(size: 12.5))
                            .foregroundStyle(WarmPalette.inkSecondary)
                    } else {
                        ForEach(snap.trusted_devices) { dev in
                            HStack {
                                Image(systemName: "iphone")
                                    .foregroundStyle(WarmPalette.inkSecondary)
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(dev.device_name).font(.system(size: 13, weight: .semibold)).foregroundStyle(WarmPalette.ink)
                                    Text("Last seen at \(dev.last_ip)").font(.system(size: 11.5)).foregroundStyle(WarmPalette.inkSecondary)
                                }
                                Spacer()
                                Button("Revoke") {
                                    bridge.revokeDevice(dev.device_id)
                                }
                                .buttonStyle(WarmDestructiveButtonStyle())
                            }
                            .padding(.vertical, 4)
                        }
                    }
                }
            }
        }
    }

    // MARK: - Permissions
    private var permissionsTab: some View {
        VStack(alignment: .leading, spacing: 18) {
            sectionTitle("Permissions", subtitle: "SlateLink needs two macOS permissions to stream your screen and forward clicks.")

            permissionCard(
                icon: "record.circle",
                title: "Screen Recording",
                description: "Streams your Mac's screen or extended virtual display to connected devices.",
                granted: bridge.screenRecordingGranted,
                actionLabel: "Grant Screen Recording",
                extraRelaunch: !bridge.screenRecordingGranted,
                action: {
                    MediaEngine.requestScreenRecording()
                    bridge.refreshPermissions(force: true)
                }
            )

            permissionCard(
                icon: "cursorarrow.motionlines",
                title: "Accessibility",
                description: "Lets touch taps, trackpad movement, stylus strokes, and keyboard shortcuts control your Mac.",
                granted: bridge.accessibilityGranted,
                actionLabel: "Grant Accessibility",
                extraRelaunch: false,
                action: {
                    MediaEngine.requestAccessibility()
                    bridge.refreshPermissions(force: true)
                }
            )
        }
    }

    private func permissionCard(
        icon: String,
        title: String,
        description: String,
        granted: Bool,
        actionLabel: String,
        extraRelaunch: Bool,
        action: @escaping () -> Void
    ) -> some View {
        HStack(spacing: 14) {
            RoundedRectangle(cornerRadius: 12, style: .continuous)
                .fill(granted ? WarmPalette.okSoft : WarmPalette.amberSoft)
                .frame(width: 44, height: 44)
                .overlay(
                    Image(systemName: icon)
                        .font(.system(size: 19))
                        .foregroundStyle(granted ? WarmPalette.ok : WarmPalette.amberText)
                )
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 8) {
                    Text(title).font(.system(size: 14, weight: .bold)).foregroundStyle(WarmPalette.ink)
                    Text(granted ? "Granted" : "Required")
                        .font(.system(size: 10.5, weight: .semibold))
                        .foregroundStyle(granted ? WarmPalette.ok : WarmPalette.amberText)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 2)
                        .background((granted ? WarmPalette.okSoft : WarmPalette.amberSoft), in: Capsule())
                }
                Text(description)
                    .font(.system(size: 12))
                    .foregroundStyle(WarmPalette.inkSecondary)
                if extraRelaunch {
                    Text("macOS requires relaunching SlateLink once after granting Screen Recording.")
                        .font(.system(size: 11))
                        .foregroundStyle(WarmPalette.inkSecondary)
                }
            }
            Spacer()
            if extraRelaunch {
                Button("Relaunch") { bridge.relaunchApp() }
                    .buttonStyle(WarmSecondaryButtonStyle())
            }
            if !granted {
                Button(actionLabel, action: action)
                    .buttonStyle(WarmPrimaryButtonStyle())
            }
        }
        .padding(16)
        .background(WarmPalette.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
    }

    // MARK: - Streaming & Displays
    private var streamingTab: some View {
        VStack(alignment: .leading, spacing: 18) {
            sectionTitle("Streaming & Displays", subtitle: "Extend your Mac desktop, arrange where your second screen sits, and tune clarity.")

            if let snap = bridge.snapshot {
                // Second Display + Position Map + Scale Preset
                cardContainer("Second Display") {
                    Toggle(isOn: Binding(
                        get: { snap.virtual_display_enabled },
                        set: { bridge.setVirtualDisplay(enabled: $0, placement: snap.display_placement) }
                    )) {
                        VStack(alignment: .leading, spacing: 2) {
                            Text("Use as Second Display")
                                .font(.system(size: 13.5, weight: .semibold))
                                .foregroundStyle(WarmPalette.ink)
                            Text(snap.virtual_display_probe.supported
                                ? "Drag windows onto your phone or tablet as a real HiDPI display."
                                : snap.virtual_display_probe.note)
                                .font(.system(size: 11.5))
                                .foregroundStyle(WarmPalette.inkSecondary)
                        }
                    }
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)
                    .disabled(!snap.virtual_display_probe.supported)

                    Divider().overlay(WarmPalette.border).padding(.vertical, 4)

                    VStack(alignment: .leading, spacing: 14) {
                        VStack(alignment: .leading, spacing: 8) {
                            Text("SIZE")
                                .font(.system(size: 10.5, weight: .bold))
                                .foregroundStyle(WarmPalette.inkSecondary)
                                .tracking(0.6)
                            HStack(spacing: 4) {
                                scaleChip("larger", label: "Larger", active: snap.display_scale_preset == "larger")
                                scaleChip("default", label: "Default", active: snap.display_scale_preset == "default")
                                scaleChip("more_space", label: "More Space", active: snap.display_scale_preset == "more_space")
                                scaleChip("match_client", label: "Match", active: snap.display_scale_preset == "match_client")
                                scaleChip("4k", label: "4K", active: snap.display_scale_preset == "4k")
                            }
                            .padding(3)
                            .background(WarmPalette.subtle, in: Capsule())
                        }

                        VStack(alignment: .leading, spacing: 8) {
                            Text("POSITION")
                                .font(.system(size: 10.5, weight: .bold))
                                .foregroundStyle(WarmPalette.inkSecondary)
                                .tracking(0.6)
                            placementDiagram(active: snap.display_placement, enabled: snap.virtual_display_enabled)
                        }
                    }
                }

                cardContainer("Quality & Power") {
                    HStack(spacing: 16) {
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Max Resolution")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(WarmPalette.ink)
                            Picker("", selection: Binding(
                                get: { snap.capture_max_width },
                                set: { bridge.setCaptureQuality(maxWidth: $0, maxFps: snap.capture_max_fps) }
                            )) {
                                Text("Balanced (1280px)").tag(UInt32(1280))
                                Text("High (1600px)").tag(UInt32(1600))
                                Text("Retina (2240px)").tag(UInt32(2240))
                            }
                            .labelsHidden()
                            .frame(width: 170)
                        }
                        VStack(alignment: .leading, spacing: 4) {
                            Text("Frame Rate")
                                .font(.system(size: 12, weight: .semibold))
                                .foregroundStyle(WarmPalette.ink)
                            Picker("", selection: Binding(
                                get: { snap.capture_max_fps },
                                set: { bridge.setCaptureQuality(maxWidth: snap.capture_max_width, maxFps: $0) }
                            )) {
                                Text("15 fps (Saver)").tag(UInt32(15))
                                Text("30 fps").tag(UInt32(30))
                                Text("60 fps (Smooth)").tag(UInt32(60))
                            }
                            .labelsHidden()
                            .frame(width: 150)
                        }
                        Spacer()
                    }

                    Divider().overlay(WarmPalette.border).padding(.vertical, 4)

                    Toggle("Hybrid 4:4:4 static-frame text sharpen (150 ms)", isOn: Binding(
                        get: { snap.static_sharpen_enabled },
                        set: { bridge.setStaticSharpen($0) }
                    ))
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)

                    Toggle("Keep Mac awake while connected", isOn: Binding(
                        get: { snap.keep_awake_enabled },
                        set: { bridge.setKeepAwake($0) }
                    ))
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)

                    Toggle("Stream Mac Sound to connected devices", isOn: Binding(
                        get: { snap.audio_stream_enabled },
                        set: { bridge.setAudioStream($0) }
                    ))
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)

                    Toggle("Mute local Mac speakers while streaming", isOn: Binding(
                        get: { snap.mute_local_speakers },
                        set: { bridge.setMuteLocalSpeakers($0) }
                    ))
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)
                    .disabled(!snap.audio_stream_enabled)

                    Text(bridge.audioTapActive
                         ? "Audio capture: Core Audio Process Tap (48 kHz stereo PCM, live local mute active)."
                         : "Audio capture: driverless Core Audio Process Tap (macOS 14.2+) with ScreenCaptureKit fallback. OS probe: \(snap.audio_capability.backend).")
                        .font(.system(size: 11))
                        .foregroundStyle(WarmPalette.inkSecondary)
                }
            }
        }
    }

    private func scaleChip(_ preset: String, label: String, active: Bool) -> some View {
        Button {
            bridge.setDisplayScale(preset)
        } label: {
            Text(label)
                .font(.system(size: 11.5, weight: active ? .semibold : .medium))
                .foregroundStyle(active ? WarmPalette.ink : WarmPalette.inkSecondary)
                .lineLimit(1)
                .padding(.horizontal, 11)
                .padding(.vertical, 5)
                .background(active ? Color.white : Color.clear, in: Capsule())
                .shadow(color: active ? Color.black.opacity(0.06) : .clear, radius: 2, y: 1)
                .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .fixedSize(horizontal: true, vertical: false)
    }

    private func placementDiagram(active: String, enabled: Bool) -> some View {
        VStack(spacing: 6) {
            placementTile("above", label: "Above", active: active, enabled: enabled, width: 72, height: 32)
            HStack(spacing: 6) {
                placementTile("left", label: "Left", active: active, enabled: enabled, width: 52, height: 50)
                RoundedRectangle(cornerRadius: 8, style: .continuous)
                    .fill(WarmPalette.subtle)
                    .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(WarmPalette.border, lineWidth: 1.5))
                    .frame(width: 78, height: 50)
                    .overlay(Text("Mac").font(.system(size: 12, weight: .bold)).foregroundStyle(WarmPalette.ink))
                placementTile("right", label: "Right", active: active, enabled: enabled, width: 52, height: 50)
            }
            placementTile("below", label: "Below", active: active, enabled: enabled, width: 72, height: 32)
        }
        .padding(10)
        .background(WarmPalette.canvas, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 12, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
    }

    private func placementTile(_ id: String, label: String, active: String, enabled: Bool, width: CGFloat, height: CGFloat) -> some View {
        let isSelected = active == id
        return Button {
            bridge.setVirtualDisplay(enabled: enabled, placement: id)
        } label: {
            Text(label)
                .font(.system(size: 10.5, weight: .semibold))
                .foregroundStyle(isSelected ? .white : WarmPalette.inkSecondary)
                .frame(width: width, height: height)
                .background(isSelected ? WarmPalette.accentDark : Color.white, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 8, style: .continuous)
                        .strokeBorder(
                            isSelected ? WarmPalette.accentDark : WarmPalette.inkSecondary.opacity(0.35),
                            style: StrokeStyle(lineWidth: 1, dash: isSelected ? [] : [4, 3])
                        )
                )
                .contentShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    // MARK: - General
    private var generalTab: some View {
        VStack(alignment: .leading, spacing: 18) {
            sectionTitle("General", subtitle: "Network binding, login startup, and local diagnostics.")
            if let snap = bridge.snapshot {
                cardContainer("Network") {
                    LabeledContent("Server URL", value: snap.server_url)
                    LabeledContent("Short .local URL", value: snap.local_url)
                    LabeledContent("Mode", value: snap.bind_mode == "usb_only_loopback" ? "USB-Only (127.0.0.1)" : "Local Wi-Fi (\(snap.bind_ip))")
                    Toggle("Public Wi-Fi / USB-Only isolation (127.0.0.1)", isOn: Binding(
                        get: { snap.bind_mode == "usb_only_loopback" },
                        set: { bridge.setUsbOnly($0) }
                    ))
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)
                    Text(snap.diagnostics.ap_isolation_hint)
                        .font(.system(size: 11.5))
                        .foregroundStyle(WarmPalette.inkSecondary)
                }

                cardContainer("Startup & Clipboard") {
                    Toggle("Launch SlateLink at login", isOn: Binding(
                        get: { bridge.launchAtLogin },
                        set: { bridge.setLaunchAtLogin($0) }
                    ))
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)
                    if let err = bridge.launchAtLoginError {
                        Text(err).font(.system(size: 11)).foregroundStyle(WarmPalette.amber)
                    }

                    Toggle("Enable bidirectional clipboard sync (opt-in)", isOn: Binding(
                        get: { snap.clipboard_sync_enabled },
                        set: { bridge.setClipboardSync($0) }
                    ))
                    .toggleStyle(.switch)
                    .tint(WarmPalette.accent)

                    HStack {
                        Text("Copy a local-only troubleshooting report to your clipboard.")
                            .font(.system(size: 11.5))
                            .foregroundStyle(WarmPalette.inkSecondary)
                        Spacer()
                        Button(copiedDiagnostics ? "Copied" : "Copy Diagnostics") {
                            bridge.copyDiagnostics()
                            copiedDiagnostics = true
                            DispatchQueue.main.asyncAfter(deadline: .now() + 2.0) { copiedDiagnostics = false }
                        }
                        .buttonStyle(WarmSecondaryButtonStyle())
                    }
                }
            }
        }
    }

    // MARK: - Privacy
    private var privacyTab: some View {
        VStack(alignment: .leading, spacing: 18) {
            sectionTitle("Privacy & Performance", subtitle: "Everything stays on your local network. Zero cloud relays, zero telemetry.")
            if let snap = bridge.snapshot {
                cardContainer("Local Security") {
                    LabeledContent("Host Fingerprint", value: snap.host_fingerprint)
                    LabeledContent("Telemetry", value: "Disabled")
                    LabeledContent("Cloud Relay", value: "None (Direct LAN / USB)")
                    LabeledContent("Transport", value: snap.transport_security == "loopback_usb" ? "Isolated Loopback" : "Local HTTP / WS (switch to USB-Only on public Wi-Fi)")
                    LabeledContent("License Tier", value: snap.license_tier)
                    LabeledContent("Trial Remaining", value: "\(snap.trial_days_remaining) days")
                }

                cardContainer("Live Counters") {
                    LabeledContent("Host Memory (RSS)", value: String(format: "%.1f MB (SLO ≤%d/%d MB)", snap.metrics.rss_mb, snap.metrics.idle_rss_slo_mb, snap.metrics.active_rss_slo_mb))
                    LabeledContent("Capture Backend", value: snap.metrics.capture_backend)
                    LabeledContent("Encoder", value: snap.metrics.hardware_encoder)
                    LabeledContent("Frames Sent", value: "\(snap.frames_sent)")
                    LabeledContent("4:4:4 Sharp Frames", value: "\(snap.sharp_frames_sent)")
                    LabeledContent("Static Idle Suppressed", value: "\(snap.static_suppressed_frames)")
                    LabeledContent("Stylus Safety Releases", value: "\(snap.watchdog_auto_releases)")
                }
            }
        }
    }

    // MARK: - Shared Helpers
    private var statusDotColor: Color {
        WarmPalette.statusColor(for: bridge)
    }

    private var footerStatusTitle: String {
        if bridge.snapshot == nil { return "Starting" }
        if bridge.isPaused { return "Paused" }
        if !bridge.screenRecordingGranted { return "Permission needed" }
        if let count = bridge.snapshot?.active_sessions.count, count > 0 { return "In use" }
        return "Listening"
    }

    private func sectionTitle(_ title: String, subtitle: String) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(title)
                .font(.system(size: 21, weight: .bold))
                .foregroundStyle(WarmPalette.ink)
            Text(subtitle)
                .font(.system(size: 12.5))
                .foregroundStyle(WarmPalette.inkSecondary)
        }
    }

    private func cardContainer<Content: View>(_ title: String, @ViewBuilder content: () -> Content) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(title)
                .font(.system(size: 13.5, weight: .bold))
                .foregroundStyle(WarmPalette.ink)
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(18)
        .background(WarmPalette.card, in: RoundedRectangle(cornerRadius: 16, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 16, style: .continuous).stroke(WarmPalette.border, lineWidth: 1))
    }
}

private struct WarmPrimaryButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 12, weight: .semibold))
            .foregroundStyle(.white)
            .padding(.horizontal, 14)
            .padding(.vertical, 6.5)
            .background(WarmPalette.accentDark.opacity(configuration.isPressed ? 0.85 : 1), in: Capsule())
            .contentShape(Capsule())
    }
}

private struct WarmSecondaryButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 12, weight: .medium))
            .foregroundStyle(WarmPalette.ink)
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(WarmPalette.subtle.opacity(configuration.isPressed ? 0.8 : 1), in: Capsule())
            .overlay(Capsule().stroke(WarmPalette.border, lineWidth: 1))
            .contentShape(Capsule())
    }
}

private struct WarmDestructiveButtonStyle: ButtonStyle {
    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 11.5, weight: .semibold))
            .foregroundStyle(WarmPalette.err)
            .padding(.horizontal, 11)
            .padding(.vertical, 5)
            .background(WarmPalette.errSoft.opacity(configuration.isPressed ? 0.8 : 1), in: Capsule())
            .contentShape(Capsule())
    }
}
