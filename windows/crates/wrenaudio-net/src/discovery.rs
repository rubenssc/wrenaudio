use crate::NetError;
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::net::{IpAddr, Ipv4Addr};

fn is_lan_ipv4(ip: Ipv4Addr) -> bool {
    !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified()
}

fn is_virtual_adapter(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "vethernet",
        "wsl",
        "hyper-v",
        "docker",
        "tailscale",
        "wireguard",
        "zerotier",
        "loopback",
        "virtualbox",
        "vmware",
        "vpn",
    ]
    .iter()
    .any(|&part| name.contains(part))
}

fn lan_ipv4s() -> Vec<(bool, Ipv4Addr)> {
    local_ip_address::list_afinet_netifas()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(name, ip)| match ip {
            IpAddr::V4(ip) if is_lan_ipv4(ip) => Some((is_virtual_adapter(&name), ip)),
            _ => None,
        })
        .collect()
}

pub(crate) fn pairing_ipv4() -> Option<Ipv4Addr> {
    lan_ipv4s()
        .into_iter()
        .min_by_key(|(virtual_adapter, ip)| (*virtual_adapter, !ip.is_private()))
        .map(|(_, ip)| ip)
        .or_else(|| match local_ip_address::local_ip().ok()? {
            IpAddr::V4(ip) if is_lan_ipv4(ip) => Some(ip),
            _ => None,
        })
}

pub struct DiscoveryAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl DiscoveryAdvertiser {
    pub fn start(
        name: &str,
        id: &str,
        tcp_port: u16,
        udp_port: u16,
        ip: IpAddr,
    ) -> Result<Self, NetError> {
        let service_type = "_wrenaudio._tcp.local.";
        let host = format!("wrenaudio-{id}.local.");
        let instance = format!("WrenAudio-{id}");
        let udp = udp_port.to_string();
        let properties = [
            ("v", "1"),
            ("id", id),
            ("name", name),
            ("udp", udp.as_str()),
        ];
        let addresses = if ip.is_unspecified() {
            let candidates = lan_ipv4s();
            let has_physical = candidates
                .iter()
                .any(|(virtual_adapter, _)| !virtual_adapter);
            let ips: Vec<_> = candidates
                .into_iter()
                .filter_map(|(virtual_adapter, ip)| {
                    (!has_physical || !virtual_adapter).then_some(IpAddr::V4(ip))
                })
                .collect();
            if ips.is_empty() {
                return Err(NetError::Config("no usable LAN IPv4 address for mDNS"));
            }
            ips
        } else {
            vec![ip]
        };
        let service = ServiceInfo::new(
            service_type,
            &instance,
            &host,
            addresses.as_slice(),
            tcp_port,
            &properties[..],
        )?;
        let fullname = service.get_fullname().to_owned();
        let daemon = ServiceDaemon::new()?;
        daemon.register(service)?;
        Ok(Self { daemon, fullname })
    }
}

impl Drop for DiscoveryAdvertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}
