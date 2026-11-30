//! This machine's addresses. Hardware and OS facts come from [`crate::metrics::Source`].

use std::net::IpAddr;

/// This machine's non-loopback addresses.
pub fn addresses() -> Vec<IpAddr> {
    if_addrs::get_if_addrs()
        .map(|all| all.into_iter().filter(|i| !i.is_loopback()).map(|i| i.ip()).collect())
        .unwrap_or_default()
}
