use crate::control::ioctl::{encode_name, GpAddDisplayRequest, GP_MAX_DISPLAYS};
use crate::control::session::SessionManager;
use crate::encoder::chunker::{
    build_ack_packet, build_control_packet, FrameKind, NamedChunk, WireHeader, HEADER_LEN,
    MSG_TYPE_ACK, MSG_TYPE_FRAME, MSG_TYPE_MSG, MSG_TYPE_PING,
};
use crate::encoder::ChunkSink;
use crate::transport::protocol::{DisplaySummary, PcEvent, PhoneCommand};
use anyhow::Result;
use bytes::Bytes;
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::net::UdpSocket;
use tokio::sync::mpsc;

#[derive(Clone)]
struct ClientRoute {
    addr: SocketAddr,
    device_name: String,
    last_seen_seq: Option<u32>,
    last_heartbeat: Instant,
    held_keys: Vec<u32>,
}

struct OutboundCtrl {
    addr: SocketAddr,
    client_id: u8,
    seq: u32,
    packet: Bytes,
    retries_left: u8,
    next_retry: Instant,
}

enum TxCmd {
    Reliable {
        addr: SocketAddr,
        client_id: u8,
        seq: u32,
        packet: Bytes,
    },
    Immediate {
        addr: SocketAddr,
        packet: Bytes,
    },
    AckSeq {
        client_id: u8,
        seq: u32,
    },
}

pub struct UdpBus {
    socket: Arc<UdpSocket>,
    clients: Arc<Mutex<HashMap<u8, ClientRoute>>>,
    ctrl_tx: mpsc::UnboundedSender<TxCmd>,
    next_seq: Arc<AtomicU32>,
}

pub struct UdpChunkSink {
    frame_tx: mpsc::Sender<NamedChunk>,
    idr_tx: mpsc::UnboundedSender<NamedChunk>,
}

impl ChunkSink for UdpChunkSink {
    fn push_chunks(&self, chunks: Vec<NamedChunk>) {
        for c in chunks {
            let _ = c.describe();
            if c.kind == FrameKind::Idr {
                let _ = self.idr_tx.send(c);
            } else if self.frame_tx.try_send(c).is_err() {
                // Bounded drop-on-full pacing guard for P-frames only.
            }
        }
    }
}

impl UdpBus {
    pub fn latest_connected_mobile(&self, max_age: Duration) -> Option<(u8, String, IpAddr)> {
        let now = Instant::now();
        let map = self.clients.lock().ok()?;
        map.iter()
            .filter(|(_, c)| now.duration_since(c.last_heartbeat) <= max_age)
            .max_by_key(|(_, c)| c.last_heartbeat)
            .map(|(&id, c)| (id, c.device_name.clone(), c.addr.ip()))
    }

    pub async fn bind(bind_addr: SocketAddr) -> Result<(Self, Arc<dyn ChunkSink>)> {
        let socket = Arc::new(UdpSocket::bind(bind_addr).await?);
        let clients = Arc::new(Mutex::new(HashMap::<u8, ClientRoute>::new()));
        let (ctrl_tx, mut ctrl_rx) = mpsc::unbounded_channel::<TxCmd>();
        let (frame_tx, mut frame_rx) = mpsc::channel::<NamedChunk>(1024);
        let (idr_tx, mut idr_rx) = mpsc::unbounded_channel::<NamedChunk>();

        let sink: Arc<dyn ChunkSink> = Arc::new(UdpChunkSink { frame_tx, idr_tx });

        let sock_tx = socket.clone();
        let clients_tx = clients.clone();
        tokio::spawn(async move {
            let mut pending_retries: VecDeque<OutboundCtrl> = VecDeque::new();
            let mut tick = tokio::time::interval(Duration::from_millis(25));

            let handle_tx_cmd = |cmd: TxCmd, retries: &mut VecDeque<OutboundCtrl>| match cmd {
                TxCmd::Immediate { addr, packet } => {
                    let sock = sock_tx.clone();
                    tokio::spawn(async move {
                        let _ = sock.send_to(&packet, addr).await;
                    });
                }
                TxCmd::Reliable {
                    addr,
                    client_id,
                    seq,
                    packet,
                } => {
                    let sock = sock_tx.clone();
                    let pkt_clone = packet.clone();
                    tokio::spawn(async move {
                        let _ = sock.send_to(&pkt_clone, addr).await;
                    });
                    retries.push_back(OutboundCtrl {
                        addr,
                        client_id,
                        seq,
                        packet,
                        retries_left: 5,
                        next_retry: Instant::now() + Duration::from_millis(100),
                    });
                }
                TxCmd::AckSeq { client_id, seq } => {
                    retries.retain(|item| !(item.client_id == client_id && item.seq == seq));
                }
            };

            loop {
                while let Ok(cmd) = ctrl_rx.try_recv() {
                    handle_tx_cmd(cmd, &mut pending_retries);
                }

                while let Ok(chunk) = idr_rx.try_recv() {
                    let target = clients_tx
                        .lock()
                        .ok()
                        .and_then(|g| g.get(&chunk.client_id).map(|c| c.addr));
                    if let Some(addr) = target {
                        let _ = sock_tx.send_to(&chunk.wire, addr).await;
                    }
                }

                tokio::select! {
                    biased;
                    Some(cmd) = ctrl_rx.recv() => {
                        handle_tx_cmd(cmd, &mut pending_retries);
                    }
                    Some(chunk) = idr_rx.recv() => {
                        let target = clients_tx
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&chunk.client_id).map(|c| c.addr));
                        if let Some(addr) = target {
                            let _ = sock_tx.send_to(&chunk.wire, addr).await;
                        }
                    }
                    Some(chunk) = frame_rx.recv() => {
                        while let Ok(cmd) = ctrl_rx.try_recv() {
                            handle_tx_cmd(cmd, &mut pending_retries);
                        }
                        while let Ok(idr) = idr_rx.try_recv() {
                            let target = clients_tx
                                .lock()
                                .ok()
                                .and_then(|g| g.get(&idr.client_id).map(|c| c.addr));
                            if let Some(addr) = target {
                                let _ = sock_tx.send_to(&idr.wire, addr).await;
                            }
                        }
                        let target = clients_tx
                            .lock()
                            .ok()
                            .and_then(|g| g.get(&chunk.client_id).map(|c| c.addr));
                        if let Some(addr) = target {
                            let _ = sock_tx.send_to(&chunk.wire, addr).await;
                        }
                    }
                    _ = tick.tick() => {
                        let now = Instant::now();
                        let mut requeue = VecDeque::new();
                        while let Some(mut item) = pending_retries.pop_front() {
                            if now >= item.next_retry && item.retries_left > 0 {
                                let _ = sock_tx.send_to(&item.packet, item.addr).await;
                                item.retries_left -= 1;
                                item.next_retry = now + Duration::from_millis(100);
                                if item.retries_left > 0 {
                                    requeue.push_back(item);
                                }
                            } else {
                                requeue.push_back(item);
                            }
                        }
                        pending_retries = requeue;
                    }
                }
            }
        });

        let bus = Self {
            socket,
            clients,
            ctrl_tx,
            next_seq: Arc::new(AtomicU32::new(1)),
        };
        Ok((bus, sink))
    }

    fn alloc_server_seq(&self) -> u32 {
        let s = self.next_seq.fetch_add(1, Ordering::Relaxed);
        if s == 0 {
            self.next_seq.fetch_add(1, Ordering::Relaxed)
        } else {
            s
        }
    }

    fn resolve_target_addr(&self, client_id: u8, fallback: SocketAddr) -> SocketAddr {
        self.clients
            .lock()
            .ok()
            .and_then(|g| g.get(&client_id).map(|c| c.addr))
            .unwrap_or(fallback)
    }

    pub fn send_reliable_msg(&self, addr: SocketAddr, client_id: u8, seq: u32, event: &PcEvent) {
        if let Ok(json) = serde_json::to_vec(event) {
            let pkt = build_control_packet(MSG_TYPE_MSG, client_id, seq, &json);
            let _ = self.ctrl_tx.send(TxCmd::Reliable {
                addr,
                client_id,
                seq,
                packet: pkt,
            });
        }
    }

    pub fn send_event_to_client(&self, client_id: u8, event: &PcEvent) {
        let addr = self
            .clients
            .lock()
            .ok()
            .and_then(|g| g.get(&client_id).map(|c| c.addr));
        if let Some(addr) = addr {
            let seq = self.alloc_server_seq();
            self.send_reliable_msg(addr, client_id, seq, event);
        }
    }

    pub fn broadcast_event(&self, event: &PcEvent) {
        let targets: Vec<(u8, SocketAddr)> = self
            .clients
            .lock()
            .ok()
            .map(|g| g.iter().map(|(&id, c)| (id, c.addr)).collect())
            .unwrap_or_default();
        for (client_id, addr) in targets {
            let seq = self.alloc_server_seq();
            self.send_reliable_msg(addr, client_id, seq, event);
        }
    }

    pub fn notify_stream_started(&self, mgr: &SessionManager, client_id: u8, name: &str) {
        let (width, height, fps) = mgr
            .drv
            .list_displays()
            .ok()
            .and_then(|resp| {
                let count = (resp.count as usize).min(GP_MAX_DISPLAYS);
                (0..count).find_map(|i| {
                    resp.read_info(i)
                        .filter(|it| it.name.eq_ignore_ascii_case(name))
                        .map(|it| (Some(it.width), Some(it.height), Some(it.refresh_rate)))
                })
            })
            .unwrap_or((None, None, None));

        self.send_event_to_client(
            client_id,
            &PcEvent::StreamStarted {
                name: name.to_string(),
                width,
                height,
                fps,
            },
        );
    }

    pub fn notify_stream_stopped(&self, name: Option<String>, reason: &str) {
        self.broadcast_event(&PcEvent::StreamStopped {
            name,
            reason: Some(reason.to_string()),
        });
    }

    pub fn notify_peer_crashed(&self, message: &str) {
        self.broadcast_event(&PcEvent::PeerCrashed {
            message: Some(message.to_string()),
        });
    }

    pub async fn run_recv_loop(&self, mgr: Arc<SessionManager>) -> Result<()> {
        let mut buf = vec![0u8; 65535];
        let mut reap = tokio::time::interval(Duration::from_secs(3));

        loop {
            tokio::select! {
                res = self.socket.recv_from(&mut buf) => {
                    let (len, peer) = res?;
                    let pkt = &buf[..len];
                    let Some(hdr) = WireHeader::decode(pkt) else {
                        continue;
                    };
                    let payload = &pkt[HEADER_LEN..];

                    match hdr.msg_type {
                        MSG_TYPE_PING => {
                            {
                                if let Ok(mut map) = self.clients.lock() {
                                    if let Some(c) = map.get_mut(&hdr.client_id) {
                                        c.last_heartbeat = Instant::now();
                                    }
                                }
                            }
                            let ack = build_ack_packet(hdr.client_id, hdr.seq_or_frame);
                            let _ = self.ctrl_tx.send(TxCmd::Immediate { addr: peer, packet: ack });
                        }
                        MSG_TYPE_ACK => {
                            {
                                if let Ok(mut map) = self.clients.lock() {
                                    if let Some(c) = map.get_mut(&hdr.client_id) {
                                        c.last_heartbeat = Instant::now();
                                    }
                                }
                            }
                            let _ = self.ctrl_tx.send(TxCmd::AckSeq {
                                client_id: hdr.client_id,
                                seq: hdr.seq_or_frame,
                            });
                        }
                        MSG_TYPE_MSG => {
                            let ack = build_ack_packet(hdr.client_id, hdr.seq_or_frame);
                            let _ = self.ctrl_tx.send(TxCmd::Immediate { addr: peer, packet: ack });

                            let is_dup = {
                                let mut map = match self.clients.lock() {
                                    Ok(g) => g,
                                    Err(_) => continue,
                                };
                                let entry = map.entry(hdr.client_id).or_insert(ClientRoute {
                                    addr: peer,
                                    device_name: String::new(),
                                    last_seen_seq: None,
                                    last_heartbeat: Instant::now(),
                                    held_keys: Vec::new(),
                                });
                                entry.last_heartbeat = Instant::now();
                                if entry.last_seen_seq == Some(hdr.seq_or_frame) {
                                    true
                                } else {
                                    entry.last_seen_seq = Some(hdr.seq_or_frame);
                                    false
                                }
                            };

                            if is_dup {
                                continue;
                            }

                            let Ok(cmd) = serde_json::from_slice::<PhoneCommand>(payload) else {
                                continue;
                            };

                            let reply = self.handle_command(&mgr, hdr.client_id, peer, cmd);
                            let target_addr = self.resolve_target_addr(hdr.client_id, peer);
                            let seq = self.alloc_server_seq();
                            self.send_reliable_msg(target_addr, hdr.client_id, seq, &reply);
                        }
                        MSG_TYPE_FRAME => {}
                        _ => {}
                    }
                }
                _ = reap.tick() => {
                    let now = Instant::now();
                    let stale: Vec<(u8, SocketAddr)> = {
                        match self.clients.lock() {
                            Ok(map) => map
                                .iter()
                                .filter_map(|(id, c)| {
                                    if now.duration_since(c.last_heartbeat) > Duration::from_secs(12) {
                                        Some((*id, c.addr))
                                    } else {
                                        None
                                    }
                                })
                                .collect(),
                            Err(_) => Vec::new(),
                        }
                    };
                    for (id, addr) in stale {
                        let seq = self.alloc_server_seq();
                        self.send_reliable_msg(
                            addr,
                            id,
                            seq,
                            &PcEvent::PeerCrashed {
                                message: Some("heartbeat_timeout".into()),
                            },
                        );

                        let held = {
                            self.clients
                                .lock()
                                .ok()
                                .and_then(|mut map| map.remove(&id).map(|c| c.held_keys))
                                .unwrap_or_default()
                        };
                        mgr.turn_off_for_client(id, true);
                        if !held.is_empty() {
                            eprintln!("[guard] released {} held keys for stale client {id}", held.len());
                        }
                        eprintln!("[guard] stopped sessions for stale client {id}");
                    }
                }
            }
        }
    }

    fn handle_command(
        &self,
        mgr: &Arc<SessionManager>,
        client_id: u8,
        peer: SocketAddr,
        cmd: PhoneCommand,
    ) -> PcEvent {
        match cmd {
            PhoneCommand::Hello { device, udp_port } => {
                let target_addr = udp_port
                    .map(|p| SocketAddr::new(peer.ip(), p))
                    .unwrap_or(peer);
                if let Ok(mut map) = self.clients.lock() {
                    let entry = map.entry(client_id).or_insert(ClientRoute {
                        addr: target_addr,
                        device_name: device.clone(),
                        last_seen_seq: None,
                        last_heartbeat: Instant::now(),
                        held_keys: Vec::new(),
                    });
                    entry.addr = target_addr;
                    entry.device_name = device.clone();
                    entry.last_heartbeat = Instant::now();
                }
                eprintln!("[udp] client {client_id} hello from {device} -> {target_addr}");
                PcEvent::HelloAck { client_id, ok: true }
            }
            PhoneCommand::List => match mgr.drv.list_displays() {
                Ok(resp) => {
                    let count = (resp.count as usize).min(GP_MAX_DISPLAYS);
                    let mut items = Vec::with_capacity(count);
                    for i in 0..count {
                        if let Some(it) = resp.read_info(i) {
                            items.push(DisplaySummary {
                                slot: it.slot_index,
                                name: it.name,
                                width: it.width,
                                height: it.height,
                                fps: it.refresh_rate,
                                active: it.is_active != 0,
                                powered_on: it.is_powered_on != 0,
                                frames: it.frame_counter,
                            });
                        }
                    }
                    PcEvent::Displays { items }
                }
                Err(e) => PcEvent::Status {
                    ok: false,
                    action: "list".into(),
                    message: format!("{e:#}"),
                },
            },
            PhoneCommand::Add {
                name,
                width,
                height,
                fps,
            } => {
                let mut req = GpAddDisplayRequest::default();
                req.client_pid = mgr.pid;
                req.name = encode_name(&name);
                req.width = width.unwrap_or(1280);
                req.height = height.unwrap_or(720);
                req.refresh_rate = fps.unwrap_or(30);
                match mgr.drv.add_display(&req) {
                    Ok(()) => PcEvent::Status {
                        ok: true,
                        action: "add".into(),
                        message: format!("Added '{name}'"),
                    },
                    Err(e) => PcEvent::Status {
                        ok: false,
                        action: "add".into(),
                        message: format!("{e:#}"),
                    },
                }
            }
            PhoneCommand::Update {
                name,
                width,
                height,
                fps,
            } => match mgr.drv.update_display(&name, width, height, fps) {
                Ok(()) => PcEvent::Status {
                    ok: true,
                    action: "update".into(),
                    message: format!("Updated '{name}'"),
                },
                Err(e) => PcEvent::Status {
                    ok: false,
                    action: "update".into(),
                    message: format!("{e:#}"),
                },
            },
            PhoneCommand::On { name, .. } => match mgr.turn_on(&name, client_id) {
                Ok(()) => {
                    self.notify_stream_started(mgr, client_id, &name);
                    PcEvent::Status {
                        ok: true,
                        action: "on".into(),
                        message: format!("ON '{name}'"),
                    }
                }
                Err(e) => PcEvent::Status {
                    ok: false,
                    action: "on".into(),
                    message: format!("{e:#}"),
                },
            },
            PhoneCommand::Off { name } => match mgr.turn_off(&name, true) {
                Ok(()) => {
                    self.notify_stream_stopped(Some(name.clone()), "off");
                    PcEvent::Status {
                        ok: true,
                        action: "off".into(),
                        message: format!("OFF '{name}'"),
                    }
                }
                Err(e) => PcEvent::Status {
                    ok: false,
                    action: "off".into(),
                    message: format!("{e:#}"),
                },
            },
            PhoneCommand::Remove { name } => {
                let _ = mgr.turn_off(&name, true);
                match mgr.drv.remove_display(&name) {
                    Ok(()) => {
                        self.notify_stream_stopped(Some(name.clone()), "removed");
                        PcEvent::Status {
                            ok: true,
                            action: "remove".into(),
                            message: format!("Removed '{name}'"),
                        }
                    }
                    Err(e) => PcEvent::Status {
                        ok: false,
                        action: "remove".into(),
                        message: format!("{e:#}"),
                    },
                }
            }
            PhoneCommand::Idr { name, reason } => {
                mgr.request_idr(&name);
                PcEvent::Status {
                    ok: true,
                    action: "idr".into(),
                    message: format!(
                        "IDR requested for '{name}' ({})",
                        reason.unwrap_or_else(|| "phone".into())
                    ),
                }
            }
            PhoneCommand::KeyDown { code } => {
                if let Ok(mut map) = self.clients.lock() {
                    if let Some(c) = map.get_mut(&client_id) {
                        if !c.held_keys.contains(&code) {
                            c.held_keys.push(code);
                        }
                    }
                }
                PcEvent::Status {
                    ok: true,
                    action: "key_down".into(),
                    message: format!("code={code}"),
                }
            }
            PhoneCommand::KeyUp { code } => {
                if let Ok(mut map) = self.clients.lock() {
                    if let Some(c) = map.get_mut(&client_id) {
                        c.held_keys.retain(|&k| k != code);
                    }
                }
                PcEvent::Status {
                    ok: true,
                    action: "key_up".into(),
                    message: format!("code={code}"),
                }
            }
            PhoneCommand::Touch { x, y, action } => PcEvent::Status {
                ok: true,
                action: "touch".into(),
                message: format!("{action} ({x:.1},{y:.1})"),
            },
        }
    }
}
