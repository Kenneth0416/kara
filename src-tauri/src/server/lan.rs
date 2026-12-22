use std::net::{IpAddr, Ipv4Addr};

/// A system default route can point to a proxy tunnel. Guests normally share
/// the host's Wi-Fi, even when the host also has a wired internet connection.
pub fn lan_ip() -> IpAddr {
    let interfaces = local_ip_address::list_afinet_netifas().unwrap_or_default();
    let default = local_ip_address::local_ip().ok();
    choose(&interfaces, default)
        .map(IpAddr::V4)
        .or(default.filter(IpAddr::is_ipv4))
        .unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST))
}

fn choose(interfaces: &[(String, IpAddr)], default: Option<IpAddr>) -> Option<Ipv4Addr> {
    interfaces
        .iter()
        .filter_map(|(name, addr)| {
            let IpAddr::V4(ip) = *addr else { return None };
            if !ip.is_private() {
                return None;
            }
            let name = name.to_ascii_lowercase();
            if [
                "tun", "tap", "vpn", "proxy", "singbox", "v2ray", "virtual",
                "vethernet", "hyper-v", "vmware", "vbox", "docker", "wsl",
                "tailscale", "zerotier", "wireguard", "wi-fi direct",
            ]
            .iter()
            .any(|part| name.contains(part))
            {
                return None;
            }
            let wireless = ["wi-fi", "wifi", "wlan", "wireless", "無線", "无线"]
                .iter()
                .any(|part| name.contains(part))
                || name.starts_with("wlp");
            Some(((wireless, Some(*addr) == default), ip))
        })
        .max_by_key(|(rank, _)| *rank)
        .map(|(_, ip)| ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter(name: &str, ip: &str) -> (String, IpAddr) {
        (name.into(), ip.parse().unwrap())
    }

    #[test]
    fn wifi_wins_over_wired_and_tunnel_routes() {
        let mut interfaces = [
            adapter("WLAN", "192.168.19.110"),
            adapter("singbox_tun", "172.18.0.1"),
            adapter("以太网", "192.168.12.190"),
            adapter("vEthernet (WSL)", "172.21.16.1"),
        ];
        for default in [interfaces[1].1, interfaces[2].1] {
            assert_eq!(choose(&interfaces, Some(default)), Some(Ipv4Addr::new(192, 168, 19, 110)));
            interfaces.reverse();
        }
    }

    #[test]
    fn wired_fallback_ignores_disconnected_and_virtual_interfaces() {
        let interfaces = [
            adapter("Wi-Fi", "169.254.17.1"),
            adapter("WLAN", "fe80::1"),
            adapter("Ethernet", "10.0.0.2"),
            adapter("Wi-Fi Direct", "192.168.137.1"),
            adapter("Loopback", "127.0.0.1"),
        ];
        assert_eq!(choose(&interfaces, None), Some(Ipv4Addr::new(10, 0, 0, 2)));
        assert_eq!(choose(&[], None), None);
    }
}
