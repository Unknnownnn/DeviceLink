use mdns_sd::{ServiceDaemon, ServiceEvent};

use devicelink_core::paths::MDNS_SERVICE_TYPE;

/// Start browsing for `_devicelink._tcp.local.` peers on the LAN.
///
/// `on_found` receives `(fullname, ipv4, port, fingerprint)`.
/// `on_lost` receives `fullname`.
pub fn start_discovery(
    on_found: impl Fn(String, String, u16, String) + Send + Sync + 'static,
    on_lost: impl Fn(String) + Send + Sync + 'static,
) -> Option<ServiceDaemon> {
    let daemon = match ServiceDaemon::new() {
        Ok(d) => d,
        Err(err) => {
            log::warn!("[mDNS] Could not start daemon: {}", err);
            return None;
        }
    };

    let receiver = match daemon.browse(MDNS_SERVICE_TYPE) {
        Ok(rx) => rx,
        Err(err) => {
            log::warn!("[mDNS] Browse failed for {}: {}", MDNS_SERVICE_TYPE, err);
            let _ = daemon.shutdown();
            return None;
        }
    };

    std::thread::Builder::new()
        .name("devicelink-mdns".to_string())
        .spawn(move || {
            while let Ok(event) = receiver.recv() {
                match event {
                    ServiceEvent::ServiceResolved(info) => {
                        let Some(ipv4) = info.get_addresses_v4().into_iter().next() else {
                            continue;
                        };
                        let fullname = info.get_fullname().to_string();
                        let port = info.get_port();
                        let fp = info
                            .get_property_val_str("fp")
                            .unwrap_or("")
                            .to_string();
                        log::info!(
                            "[mDNS] Resolved {} at {}:{} (fp={})",
                            fullname,
                            ipv4,
                            port,
                            &fp[..fp.len().min(8)]
                        );
                        on_found(fullname, ipv4.to_string(), port, fp);
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        log::info!("[mDNS] Lost {}", fullname);
                        on_lost(fullname);
                    }
                    ServiceEvent::SearchStopped(_) => break,
                    _ => {}
                }
            }
        })
        .ok();

    Some(daemon)
}
