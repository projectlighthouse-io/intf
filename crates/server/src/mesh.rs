//! The WireGuard config each machine should have, hub and spoke: every machine peers
//! with the hub; the hub peers with everyone and forwards between them.

use std::net::SocketAddr;

use domain::{machines::MachineWithPresence, pools::Pool};
use ipnet::IpNet;

/// `machine`'s config, given its pool and the pool's live machines (including itself).
pub fn config_for(pool: &Pool, machine: &domain::machines::Machine, machines: &[MachineWithPresence]) -> proto::Config {
    let prefix = pool.mesh_cidr.0.prefix_len();
    let address = IpNet::new(machine.mesh_ip.0, prefix).unwrap_or_else(|_| IpNet::from(machine.mesh_ip.0));
    let hub = pool.hub_machine_id.and_then(|id| machines.iter().find(|m| m.machine.id == id));
    let is_hub = hub.is_some_and(|h| h.machine.id == machine.id);

    let peers = if is_hub {
        machines
            .iter()
            .filter(|m| m.machine.id != machine.id)
            .map(|m| proto::Peer {
                public_key: m.machine.wg_public_key.to_string(),
                // Spokes connect to the hub; it learns their endpoint from the handshake.
                endpoint: None,
                allowed_ips: vec![IpNet::from(m.machine.mesh_ip.0)],
                keepalive: None,
            })
            .collect()
    } else {
        hub.and_then(|h| h.presence.public_ip.map(|ip| (h, ip)))
            .map(|(h, ip)| proto::Peer {
                public_key: h.machine.wg_public_key.to_string(),
                endpoint: Some(SocketAddr::new(ip.0, pool.wg_port.0)),
                // The whole pool goes through the hub.
                allowed_ips: vec![pool.mesh_cidr.0],
                keepalive: u16::try_from(pool.keepalive_secs.0).ok(),
            })
            .into_iter()
            .collect()
    };
    // Only the hub is dialled, so only the hub needs the pool's port.
    let listen_port = if is_hub { pool.wg_port.0 } else { 0 };
    proto::Config { address, listen_port, forward: is_hub, peers }
}

#[cfg(test)]
mod tests {
    use domain::{
        ids::{MachineId, MachineUuid, PoolId, PoolUuid, TeamId},
        machines::{Machine, MachineKind, MachinePresence, MachineStatus},
        time::Timestamp,
        types::{Port, Secs},
    };

    use super::*;

    fn pool(hub: Option<i64>) -> Pool {
        Pool {
            id: PoolId(1),
            uuid: PoolUuid::new(),
            team_id: TeamId(1),
            name: "home".into(),
            slug: "home".parse().expect("slug"),
            description: None,
            mesh_cidr: "10.80.1.0/24".parse().expect("cidr"),
            wg_port: Port(51820),
            keepalive_secs: Secs(25),
            hub_machine_id: hub.map(MachineId),
            access_mode: domain::access::AccessMode::AllowAll,
            keys_rotated_at: None,
            created_at: Timestamp(0),
            deleted_at: None,
        }
    }

    fn machine(id: i64, public: Option<&str>) -> MachineWithPresence {
        let machine = Machine {
            id: MachineId(id),
            uuid: MachineUuid::new(),
            pool_id: PoolId(1),
            name: format!("m{id}").parse().expect("name"),
            kind: MachineKind::Linux,
            status: MachineStatus::Online,
            note: None,
            location: None,
            mesh_ip: format!("10.80.1.{id}").parse().expect("ip"),
            wg_public_key: format!("{id:0>42}A=").parse().expect("key"),
            joined_at: None,
            removed_at: None,
            created_by: None,
            created_at: Timestamp(0),
        };
        let presence = MachinePresence {
            machine_id: MachineId(id),
            wg_endpoint: None,
            public_ip: public.map(|ip| ip.parse().expect("ip")),
            behind_nat: public.is_none(),
            last_handshake_at: None,
            last_seen_at: None,
            offline_since: None,
            updated_at: Timestamp(0),
        };
        MachineWithPresence { machine, presence }
    }

    #[test]
    fn hub_peers_with_everyone_and_forwards() {
        let ms = [machine(1, Some("203.0.113.10")), machine(2, None), machine(3, None)];
        let cfg = config_for(&pool(Some(1)), &ms[0].machine, &ms);
        assert!(cfg.forward);
        assert_eq!(cfg.listen_port, 51820, "everyone dials the hub's port");
        assert_eq!(cfg.address.to_string(), "10.80.1.1/24");
        assert_eq!(cfg.peers.len(), 2);
        assert_eq!(cfg.peers[0].allowed_ips, ["10.80.1.2/32".parse::<IpNet>().expect("net")]);
        assert!(cfg.peers.iter().all(|p| p.endpoint.is_none()));
    }

    #[test]
    fn spokes_peer_only_with_the_hub() {
        let ms = [machine(1, Some("203.0.113.10")), machine(2, None), machine(3, None)];
        let cfg = config_for(&pool(Some(1)), &ms[1].machine, &ms);
        assert!(!cfg.forward);
        assert_eq!(cfg.listen_port, 0, "a spoke only dials out: any free port");
        assert_eq!(cfg.peers.len(), 1);
        let hub = &cfg.peers[0];
        assert_eq!(hub.endpoint, Some("203.0.113.10:51820".parse().expect("addr")));
        assert_eq!(hub.allowed_ips, ["10.80.1.0/24".parse::<IpNet>().expect("net")]);
        assert_eq!(hub.keepalive, Some(25));
    }

    #[test]
    fn without_a_hub_there_are_no_peers() {
        let ms = [machine(2, None)];
        assert!(config_for(&pool(None), &ms[0].machine, &ms).peers.is_empty());
    }
}
