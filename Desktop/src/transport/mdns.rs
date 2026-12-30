use anyhow::Result;
use mdns_sd::{ServiceDaemon, ServiceInfo};
use std::collections::HashMap;
use std::net::UdpSocket;

pub fn detect_local_ip() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let addr = sock.local_addr().ok()?;
    if addr.ip().is_unspecified() {
        None
    } else {
        Some(addr.ip().to_string())
    }
}

pub fn advertise_service(instance: &str, port: u16, ip: &str) -> Result<ServiceDaemon> {
    let mdns = ServiceDaemon::new()?;
    let service_type = "_floatscreen._udp.local.";
    let host = format!("{instance}.local.");
    let mut txt = HashMap::new();
    txt.insert("proto".to_string(), "udp-fs-v1".to_string());
    txt.insert("ctrl".to_string(), "ack-retry-dedupe".to_string());
    let info = ServiceInfo::new(service_type, instance, &host, ip, port, Some(txt))?;
    mdns.register(info)?;
    Ok(mdns)
}
