use crate::NetError;
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::net::IpAddr;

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
        let advertise_all = ip.is_unspecified();
        let address = if advertise_all {
            String::new()
        } else {
            ip.to_string()
        };
        let mut service = ServiceInfo::new(
            service_type,
            &instance,
            &host,
            address.as_str(),
            tcp_port,
            &properties[..],
        )?;
        if advertise_all {
            service = service.enable_addr_auto();
        }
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
