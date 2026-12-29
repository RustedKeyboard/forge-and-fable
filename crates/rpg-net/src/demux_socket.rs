use std::fmt;
use std::io::{self, IoSliceMut};
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use quinn::udp::{RecvMeta, Transmit};
use quinn::{AsyncUdpSocket, UdpPoller};
use tokio::net::UdpSocket;
use tokio::sync::{mpsc, Mutex as AsyncMutex};

/// RFC 5389 STUN fixed magic cookie (`0x2112A442`).
pub const STUN_MAGIC_COOKIE: [u8; 4] = [0x21, 0x12, 0xA4, 0x42];

/// First byte + 4-byte magic prefix for Forge & Fable authenticated hole-punch probes (`0x02 "FFP1"`).
/// Disjoint from both RFC 5389 STUN (`0x00`/`0x01`) and QUIC (fixed bit `0x40` / RFC 7983).
pub const PUNCH_MAGIC_PREFIX: [u8; 5] = [0x02, b'F', b'F', b'P', b'1'];

const STUN_CHANNEL_CAP: usize = 64;
const PUNCH_CHANNEL_CAP: usize = 256;
const QUIC_CHANNEL_CAP: usize = 1024;
const MAX_UDP_PACKET_BYTES: usize = 65_535;

/// Classification of an incoming UDP datagram on the shared socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DatagramKind {
    Stun,
    Punch,
    Quic,
}

/// Classifies an incoming UDP datagram using RFC 7983-compatible first-byte + magic demultiplexing.
pub fn classify_datagram(data: &[u8]) -> DatagramKind {
    if data.len() >= 20 && (data[0] <= 0x01) && data[4..8] == STUN_MAGIC_COOKIE {
        DatagramKind::Stun
    } else if data.len() >= PUNCH_MAGIC_PREFIX.len()
        && data[..PUNCH_MAGIC_PREFIX.len()] == PUNCH_MAGIC_PREFIX
    {
        DatagramKind::Punch
    } else {
        DatagramKind::Quic
    }
}

/// Cloneable side-channel handle allowing `StunClient` and `HolePuncher` to transmit and receive
/// non-QUIC packets on the exact same OS-bound UDP port as `quinn::Endpoint`.
#[derive(Clone)]
pub struct DemuxHandle {
    socket: Arc<UdpSocket>,
    local_addr: SocketAddr,
    stun_rx: Arc<AsyncMutex<mpsc::Receiver<(SocketAddr, Vec<u8>)>>>,
    punch_rx: Arc<AsyncMutex<mpsc::Receiver<(SocketAddr, Vec<u8>)>>>,
    closed: Arc<AtomicBool>,
}

impl fmt::Debug for DemuxHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DemuxHandle")
            .field("local_addr", &self.local_addr)
            .finish()
    }
}

impl DemuxHandle {
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Sends a raw UDP datagram (STUN request or FFP1 hole-punch probe) from the shared socket.
    pub async fn send_raw(&self, payload: &[u8], target: SocketAddr) -> io::Result<usize> {
        self.socket.send_to(payload, target).await
    }

    /// Receives the next demultiplexed RFC 5389 STUN packet.
    pub async fn recv_stun(&self) -> Option<(SocketAddr, Vec<u8>)> {
        let mut rx = self.stun_rx.lock().await;
        rx.recv().await
    }

    /// Drains any stale STUN packets currently queued.
    pub async fn drain_stun(&self) {
        let mut rx = self.stun_rx.lock().await;
        while rx.try_recv().is_ok() {}
    }

    /// Receives the next demultiplexed FFP1 hole-punch packet.
    pub async fn recv_punch(&self) -> Option<(SocketAddr, Vec<u8>)> {
        let mut rx = self.punch_rx.lock().await;
        rx.recv().await
    }

    /// Drains any stale FFP1 punch packets currently queued.
    pub async fn drain_punch(&self) {
        let mut rx = self.punch_rx.lock().await;
        while rx.try_recv().is_ok() {}
    }

    /// Signals the background reader task to stop cleanly.
    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

/// A `quinn::AsyncUdpSocket` wrapper over a single OS UDP socket that multiplexes
/// STUN probes, authenticated FFP1 hole-punch packets, and QUIC traffic simultaneously.
pub struct DemuxUdpSocket {
    socket: Arc<UdpSocket>,
    local_addr: SocketAddr,
    quic_rx: Mutex<mpsc::Receiver<(SocketAddr, Vec<u8>)>>,
    closed: Arc<AtomicBool>,
    reader_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl fmt::Debug for DemuxUdpSocket {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DemuxUdpSocket")
            .field("local_addr", &self.local_addr)
            .finish()
    }
}

impl DemuxUdpSocket {
    /// Binds a new OS UDP socket on `bind_addr` (e.g., `0.0.0.0:0`) and spawns the
    /// background packet demultiplexer task.
    pub async fn bind(bind_addr: SocketAddr) -> io::Result<(Arc<Self>, DemuxHandle)> {
        let socket = UdpSocket::bind(bind_addr).await?;
        Self::from_tokio_socket(socket)
    }

    /// Wraps an already-bound `tokio::net::UdpSocket` with the background demultiplexer.
    pub fn from_tokio_socket(socket: UdpSocket) -> io::Result<(Arc<Self>, DemuxHandle)> {
        let local_addr = socket.local_addr()?;
        let socket = Arc::new(socket);

        let (stun_tx, stun_rx) = mpsc::channel(STUN_CHANNEL_CAP);
        let (punch_tx, punch_rx) = mpsc::channel(PUNCH_CHANNEL_CAP);
        let (quic_tx, quic_rx) = mpsc::channel(QUIC_CHANNEL_CAP);
        let closed = Arc::new(AtomicBool::new(false));

        let reader_socket = Arc::clone(&socket);
        let reader_closed = Arc::clone(&closed);
        let reader_task = tokio::spawn(async move {
            let mut buf = vec![0u8; MAX_UDP_PACKET_BYTES];
            loop {
                if reader_closed.load(Ordering::Relaxed) {
                    break;
                }
                match reader_socket.recv_from(&mut buf).await {
                    Ok((len, from)) => {
                        if len == 0 {
                            continue;
                        }
                        let pkt = buf[..len].to_vec();
                        match classify_datagram(&pkt) {
                            DatagramKind::Stun => {
                                let _ = stun_tx.try_send((from, pkt));
                            }
                            DatagramKind::Punch => {
                                let _ = punch_tx.try_send((from, pkt));
                            }
                            DatagramKind::Quic => {
                                let _ = quic_tx.try_send((from, pkt));
                            }
                        }
                    }
                    Err(err) => {
                        // On Windows, ICMP Port Unreachable produces WSAECONNRESET (10054) on UDP
                        // sockets; ignore transient per-packet errors and keep reading.
                        if is_transient_udp_recv_error(&err) {
                            continue;
                        }
                        if reader_closed.load(Ordering::Relaxed) {
                            break;
                        }
                        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                    }
                }
            }
        });

        let demux = Arc::new(Self {
            socket: Arc::clone(&socket),
            local_addr,
            quic_rx: Mutex::new(quic_rx),
            closed: Arc::clone(&closed),
            reader_task: Mutex::new(Some(reader_task)),
        });

        let handle = DemuxHandle {
            socket,
            local_addr,
            stun_rx: Arc::new(AsyncMutex::new(stun_rx)),
            punch_rx: Arc::new(AsyncMutex::new(punch_rx)),
            closed,
        };

        Ok((demux, handle))
    }

    pub fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.reader_task.lock() {
            if let Some(task) = guard.take() {
                task.abort();
            }
        }
    }
}

impl Drop for DemuxUdpSocket {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[derive(Debug)]
struct DemuxUdpPoller {
    socket: Arc<UdpSocket>,
}

impl UdpPoller for DemuxUdpPoller {
    fn poll_writable(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.socket.poll_send_ready(cx)
    }
}

impl AsyncUdpSocket for DemuxUdpSocket {
    fn create_io_poller(self: Arc<Self>) -> Pin<Box<dyn UdpPoller>> {
        Box::pin(DemuxUdpPoller {
            socket: Arc::clone(&self.socket),
        })
    }

    fn try_send(&self, transmit: &Transmit<'_>) -> io::Result<()> {
        match self
            .socket
            .try_send_to(transmit.contents, transmit.destination)
        {
            Ok(_) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn poll_recv(
        &self,
        cx: &mut Context<'_>,
        bufs: &mut [IoSliceMut<'_>],
        meta: &mut [RecvMeta],
    ) -> Poll<io::Result<usize>> {
        if bufs.is_empty() || meta.is_empty() {
            return Poll::Ready(Ok(0));
        }

        let mut rx = match self.quic_rx.lock() {
            Ok(g) => g,
            Err(_) => {
                return Poll::Ready(Err(io::Error::other("demux quic_rx lock poisoned")));
            }
        };

        match rx.poll_recv(cx) {
            Poll::Ready(Some((addr, data))) => {
                let copy_len = data.len().min(bufs[0].len());
                bufs[0][..copy_len].copy_from_slice(&data[..copy_len]);
                meta[0] = RecvMeta {
                    addr,
                    len: copy_len,
                    stride: copy_len,
                    ecn: None,
                    dst_ip: None,
                };
                Poll::Ready(Ok(1))
            }
            Poll::Ready(None) => Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "demux socket closed",
            ))),
            Poll::Pending => Poll::Pending,
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok(self.local_addr)
    }

    fn max_transmit_segments(&self) -> usize {
        1
    }

    fn max_receive_segments(&self) -> usize {
        1
    }

    fn may_fragment(&self) -> bool {
        true
    }
}

fn is_transient_udp_recv_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::Interrupted
            | io::ErrorKind::WouldBlock
    ) || matches!(err.raw_os_error(), Some(10054) | Some(10052) | Some(10040))
}
