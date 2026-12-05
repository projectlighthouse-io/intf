//! The WireGuard config each machine should have, hub and spoke: every machine peers
//! with the hub; the hub peers with everyone and forwards between them.

use std::{collections::HashMap, net::SocketAddr};

use domain::{
    access::{AccessRule, Inbound, Member, Protocol},
    ids::{MachineId, PoolId},
    machines::MachineWithPresence,
    pools::Pool,
    store::{AccessStore, MachineStore, StoreResult},
    types::Label,
};
use ipnet::IpNet;
use sha2::{Digest, Sha256};

/// A pool's access rules and its machines' labels: what the firewall is worked out from.
#[derive(Debug, Default)]
pub struct Access {
    /// The pool's rules.
    pub rules: Vec<AccessRule>,
    /// Each machine's labels.
    pub labels: HashMap<MachineId, Vec<Label>>,
}

impl Access {
    /// Load `pool`'s.
    pub async fn load(store: &store::SqlStore, pool: PoolId) -> StoreResult<Self> {
        let mut labels: HashMap<MachineId, Vec<Label>> = HashMap::new();
        for (machine, label) in store.labels(pool).await? {
            labels.entry(machine).or_default().push(label);
        }
        Ok(Self { rules: store.access_rules(pool).await?, labels })
    }

    /// The machines as the rules see them.
    pub fn members<'a>(&'a self, machines: &'a [MachineWithPresence]) -> Vec<Member<'a>> {
        machines
            .iter()
            .map(|m| Member { id: m.machine.id, labels: self.labels.get(&m.machine.id).map_or(&[], Vec::as_slice) })
            .collect()
    }
}

/// What `machine` accepts over the mesh, for its agent. `None` in allow-all pools.
pub fn firewall_for(
    pool: &Pool,
    machine: &domain::machines::Machine,
    machines: &[MachineWithPresence],
    access: &Access,
) -> Option<proto::Firewall> {
    let now = domain::time::Timestamp::now();
    let isolated: Vec<MachineId> =
        machines.iter().filter(|m| m.machine.is_isolated(now)).map(|m| m.machine.id).collect();
    let everyone = |from: MachineId| Inbound { from, protocol: Protocol::Any, ports: Vec::new() };
    let inbound = if isolated.contains(&machine.id) {
        // In isolation: only the hub may reach it.
        pool.hub_machine_id.filter(|h| *h != machine.id).map(everyone).into_iter().collect()
    } else {
        match domain::access::inbound(pool.access_mode, &access.rules, &access.members(machines), machine.id) {
            Some(allowed) => allowed.into_iter().filter(|i| !isolated.contains(&i.from)).collect(),
            // Allow-all, unless someone is isolated: then everyone but them.
            None if isolated.is_empty() => return None,
            None => machines
                .iter()
                .map(|m| m.machine.id)
                .filter(|id| *id != machine.id && !isolated.contains(id))
                .map(everyone)
                .collect::<Vec<_>>(),
        }
    };
    let ip = |id: MachineId| machines.iter().find(|m| m.machine.id == id).map(|m| m.machine.mesh_ip.0);
    let allow: Vec<proto::Allow> = inbound
        .iter()
        .filter_map(|Inbound { from, protocol, ports }| {
            Some(proto::Allow {
                from: ip(*from)?,
                protocol: match protocol {
                    Protocol::Tcp => proto::Protocol::Tcp,
                    Protocol::Udp => proto::Protocol::Udp,
                    Protocol::Icmp => proto::Protocol::Icmp,
                    Protocol::Any => proto::Protocol::Any,
                },
                ports: ports.iter().map(|p| (p.from, p.to)).collect(),
            })
        })
        .collect();
    // The version names the rule set itself, so the panel can tell whether an agent's
    // applied rules are the current ones without keeping a counter.
    let json = serde_json::to_vec(&allow).unwrap_or_default();
    let digest = Sha256::digest(&json);
    let version = u64::from_be_bytes(digest[..8].try_into().unwrap_or([0; 8])) >> 1;
    Some(proto::Firewall { version, allow })
}

/// `machine`'s config, given its pool, the pool's live machines (including itself) and
/// its access rules.
pub fn config_for(
    pool: &Pool,
    machine: &domain::machines::Machine,
    machines: &[MachineWithPresence],
    access: &Access,
) -> proto::Config {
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
    // ponytail: hub and spoke, so a spoke's only peer is the hub and the hub needs every
    // peer to forward. Filtering peers by the rules starts with direct links (floor 8).
    let firewall = firewall_for(pool, machine, machines, access);
    proto::Config { address, listen_port, forward: is_hub, peers, firewall }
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
            log_retention_days: 7,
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
            maintenance_since: None,
            maintenance_until: None,
            maintenance_note: None,
            isolated: false,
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
        let cfg = config_for(&pool(Some(1)), &ms[0].machine, &ms, &Access::default());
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
        let cfg = config_for(&pool(Some(1)), &ms[1].machine, &ms, &Access::default());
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
        assert!(config_for(&pool(None), &ms[0].machine, &ms, &Access::default()).peers.is_empty());
    }

    #[test]
    fn an_isolated_machine_keeps_only_its_hub_link() {
        let mut ms = vec![machine(1, Some("203.0.113.10")), machine(2, None), machine(3, None)];
        ms[2].machine.maintenance_since = Some(Timestamp(0));
        ms[2].machine.isolated = true;
        let pool = pool(Some(1));
        let ip = |n: u8| -> std::net::IpAddr { format!("10.80.1.{n}").parse().expect("ip") };
        let from =
            |cfg: proto::Config| cfg.firewall.expect("rules").allow.into_iter().map(|a| a.from).collect::<Vec<_>>();
        assert_eq!(
            from(config_for(&pool, &ms[2].machine, &ms, &Access::default())),
            [ip(1)],
            "only the hub reaches it"
        );
        assert_eq!(
            from(config_for(&pool, &ms[1].machine, &ms, &Access::default())),
            [ip(1)],
            "the others stop taking its traffic"
        );
        ms[2].machine.isolated = false;
        assert!(config_for(&pool, &ms[1].machine, &ms, &Access::default()).firewall.is_none(), "allow-all again");
    }
}
