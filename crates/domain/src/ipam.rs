//! Address allocation: pool slices from a team's range, machine IPs from a pool's slice.

use std::net::IpAddr;

use ipnet::IpNet;

/// The first `/prefix` slice of `range` that overlaps none of `taken`.
/// `None` when the range is full or `prefix` doesn't fit inside it.
pub fn next_free_cidr(range: IpNet, prefix: u8, taken: &[IpNet]) -> Option<IpNet> {
    range
        .subnets(prefix)
        .ok()?
        .find(|c| !taken.iter().any(|t| t.contains(c) || c.contains(t)))
}

/// The lowest usable host address in `net` that isn't in `taken`. Skips the network and
/// broadcast addresses for IPv4 (no broadcast on /31 and /32, where every address is usable).
// ponytail: linear scan of the pool's hosts; fine for /24-sized pools. A free-list if pools
// ever grow to /16 and fill up.
pub fn next_free_ip(net: IpNet, taken: &[IpAddr]) -> Option<IpAddr> {
    net.hosts().find(|ip| !taken.contains(ip))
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
    fn pools_get_non_overlapping_slices() {
        let taken = [net("10.80.0.0/24"), net("10.80.1.0/24")];
        assert_eq!(
            next_free_cidr(net("10.80.0.0/16"), 24, &taken),
            Some(net("10.80.2.0/24"))
        );
    }

    #[test]
    fn a_bigger_taken_block_covers_its_slices() {
        let taken = [net("10.80.0.0/23")];
        assert_eq!(
            next_free_cidr(net("10.80.0.0/16"), 24, &taken),
            Some(net("10.80.2.0/24"))
        );
    }

    #[test]
    fn full_range_or_oversized_prefix_is_none() {
        let range = net("10.80.0.0/23");
        assert_eq!(
            next_free_cidr(range, 24, &[net("10.80.0.0/24"), net("10.80.1.0/24")]),
            None
        );
        assert_eq!(next_free_cidr(range, 16, &[]), None);
    }

    #[test]
    fn hosts_skip_network_broadcast_and_taken() {
        let pool = net("10.80.1.0/30");
        assert_eq!(next_free_ip(pool, &[]), Some(ip("10.80.1.1")));
        assert_eq!(next_free_ip(pool, &[ip("10.80.1.1")]), Some(ip("10.80.1.2")));
        assert_eq!(
            next_free_ip(pool, &[ip("10.80.1.1"), ip("10.80.1.2")]),
            None,
            "10.80.1.3 is broadcast"
        );
    }
}
