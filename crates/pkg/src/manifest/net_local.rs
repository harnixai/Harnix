//! Which `net` hosts are this machine or its local network: what the installer says and the store
//! does not countersign. (Connect-time address checks are `egress`'s.)

/// Whether a `net` host is this machine or its local network: a loopback or private address, or
/// a name that only ever means one (`localhost`, `*.localhost`, `*.local`). What such a host
/// reaches is not the internet but the services next to Harnix — Harnix's own listener among
/// them — so the installer says so, and the store does not countersign one.
pub fn local_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => {
            ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified()
        }
        Ok(std::net::IpAddr::V6(ip)) => {
            let first = ip.segments()[0];
            ip.is_loopback()
                || ip.is_unspecified()
                || (first & 0xfe00) == 0xfc00 // unique local, fc00::/7
                || (first & 0xffc0) == 0xfe80 // link local, fe80::/10
        }
        Err(_) => false,
    }
}
