use crate::config::BindMode;
use serde::{Deserialize, Serialize};
use std::ffi::CStr;
use std::net::{IpAddr, Ipv4Addr};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkInterfaceInfo {
    pub name: String,
    pub ip: Ipv4Addr,
    pub is_rfc1918: bool,
    pub is_virtual_adapter: bool,
    pub is_loopback: bool,
    pub recommended: bool,
    pub reason: Option<String>,
}

pub fn is_rfc1918(ip: Ipv4Addr) -> bool {
    let [a, b, _, _] = ip.octets();
    a == 10 || (a == 172 && (16..=31).contains(&b)) || (a == 192 && b == 168)
}

pub fn is_virtual_or_excluded_adapter(name: &str, ip: Ipv4Addr) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    if ip.octets()[0] == 192 && ip.octets()[1] == 168 && ip.octets()[2] == 56 {
        return Some("VirtualBox host-only subnet (192.168.56.x)");
    }
    if lower.starts_with("utun") || lower.starts_with("ipsec") || lower.starts_with("ppp") {
        return Some("VPN tunnel interface");
    }
    if lower.starts_with("awdl") || lower.starts_with("llw") {
        return Some("Apple wireless direct link interface");
    }
    if lower.starts_with("bridge") || lower.starts_with("vmnet") || lower.starts_with("vbox") {
        return Some("Virtual machine / bridge adapter");
    }
    if lower.starts_with("docker") || lower.starts_with("veth") {
        return Some("Container virtual adapter");
    }
    if ip.octets()[0] == 169 && ip.octets()[1] == 254 {
        return Some("Link-local address (169.254.x.x)");
    }
    None
}

pub fn discover_interfaces() -> Vec<NetworkInterfaceInfo> {
    let mut results = Vec::new();
    let mut ifaddrs: *mut libc::ifaddrs = std::ptr::null_mut();

    let rc = unsafe { libc::getifaddrs(&mut ifaddrs) };
    if rc != 0 || ifaddrs.is_null() {
        results.push(NetworkInterfaceInfo {
            name: "lo0".to_string(),
            ip: Ipv4Addr::LOCALHOST,
            is_rfc1918: false,
            is_virtual_adapter: false,
            is_loopback: true,
            recommended: false,
            reason: Some("Fallback loopback interface".to_string()),
        });
        return results;
    }

    let mut cur = ifaddrs;
    while !cur.is_null() {
        let ifa = unsafe { &*cur };
        if !ifa.ifa_addr.is_null() {
            let family = unsafe { (*ifa.ifa_addr).sa_family as i32 };
            let flags = ifa.ifa_flags as i32;
            let is_up = (flags & libc::IFF_UP) != 0;
            if family == libc::AF_INET && is_up {
                let name = if ifa.ifa_name.is_null() {
                    "unknown".to_string()
                } else {
                    unsafe { CStr::from_ptr(ifa.ifa_name) }
                        .to_string_lossy()
                        .to_string()
                };
                let sin = unsafe { &*(ifa.ifa_addr as *const libc::sockaddr_in) };
                let octets = sin.sin_addr.s_addr.to_ne_bytes();
                let ip = Ipv4Addr::new(octets[0], octets[1], octets[2], octets[3]);
                let is_loopback = ip.is_loopback();
                let is_priv = is_rfc1918(ip);
                let excluded = if is_loopback {
                    Some("Loopback (USB-Only mode)")
                } else {
                    is_virtual_or_excluded_adapter(&name, ip)
                };
                let is_virtual = excluded.is_some() && !is_loopback;
                let recommended = is_priv && !is_virtual && !is_loopback && name.starts_with("en");

                results.push(NetworkInterfaceInfo {
                    name,
                    ip,
                    is_rfc1918: is_priv,
                    is_virtual_adapter: is_virtual,
                    is_loopback,
                    recommended,
                    reason: excluded.map(|s| s.to_string()),
                });
            }
        }
        cur = ifa.ifa_next;
    }

    unsafe { libc::freeifaddrs(ifaddrs) };

    // Stable priority: recommended en* RFC1918 -> other RFC1918 non-virtual -> loopback -> rest
    results.sort_by_key(|iface| {
        if iface.recommended {
            (0, iface.name.clone())
        } else if iface.is_rfc1918 && !iface.is_virtual_adapter {
            (1, iface.name.clone())
        } else if iface.is_loopback {
            (2, iface.name.clone())
        } else {
            (3, iface.name.clone())
        }
    });

    results
}

pub fn select_bind_ip(
    bind_mode: BindMode,
    preferred_interface: Option<&str>,
) -> (IpAddr, Vec<NetworkInterfaceInfo>) {
    let interfaces = discover_interfaces();

    if bind_mode == BindMode::UsbOnlyLoopback {
        return (IpAddr::V4(Ipv4Addr::LOCALHOST), interfaces);
    }

    if let Some(pref) = preferred_interface {
        if let Some(found) = interfaces
            .iter()
            .find(|i| i.name == pref && !i.is_virtual_adapter && !i.is_loopback)
        {
            return (IpAddr::V4(found.ip), interfaces);
        }
    }

    if let Some(best) = interfaces.iter().find(|i| i.recommended).or_else(|| {
        interfaces
            .iter()
            .find(|i| i.is_rfc1918 && !i.is_virtual_adapter)
    }) {
        return (IpAddr::V4(best.ip), interfaces);
    }

    (IpAddr::V4(Ipv4Addr::LOCALHOST), interfaces)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetworkDiagnostics {
    pub bind_ip: String,
    pub bind_mode: BindMode,
    pub ap_isolation_hint: String,
    pub vpn_detected: bool,
    pub virtual_adapters_filtered: usize,
    pub interfaces: Vec<NetworkInterfaceInfo>,
}

pub fn build_diagnostics(
    bind_mode: BindMode,
    bind_ip: IpAddr,
    interfaces: Vec<NetworkInterfaceInfo>,
) -> NetworkDiagnostics {
    let vpn_detected = interfaces.iter().any(|i| {
        i.reason
            .as_deref()
            .map(|r| r.contains("VPN"))
            .unwrap_or(false)
    });
    let virtual_adapters_filtered = interfaces.iter().filter(|i| i.is_virtual_adapter).count();
    let ap_isolation_hint = if bind_mode == BindMode::UsbOnlyLoopback {
        "USB-Only mode active: sockets bound exclusively to 127.0.0.1 for hostile Wi-Fi isolation."
            .to_string()
    } else if bind_ip.is_loopback() {
        "No active RFC 1918 LAN interface found; bound to 127.0.0.1.".to_string()
    } else if vpn_detected {
        "VPN tunnel detected and skipped. If pairing fails from your phone, enable LAN bypass in your VPN or switch to USB-Only.".to_string()
    } else {
        "Bound strictly to RFC 1918 local interface; virtual adapters excluded.".to_string()
    };

    NetworkDiagnostics {
        bind_ip: bind_ip.to_string(),
        bind_mode,
        ap_isolation_hint,
        vpn_detected,
        virtual_adapters_filtered,
        interfaces,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_rfc1918_and_filters_vm_adapters() {
        assert!(is_rfc1918(Ipv4Addr::new(192, 168, 1, 42)));
        assert!(is_rfc1918(Ipv4Addr::new(10, 0, 0, 5)));
        assert!(is_rfc1918(Ipv4Addr::new(172, 20, 10, 2)));
        assert!(!is_rfc1918(Ipv4Addr::new(172, 32, 0, 1)));
        assert!(!is_rfc1918(Ipv4Addr::new(8, 8, 8, 8)));

        assert!(
            is_virtual_or_excluded_adapter("vboxnet0", Ipv4Addr::new(192, 168, 56, 1)).is_some()
        );
        assert!(is_virtual_or_excluded_adapter("utun3", Ipv4Addr::new(10, 8, 0, 2)).is_some());
        assert!(is_virtual_or_excluded_adapter("awdl0", Ipv4Addr::new(169, 254, 1, 1)).is_some());
        assert!(is_virtual_or_excluded_adapter("en0", Ipv4Addr::new(192, 168, 1, 20)).is_none());
    }

    #[test]
    fn usb_only_forces_loopback() {
        let (ip, _) = select_bind_ip(BindMode::UsbOnlyLoopback, None);
        assert_eq!(ip, IpAddr::V4(Ipv4Addr::LOCALHOST));
    }
}
