//! Address allocation: pool slices from a team's range, machine IPs from a pool's slice.

use std::net::IpAddr;

use ipnet::IpNet;

/// The first `/prefix` slice of `range` that overlaps none of `taken`.
/// `None` when the range is full or `prefix` doesn't fit inside it.
pub fn next_free_cidr(range: IpNet, prefix: u8, taken: &[IpNet]) -> Option<IpNet> {
    range.subnets(prefix).ok()?.find(|c| !taken.iter().any(|t| overlaps(*t, *c)))
}

/// The lowest usable host address in `net` that isn't in `taken`. Skips the network and
/// broadcast addresses for IPv4 (no broadcast on /31 and /32, where every address is usable).
// ponytail: linear scan of the pool's hosts; fine for /24-sized pools. A free-list if pools
// ever grow to /16 and fill up.
pub fn next_free_ip(net: IpNet, taken: &[IpAddr]) -> Option<IpAddr> {
    net.hosts().find(|ip| !taken.contains(ip))
}

/// Why a network can't be a pool's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NetworkError {
    /// Phase 1 meshes are IPv4.
    #[error("use an IPv4 network")]
    NotIpv4,
    /// Outside the private ranges: it would shadow real internet addresses.
    #[error("use a private range: 10.0.0.0/8, 172.16.0.0/12, 192.168.0.0/16 or 100.64.0.0/10")]
    NotPrivate,
    /// Too big to be useful or too small for a hub and a machine.
    #[error("use a /16 to /29")]
    Size,
}

/// A network someone picked for a pool: IPv4, private (RFC 1918 or carrier-grade NAT),
/// between /16 and /29.
pub fn check_pool_network(net: IpNet) -> Result<(), NetworkError> {
    let IpNet::V4(v4) = net else { return Err(NetworkError::NotIpv4) };
    if !(16..=29).contains(&v4.prefix_len()) {
        return Err(NetworkError::Size);
    }
    let private: [ipnet::Ipv4Net; 4] = [
        ipnet::Ipv4Net::new_assert([10, 0, 0, 0].into(), 8),
        ipnet::Ipv4Net::new_assert([172, 16, 0, 0].into(), 12),
        ipnet::Ipv4Net::new_assert([192, 168, 0, 0].into(), 16),
        ipnet::Ipv4Net::new_assert([100, 64, 0, 0].into(), 10),
    ];
    if private.iter().any(|p| p.contains(&v4)) { Ok(()) } else { Err(NetworkError::NotPrivate) }
}

/// Whether two networks share any address.
pub fn overlaps(a: IpNet, b: IpNet) -> bool {
    a.contains(&b) || b.contains(&a)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn net(s: &str) -> IpNet {
        s.parse().expect("net")
    }

    fn ip(s: &str) -> IpAddr {
        s.parse().expect("ip")
    }

    #[test]
    fn picked_networks_must_be_private_ipv4_and_sized() {
        assert_eq!(check_pool_network(net("10.80.1.0/24")), Ok(()));
        assert_eq!(check_pool_network(net("100.64.0.0/16")), Ok(()));
        assert_eq!(check_pool_network(net("8.8.8.0/24")), Err(NetworkError::NotPrivate));
        assert_eq!(check_pool_network(net("10.0.0.0/8")), Err(NetworkError::Size));
        assert_eq!(check_pool_network(net("10.0.0.0/30")), Err(NetworkError::Size));
        assert_eq!(check_pool_network(net("fd00::/64")), Err(NetworkError::NotIpv4));
    }

    #[test]
    fn pools_get_non_overlapping_slices() {
        let taken = [net("10.80.0.0/24"), net("10.80.1.0/24")];
        assert_eq!(next_free_cidr(net("10.80.0.0/16"), 24, &taken), Some(net("10.80.2.0/24")));
    }

    #[test]
    fn a_bigger_taken_block_covers_its_slices() {
        let taken = [net("10.80.0.0/23")];
        assert_eq!(next_free_cidr(net("10.80.0.0/16"), 24, &taken), Some(net("10.80.2.0/24")));
    }

    #[test]
    fn full_range_or_oversized_prefix_is_none() {
        let range = net("10.80.0.0/23");
        assert_eq!(next_free_cidr(range, 24, &[net("10.80.0.0/24"), net("10.80.1.0/24")]), None);
        assert_eq!(next_free_cidr(range, 16, &[]), None);
    }

    #[test]
    fn hosts_skip_network_broadcast_and_taken() {
        let pool = net("10.80.1.0/30");
        assert_eq!(next_free_ip(pool, &[]), Some(ip("10.80.1.1")));
        assert_eq!(next_free_ip(pool, &[ip("10.80.1.1")]), Some(ip("10.80.1.2")));
        assert_eq!(next_free_ip(pool, &[ip("10.80.1.1"), ip("10.80.1.2")]), None, "10.80.1.3 is broadcast");
    }
}
