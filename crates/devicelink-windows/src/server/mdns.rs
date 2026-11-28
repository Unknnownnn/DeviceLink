use std::collections::HashMap;

use mdns_sd::{ServiceDaemon, ServiceInfo};

use devicelink_core::paths::{hostname, local_ip, MDNS_SERVICE_TYPE, WS_PORT};

/// Advertise `_devicelink._tcp.local.` with the same TXT records as the
/// Python agent. The returned daemon must be kept alive for the whole process.
pub fn start(fingerprint: &str) -> Option<ServiceDaemon> {
    let mdns = match ServiceDaemon::new() {
        Ok(daemon) => daemon,
        Err(err) => {
            log::warn!("[mDNS] Could not start daemon: {}", err);
            return None;
        }
    };
    let host = hostname();
    let instance = format!("DeviceLink_{}", host);
    let host_name = format!("{}.local.", host);

    let mut properties = HashMap::new();
    properties.insert("v".to_string(), "1".to_string());
    properties.insert("fp".to_string(), fingerprint.to_string());
    properties.insert("host".to_string(), host.clone());

    let info = match ServiceInfo::new(
        MDNS_SERVICE_TYPE,
        &instance,
        &host_name,
        local_ip().to_string(),
        WS_PORT,
        properties,
    ) {
        Ok(info) => info,
        Err(err) => {
            log::warn!("[mDNS] Invalid service info: {}", err);
            return None;
        }
    };

    match mdns.register(info) {
        Ok(()) => log::info!("[mDNS] Advertising {} on port {}", instance, WS_PORT),
        Err(err) => log::warn!("[mDNS] Register failed: {}", err),
    }
    Some(mdns)
}
