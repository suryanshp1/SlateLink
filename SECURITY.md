# Security Policy

SlateLink operates directly on your local network and can hold sensitive macOS
permissions (Screen Recording and Accessibility). We take security reports
seriously.

## Supported Versions

| Version | Supported |
| --- | --- |
| `0.1.x` | Yes |

## Reporting a Vulnerability

**Please do not open public GitHub issues for security vulnerabilities.**

Use one of the following private channels:

1. **Preferred:** Open a draft advisory via **GitHub Security Advisories**
   (`https://github.com/OWNER/slatelink/security/advisories/new`).
2. **Email fallback:** `security@example.com` *(replace with maintainer email before publishing)*.

Include in your report:

- Affected version, commit hash, and macOS version
- Component (`slatelink-core`, `slatelink-cli`, `mac-shell`, or `web-client`)
- Reproduction steps or proof of concept
- Potential impact (e.g., LAN pairing bypass, auth bypass, path traversal, TCC abuse)

We aim to acknowledge reports within **3 business days** and provide an initial
remediation plan within **7 business days**.

## Security Model & Scope

In scope for SlateLink:

- Pairing / SAS / Ed25519 identity and device token verification (`security.rs`)
- Loopback restriction enforcement on `/api/host/*` endpoints (`server.rs`)
- RFC 1918 interface selection and `--usb-only` isolation (`network.rs`)
- File upload path-traversal protection and WebSocket framing (`ws.rs`, `server.rs`)
- macOS Keychain storage, config file permissions (`0600`), and C ABI memory safety

Known intentional limitations in `v0.1.0`:

- Path A HTTP/1.1 + WebSocket transport is unencrypted plaintext HTTP on the local LAN/loopback pending Path B QUIC/WebTransport (`transport_quic.rs`) and `str0m` WebRTC DTLS-SRTP integration. Use `--usb-only` over USB-C tunnels or a WireGuard/Tailscale mesh VPN on untrusted networks.
- `--auto-approve-local` disables interactive pairing approval and must only be used in local development or automated testing.
