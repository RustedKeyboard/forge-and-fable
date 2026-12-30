use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};
use std::str::FromStr;
use std::sync::Arc;
use std::time::Duration;

use iroh::{EndpointAddr, RelayUrl, TransportAddr};
use rpg_core::Difficulty;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::net::UdpSocket;
use tokio::sync::{oneshot, watch, RwLock};
use tokio::time::{interval, timeout};

use crate::error::NetError;
use crate::identity::{endpoint_id_from_public_key, PeerId};
use crate::nat::{CandidateKind, NetworkCandidate};
use crate::room_code::{decode_hex, encode_hex_lower};
use crate::signaling::now_epoch_secs;

/// DNS-SD service type for local Forge & Fable multiplayer tables.
pub const MDNS_SERVICE_TYPE: &str = "_forgefable._udp.local.";

/// Standard IPv4 mDNS multicast group (RFC 6762).
pub const MDNS_MULTICAST_V4: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);

/// Standard mDNS UDP port (RFC 6762).
pub const MDNS_PORT: u16 = 5353;

const DNS_TYPE_A: u16 = 1;
const DNS_TYPE_PTR: u16 = 12;
const DNS_TYPE_TXT: u16 = 16;
const DNS_TYPE_AAAA: u16 = 28;
const DNS_TYPE_SRV: u16 = 33;
const DNS_TYPE_ANY: u16 = 255;
const DNS_CLASS_IN: u16 = 1;
const DNS_CLASS_CACHE_FLUSH: u16 = 0x8001;

/// Configuration for LAN mDNS discovery & advertising.
#[derive(Debug, Clone)]
pub struct MdnsConfig {
    pub multicast_addr: SocketAddrV4,
    pub bind_addr: SocketAddrV4,
    pub use_multicast: bool,
    pub announce_interval: Duration,
    pub record_ttl_secs: u32,
}

impl Default for MdnsConfig {
    fn default() -> Self {
        Self {
            multicast_addr: SocketAddrV4::new(MDNS_MULTICAST_V4, MDNS_PORT),
            bind_addr: SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, MDNS_PORT),
            use_multicast: true,
            announce_interval: Duration::from_secs(4),
            record_ttl_secs: 120,
        }
    }
}

/// Host metadata advertised over LAN mDNS (`_forgefable._udp.local.`).
///
/// Note: The Room Code is NEVER broadcast on the LAN. Guests discover the Host's presence and
/// LAN addresses automatically, then authenticate using the Room Code or Host approval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanGameAdvertisement {
    pub host_peer_id: PeerId,
    pub host_public_key: [u8; 32],
    pub campaign_title: String,
    pub host_display_name: String,
    pub difficulty: Difficulty,
    pub party_count: u8,
    pub max_party_size: u8,
    pub port: u16,
    pub addrs: Vec<IpAddr>,
    pub room_code_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
}

impl LanGameAdvertisement {
    /// Deterministic DNS-SD instance FQDN (`<peer_id>._forgefable._udp.local.`).
    pub fn instance_fqdn(&self) -> String {
        format!("{}.{MDNS_SERVICE_TYPE}", self.host_peer_id.as_str())
    }

    /// Deterministic local hostname (`ff-<peer_id>.local.`).
    pub fn host_target_fqdn(&self) -> String {
        format!("ff-{}.local.", self.host_peer_id.as_str().to_ascii_lowercase())
    }
}

/// Discovered LAN multiplayer table returned by `MdnsBrowser`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LanDiscoveredHost {
    pub instance_name: String,
    pub host_peer_id: PeerId,
    pub host_public_key: [u8; 32],
    pub campaign_title: String,
    pub host_display_name: String,
    pub difficulty: Difficulty,
    pub party_count: u8,
    pub max_party_size: u8,
    pub port: u16,
    pub addrs: Vec<IpAddr>,
    pub room_code_required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay_url: Option<String>,
    pub ttl_secs: u32,
    pub last_seen_epoch_s: u64,
}

impl LanDiscoveredHost {
    /// Converts discovered IP + UDP port pairs into prioritized `NetworkCandidate`s.
    pub fn to_candidates(&self) -> Vec<NetworkCandidate> {
        self.addrs
            .iter()
            .map(|ip| {
                let kind = match ip {
                    IpAddr::V4(_) => CandidateKind::LanV4,
                    IpAddr::V6(_) => CandidateKind::GlobalV6,
                };
                NetworkCandidate {
                    addr: SocketAddr::new(*ip, self.port),
                    kind,
                }
            })
            .collect()
    }

    /// Converts this discovered LAN host into an `iroh::EndpointAddr` combining LAN IPs
    /// and any advertised self-hosted `relay_url`.
    pub fn to_iroh_endpoint_addr(&self) -> Result<EndpointAddr, NetError> {
        let host_id = endpoint_id_from_public_key(&self.host_public_key)?;
        let mut addrs: Vec<TransportAddr> = self
            .addrs
            .iter()
            .map(|ip| TransportAddr::Ip(SocketAddr::new(*ip, self.port)))
            .collect();
        if let Some(ref raw_relay) = self.relay_url {
            let trimmed = raw_relay.trim();
            if !trimmed.is_empty() {
                if let Ok(url) = RelayUrl::from_str(trimmed) {
                    addrs.push(TransportAddr::Relay(url));
                }
            }
        }
        Ok(EndpointAddr::from_parts(host_id, addrs))
    }
}

/// Running LAN mDNS responder advertising a Host table on `_forgefable._udp.local.`.
pub struct MdnsAdvertiser {
    local_addr: SocketAddr,
    ad: Arc<RwLock<LanGameAdvertisement>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl MdnsAdvertiser {
    pub async fn start(ad: LanGameAdvertisement, config: MdnsConfig) -> Result<Self, NetError> {
        let socket = bind_mdns_socket(&config)?;
        let local_addr = socket.local_addr()?;
        let ad_arc = Arc::new(RwLock::new(ad));
        let ad_clone = Arc::clone(&ad_arc);
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();

        let target = SocketAddr::V4(config.multicast_addr);
        let ttl = config.record_ttl_secs;
        let announce_every = config.announce_interval;

        let task = tokio::spawn(async move {
            // Send initial unsolicited announcement.
            if let Ok(pkt) = encode_mdns_response(&*ad_clone.read().await, ttl) {
                let _ = socket.send_to(&pkt, target).await;
            }

            let mut ticker = interval(announce_every);
            ticker.tick().await;
            let mut buf = [0u8; 2048];

            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => {
                        // RFC 6762 goodbye packet (TTL = 0) so peers remove us immediately.
                        if let Ok(goodbye) = encode_mdns_response(&*ad_clone.read().await, 0) {
                            let _ = socket.send_to(&goodbye, target).await;
                        }
                        break;
                    }
                    _ = ticker.tick() => {
                        if let Ok(pkt) = encode_mdns_response(&*ad_clone.read().await, ttl) {
                            let _ = socket.send_to(&pkt, target).await;
                        }
                    }
                    recv_res = socket.recv_from(&mut buf) => {
                        let Ok((len, from)) = recv_res else {
                            continue;
                        };
                        if is_forge_service_query(&buf[..len]) {
                            if let Ok(pkt) = encode_mdns_response(&*ad_clone.read().await, ttl) {
                                let dest = if config.use_multicast { target } else { from };
                                let _ = socket.send_to(&pkt, dest).await;
                            }
                        }
                    }
                }
            }
        });

        Ok(Self {
            local_addr,
            ad: ad_arc,
            shutdown_tx: Some(shutdown_tx),
            task: Some(task),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub async fn update(&self, ad: LanGameAdvertisement) {
        *self.ad.write().await = ad;
    }

    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.task.take() {
            let _ = timeout(Duration::from_millis(500), handle).await;
        }
    }
}

impl Drop for MdnsAdvertiser {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.task.take() {
            handle.abort();
        }
    }
}

/// Live LAN mDNS browser discovering `_forgefable._udp.local.` tables.
pub struct MdnsBrowser {
    hosts_rx: watch::Receiver<Vec<LanDiscoveredHost>>,
    shutdown_tx: Option<oneshot::Sender<()>>,
    task: Option<tokio::task::JoinHandle<()>>,
}

impl MdnsBrowser {
    /// Performs a bounded one-shot LAN discovery scan for `scan_duration`.
    pub async fn browse_once(
        scan_duration: Duration,
        config: MdnsConfig,
    ) -> Result<Vec<LanDiscoveredHost>, NetError> {
        let browser = Self::start(config).await?;
        tokio::time::sleep(scan_duration).await;
        let snapshot = browser.current_hosts();
        browser.stop().await;
        Ok(snapshot)
    }

    /// Starts continuous LAN mDNS browsing, sending PTR queries and updating a watch channel.
    pub async fn start(config: MdnsConfig) -> Result<Self, NetError> {
        let socket = bind_mdns_socket(&config)?;
        let (hosts_tx, hosts_rx) = watch::channel(Vec::new());
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel();
        let target = SocketAddr::V4(config.multicast_addr);

        let task = tokio::spawn(async move {
            let query = encode_mdns_query(MDNS_SERVICE_TYPE);
            let _ = socket.send_to(&query, target).await;

            let mut known: HashMap<PeerId, LanDiscoveredHost> = HashMap::new();
            let mut requery = interval(Duration::from_secs(3));
            requery.tick().await;
            let mut buf = [0u8; 4096];

            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    _ = requery.tick() => {
                        let _ = socket.send_to(&query, target).await;
                        // Prune expired entries.
                        let now = now_epoch_secs();
                        let before = known.len();
                        known.retain(|_, h| now.saturating_sub(h.last_seen_epoch_s) <= h.ttl_secs as u64);
                        if known.len() != before {
                            let mut list: Vec<_> = known.values().cloned().collect();
                            list.sort_by(|a, b| a.campaign_title.cmp(&b.campaign_title));
                            let _ = hosts_tx.send(list);
                        }
                    }
                    recv_res = socket.recv_from(&mut buf) => {
                        let Ok((len, from)) = recv_res else {
                            continue;
                        };
                        if let Ok(Some((mut host, is_goodbye))) = decode_mdns_response(&buf[..len]) {
                            if host.addrs.is_empty() {
                                host.addrs.push(from.ip());
                            }
                            if is_goodbye {
                                known.remove(&host.host_peer_id);
                            } else {
                                known.insert(host.host_peer_id.clone(), host);
                            }
                            let mut list: Vec<_> = known.values().cloned().collect();
                            list.sort_by(|a, b| a.campaign_title.cmp(&b.campaign_title));
                            let _ = hosts_tx.send(list);
                        }
                    }
                }
            }
        });

        Ok(Self {
            hosts_rx,
            shutdown_tx: Some(shutdown_tx),
            task: Some(task),
        })
    }

    pub fn current_hosts(&self) -> Vec<LanDiscoveredHost> {
        self.hosts_rx.borrow().clone()
    }

    pub fn subscribe(&self) -> watch::Receiver<Vec<LanDiscoveredHost>> {
        self.hosts_rx.clone()
    }

    pub async fn stop(mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.task.take() {
            let _ = timeout(Duration::from_millis(500), handle).await;
        }
    }
}

impl Drop for MdnsBrowser {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        if let Some(handle) = self.task.take() {
            handle.abort();
        }
    }
}

fn bind_mdns_socket(config: &MdnsConfig) -> Result<UdpSocket, NetError> {
    let sock = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::UDP))
        .map_err(|e| NetError::Mdns(format!("failed to create mDNS UDP socket: {e}")))?;
    sock.set_reuse_address(true)
        .map_err(|e| NetError::Mdns(format!("failed to set SO_REUSEADDR: {e}")))?;
    #[cfg(all(unix, not(target_os = "solaris"), not(target_os = "illumos")))]
    {
        let _ = sock.set_reuse_port(true);
    }
    sock.set_nonblocking(true)
        .map_err(|e| NetError::Mdns(format!("failed to set nonblocking: {e}")))?;
    sock.bind(&SocketAddr::V4(config.bind_addr).into())
        .map_err(|e| NetError::Mdns(format!("failed to bind mDNS socket {}: {e}", config.bind_addr)))?;

    if config.use_multicast {
        sock.join_multicast_v4(config.multicast_addr.ip(), &Ipv4Addr::UNSPECIFIED)
            .map_err(|e| NetError::Mdns(format!("failed to join mDNS multicast group: {e}")))?;
        let _ = sock.set_multicast_loop_v4(true);
        let _ = sock.set_multicast_ttl_v4(255);
    }

    let std_sock: std::net::UdpSocket = sock.into();
    UdpSocket::from_std(std_sock)
        .map_err(|e| NetError::Mdns(format!("failed to wrap mDNS socket in tokio: {e}")))
}

// ============================================================================
// Pure-Rust RFC 1035 / RFC 6762 / RFC 6763 DNS Wire Codec
// ============================================================================

/// Encodes a standard mDNS PTR query for `service_type` (e.g. `_forgefable._udp.local.`).
pub fn encode_mdns_query(service_type: &str) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    // Header: ID=0, Flags=0x0000 (standard query), QDCOUNT=1, AN/NS/AR=0
    pkt.extend_from_slice(&[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    write_dns_name(&mut pkt, service_type);
    pkt.extend_from_slice(&DNS_TYPE_PTR.to_be_bytes());
    pkt.extend_from_slice(&DNS_CLASS_IN.to_be_bytes());
    pkt
}

/// Returns true if `pkt` is a DNS query asking for `_forgefable._udp.local.` (PTR or ANY).
pub fn is_forge_service_query(pkt: &[u8]) -> bool {
    if pkt.len() < 12 {
        return false;
    }
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    if (flags & 0x8000) != 0 {
        return false; // response, not query
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]);
    let mut pos = 12usize;
    for _ in 0..qdcount {
        let Ok((name, next)) = read_dns_name(pkt, pos) else {
            return false;
        };
        if next + 4 > pkt.len() {
            return false;
        }
        let qtype = u16::from_be_bytes([pkt[next], pkt[next + 1]]);
        pos = next + 4;
        if name.eq_ignore_ascii_case(MDNS_SERVICE_TYPE)
            && (qtype == DNS_TYPE_PTR || qtype == DNS_TYPE_ANY)
        {
            return true;
        }
    }
    false
}

/// Encodes an authoritative mDNS response advertising `ad` with PTR, SRV, TXT, and A/AAAA records.
pub fn encode_mdns_response(ad: &LanGameAdvertisement, ttl_secs: u32) -> Result<Vec<u8>, NetError> {
    let instance_fqdn = ad.instance_fqdn();
    let target_fqdn = ad.host_target_fqdn();

    let mut records: Vec<Vec<u8>> = Vec::new();

    // 1. PTR record: _forgefable._udp.local. -> <instance>._forgefable._udp.local.
    {
        let mut rdata = Vec::new();
        write_dns_name(&mut rdata, &instance_fqdn);
        records.push(encode_rr(
            MDNS_SERVICE_TYPE,
            DNS_TYPE_PTR,
            DNS_CLASS_IN,
            ttl_secs,
            &rdata,
        ));
    }

    // 2. SRV record: <instance> -> priority=0, weight=0, port, target
    {
        let mut rdata = Vec::new();
        rdata.extend_from_slice(&0u16.to_be_bytes());
        rdata.extend_from_slice(&0u16.to_be_bytes());
        rdata.extend_from_slice(&ad.port.to_be_bytes());
        write_dns_name(&mut rdata, &target_fqdn);
        records.push(encode_rr(
            &instance_fqdn,
            DNS_TYPE_SRV,
            DNS_CLASS_CACHE_FLUSH,
            ttl_secs,
            &rdata,
        ));
    }

    // 3. TXT record: metadata key=value strings
    {
        let diff_str = match ad.difficulty {
            Difficulty::Story => "story",
            Difficulty::Adventurer => "adventurer",
            Difficulty::Heroic => "heroic",
            Difficulty::Ironman => "ironman",
        };
        let mut entries = vec![
            "v=1".to_string(),
            format!("pid={}", ad.host_peer_id.as_str()),
            format!("pk={}", encode_hex_lower(&ad.host_public_key)),
            format!("title={}", truncate_txt_val(&ad.campaign_title, 96)),
            format!("host={}", truncate_txt_val(&ad.host_display_name, 48)),
            format!("diff={diff_str}"),
            format!("party={}/{}", ad.party_count, ad.max_party_size),
            format!("locked={}", if ad.room_code_required { 1 } else { 0 }),
        ];
        if let Some(ref relay) = ad.relay_url {
            let trimmed = relay.trim();
            if !trimmed.is_empty() {
                entries.push(format!("relay={}", truncate_txt_val(trimmed, 128)));
            }
        }
        let mut rdata = Vec::new();
        for entry in entries {
            let bytes = entry.as_bytes();
            let len = bytes.len().min(255);
            rdata.push(len as u8);
            rdata.extend_from_slice(&bytes[..len]);
        }
        records.push(encode_rr(
            &instance_fqdn,
            DNS_TYPE_TXT,
            DNS_CLASS_CACHE_FLUSH,
            ttl_secs,
            &rdata,
        ));
    }

    // 4. A / AAAA records for each LAN address
    for addr in &ad.addrs {
        match addr {
            IpAddr::V4(v4) => {
                records.push(encode_rr(
                    &target_fqdn,
                    DNS_TYPE_A,
                    DNS_CLASS_CACHE_FLUSH,
                    ttl_secs,
                    &v4.octets(),
                ));
            }
            IpAddr::V6(v6) => {
                records.push(encode_rr(
                    &target_fqdn,
                    DNS_TYPE_AAAA,
                    DNS_CLASS_CACHE_FLUSH,
                    ttl_secs,
                    &v6.octets(),
                ));
            }
        }
    }

    let ancount = records.len() as u16;
    let mut pkt = Vec::with_capacity(512);
    // Header: ID=0, Flags=0x8400 (QR=1, AA=1), QDCOUNT=0, ANCOUNT=ancount, NS=0, AR=0
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0x8400u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&ancount.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    pkt.extend_from_slice(&0u16.to_be_bytes());
    for rec in records {
        pkt.extend_from_slice(&rec);
    }

    Ok(pkt)
}

/// Decodes an mDNS response packet into a `LanDiscoveredHost` + `is_goodbye` flag (`ttl == 0`).
pub fn decode_mdns_response(pkt: &[u8]) -> Result<Option<(LanDiscoveredHost, bool)>, NetError> {
    if pkt.len() < 12 {
        return Ok(None);
    }
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    if (flags & 0x8000) == 0 {
        return Ok(None); // query, not response
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]);
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]);
    let nscount = u16::from_be_bytes([pkt[8], pkt[9]]);
    let arcount = u16::from_be_bytes([pkt[10], pkt[11]]);

    let mut pos = 12usize;
    for _ in 0..qdcount {
        let (_, next) = read_dns_name(pkt, pos)?;
        if next + 4 > pkt.len() {
            return Err(NetError::Mdns("truncated mDNS question".into()));
        }
        pos = next + 4;
    }

    let total_rrs = ancount as usize + nscount as usize + arcount as usize;
    let mut ptr_instance: Option<String> = None;
    let mut ptr_ttl: Option<u32> = None;
    let mut srv_port: Option<u16> = None;
    let mut srv_target: Option<String> = None;
    let mut srv_ttl: Option<u32> = None;
    let mut txt_map: HashMap<String, String> = HashMap::new();
    let mut host_addrs: HashMap<String, Vec<IpAddr>> = HashMap::new();

    for _ in 0..total_rrs {
        let (name, after_name) = read_dns_name(pkt, pos)?;
        if after_name + 10 > pkt.len() {
            return Err(NetError::Mdns("truncated mDNS resource record".into()));
        }
        let rtype = u16::from_be_bytes([pkt[after_name], pkt[after_name + 1]]);
        let _rclass = u16::from_be_bytes([pkt[after_name + 2], pkt[after_name + 3]]);
        let ttl = u32::from_be_bytes([
            pkt[after_name + 4],
            pkt[after_name + 5],
            pkt[after_name + 6],
            pkt[after_name + 7],
        ]);
        let rdlength = u16::from_be_bytes([pkt[after_name + 8], pkt[after_name + 9]]) as usize;
        let rdata_start = after_name + 10;
        let rdata_end = rdata_start + rdlength;
        if rdata_end > pkt.len() {
            return Err(NetError::Mdns("truncated mDNS rdata".into()));
        }
        let rdata = &pkt[rdata_start..rdata_end];
        pos = rdata_end;

        match rtype {
            DNS_TYPE_PTR if name.eq_ignore_ascii_case(MDNS_SERVICE_TYPE) => {
                if let Ok((inst, _)) = read_dns_name(pkt, rdata_start) {
                    ptr_instance = Some(inst);
                    ptr_ttl = Some(ttl);
                }
            }
            DNS_TYPE_SRV if rdlength >= 6 => {
                let port = u16::from_be_bytes([rdata[4], rdata[5]]);
                if let Ok((target, _)) = read_dns_name(pkt, rdata_start + 6) {
                    if ptr_instance
                        .as_deref()
                        .map(|p| p.eq_ignore_ascii_case(&name))
                        .unwrap_or_else(|| name.to_ascii_lowercase().ends_with(MDNS_SERVICE_TYPE))
                    {
                        srv_port = Some(port);
                        srv_target = Some(target.to_ascii_lowercase());
                        srv_ttl = Some(ttl);
                        if ptr_instance.is_none() {
                            ptr_instance = Some(name);
                        }
                    }
                }
            }
            DNS_TYPE_TXT => {
                if ptr_instance
                    .as_deref()
                    .map(|p| p.eq_ignore_ascii_case(&name))
                    .unwrap_or_else(|| name.to_ascii_lowercase().ends_with(MDNS_SERVICE_TYPE))
                {
                    let mut idx = 0usize;
                    while idx < rdata.len() {
                        let slen = rdata[idx] as usize;
                        idx += 1;
                        if idx + slen > rdata.len() {
                            break;
                        }
                        if let Ok(entry) = std::str::from_utf8(&rdata[idx..idx + slen]) {
                            if let Some((k, v)) = entry.split_once('=') {
                                txt_map.insert(k.to_string(), v.to_string());
                            }
                        }
                        idx += slen;
                    }
                }
            }
            DNS_TYPE_A if rdlength == 4 => {
                let ip = IpAddr::V4(Ipv4Addr::new(rdata[0], rdata[1], rdata[2], rdata[3]));
                host_addrs
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .push(ip);
            }
            DNS_TYPE_AAAA if rdlength == 16 => {
                let mut octets = [0u8; 16];
                octets.copy_from_slice(rdata);
                let ip = IpAddr::V6(Ipv6Addr::from(octets));
                host_addrs
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .push(ip);
            }
            _ => {}
        }
    }

    let (Some(instance_name), Some(port)) = (ptr_instance, srv_port) else {
        return Ok(None);
    };

    let Some(pk_hex) = txt_map.get("pk") else {
        return Ok(None);
    };
    let pk_vec = decode_hex(pk_hex)?;
    if pk_vec.len() != 32 {
        return Ok(None);
    }
    let mut host_public_key = [0u8; 32];
    host_public_key.copy_from_slice(&pk_vec);
    let derived_peer_id = PeerId::from_public_key(&host_public_key);

    if let Some(pid_txt) = txt_map.get("pid") {
        if pid_txt != derived_peer_id.as_str() {
            return Err(NetError::Mdns(
                "mDNS TXT pid does not match host public key".into(),
            ));
        }
    }

    let difficulty = match txt_map.get("diff").map(String::as_str) {
        Some("story") => Difficulty::Story,
        Some("heroic") => Difficulty::Heroic,
        Some("ironman") => Difficulty::Ironman,
        _ => Difficulty::Adventurer,
    };

    let (party_count, max_party_size) = txt_map
        .get("party")
        .and_then(|s| s.split_once('/'))
        .and_then(|(c, m)| Some((c.parse::<u8>().ok()?, m.parse::<u8>().ok()?)))
        .unwrap_or((1, 4));

    let room_code_required = txt_map.get("locked").map(|v| v != "0").unwrap_or(true);
    let addrs = srv_target
        .as_ref()
        .and_then(|t| host_addrs.remove(t))
        .unwrap_or_default();

    let effective_ttl = srv_ttl.or(ptr_ttl).unwrap_or(120);
    let is_goodbye = effective_ttl == 0 || ptr_ttl == Some(0);

    Ok(Some((
        LanDiscoveredHost {
            instance_name,
            host_peer_id: derived_peer_id,
            host_public_key,
            campaign_title: txt_map
                .get("title")
                .cloned()
                .unwrap_or_else(|| "Forge & Fable Table".into()),
            host_display_name: txt_map
                .get("host")
                .cloned()
                .unwrap_or_else(|| "Host".into()),
            difficulty,
            party_count,
            max_party_size,
            port,
            addrs,
            room_code_required,
            relay_url: txt_map
                .get("relay")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty()),
            ttl_secs: effective_ttl,
            last_seen_epoch_s: now_epoch_secs(),
        },
        is_goodbye,
    )))
}

fn encode_rr(name: &str, rtype: u16, rclass: u16, ttl: u32, rdata: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(name.len() + 14 + rdata.len());
    write_dns_name(&mut out, name);
    out.extend_from_slice(&rtype.to_be_bytes());
    out.extend_from_slice(&rclass.to_be_bytes());
    out.extend_from_slice(&ttl.to_be_bytes());
    out.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
    out.extend_from_slice(rdata);
    out
}

fn write_dns_name(out: &mut Vec<u8>, fqdn: &str) {
    for label in fqdn.trim_end_matches('.').split('.') {
        if label.is_empty() {
            continue;
        }
        let bytes = label.as_bytes();
        let len = bytes.len().min(63);
        out.push(len as u8);
        out.extend_from_slice(&bytes[..len]);
    }
    out.push(0);
}

fn read_dns_name(pkt: &[u8], start: usize) -> Result<(String, usize), NetError> {
    let mut labels = Vec::new();
    let mut pos = start;
    let mut end_pos = None;
    let mut jumps = 0usize;

    loop {
        if pos >= pkt.len() {
            return Err(NetError::Mdns("DNS name extends past packet end".into()));
        }
        let len = pkt[pos];
        if len == 0 {
            if end_pos.is_none() {
                end_pos = Some(pos + 1);
            }
            break;
        }
        if (len & 0xc0) == 0xc0 {
            if pos + 1 >= pkt.len() {
                return Err(NetError::Mdns("truncated DNS compression pointer".into()));
            }
            jumps += 1;
            if jumps > 16 {
                return Err(NetError::Mdns("DNS name compression pointer loop".into()));
            }
            if end_pos.is_none() {
                end_pos = Some(pos + 2);
            }
            let ptr = (((len & 0x3f) as usize) << 8) | (pkt[pos + 1] as usize);
            pos = ptr;
            continue;
        }
        let label_len = len as usize;
        let next = pos + 1 + label_len;
        if next > pkt.len() {
            return Err(NetError::Mdns("DNS label exceeds packet length".into()));
        }
        let label = std::str::from_utf8(&pkt[pos + 1..next])
            .map_err(|_| NetError::Mdns("non-UTF8 DNS label".into()))?;
        labels.push(label.to_string());
        pos = next;
    }

    let mut fqdn = labels.join(".");
    if !fqdn.is_empty() {
        fqdn.push('.');
    }
    Ok((fqdn, end_pos.unwrap_or(pos)))
}

fn truncate_txt_val(s: &str, max_bytes: usize) -> String {
    let mut out = String::new();
    for ch in s.chars() {
        if out.len() + ch.len_utf8() > max_bytes {
            break;
        }
        out.push(ch);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::PeerIdentity;

    #[test]
    fn mdns_query_and_response_wire_roundtrip() {
        let query = encode_mdns_query(MDNS_SERVICE_TYPE);
        assert!(is_forge_service_query(&query));

        let id = PeerIdentity::generate();
        let ad = LanGameAdvertisement {
            host_peer_id: id.peer_id().clone(),
            host_public_key: id.public_key_bytes(),
            campaign_title: "Ashen Vale".into(),
            host_display_name: "Alden".into(),
            difficulty: Difficulty::Heroic,
            party_count: 2,
            max_party_size: 4,
            port: 49200,
            addrs: vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 55))],
            room_code_required: true,
            relay_url: Some(crate::relay::DEFAULT_RELAY_URL.to_string()),
        };

        let response = encode_mdns_response(&ad, 120).unwrap();
        assert!(!is_forge_service_query(&response));

        let (decoded, is_goodbye) = decode_mdns_response(&response).unwrap().unwrap();
        assert!(!is_goodbye);
        assert_eq!(decoded.host_peer_id, *id.peer_id());
        assert_eq!(decoded.host_public_key, id.public_key_bytes());
        assert_eq!(decoded.campaign_title, "Ashen Vale");
        assert_eq!(decoded.host_display_name, "Alden");
        assert_eq!(decoded.difficulty, Difficulty::Heroic);
        assert_eq!(decoded.party_count, 2);
        assert_eq!(decoded.max_party_size, 4);
        assert_eq!(decoded.port, 49200);
        assert_eq!(decoded.addrs, vec![IpAddr::V4(Ipv4Addr::new(192, 168, 1, 55))]);
        assert!(decoded.room_code_required);
        assert_eq!(
            decoded.relay_url.as_deref(),
            Some(crate::relay::DEFAULT_RELAY_URL)
        );
        let iroh_addr = decoded.to_iroh_endpoint_addr().unwrap();
        assert_eq!(iroh_addr.id, id.to_iroh_endpoint_id());

        // Goodbye packet sets TTL=0.
        let goodbye = encode_mdns_response(&ad, 0).unwrap();
        let (_, is_bye) = decode_mdns_response(&goodbye).unwrap().unwrap();
        assert!(is_bye);
    }
}
