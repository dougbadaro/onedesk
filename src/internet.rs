use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr};
use std::str::FromStr;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use iroh::address_lookup::{AddrFilter, DnsAddressLookup, PkarrResolver};
use iroh::endpoint::{Builder, Connection, RecvStream, SendStream, presets};
use iroh::{Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey, Watcher};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::runtime::{Handle, Runtime};
use tokio::time::timeout;

use crate::{
    protocol::VideoProfile,
    session::{self, CODE_LEN, Result},
};

const ALPN: &[u8] = b"onedesk/internet/1";
const INVITE_PREFIX: &str = "onedesk1";
const DIRECT_INVITE_PREFIX: &str = "onedesk2";
const MAX_DIRECT_ADDRESSES: usize = 4;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(25);
const IO_TIMEOUT: Duration = Duration::from_secs(12);
const LATENCY_TAG: &[u8; 6] = b"odlat1";
const LATENCY_DETAILS_TAG: &[u8; 6] = b"odlat2";
const LATENCY_REPORT_TAG: &[u8; 6] = b"odlat3";
const TRACE: &[u8] = b"odtrc1";
pub type FrameTrace = [u64; 17];
#[derive(Default, Clone, Copy)]
pub struct PathSample {
    pub rtt: Duration,
    pub cwnd: u64,
    pub bandwidth: u64,
    pub lost: u64,
    pub sent: u64,
    pub congestion: u64,
    pub family: u64,
}
const FINE: &[u8] = b"odfine1";
const COPY_TILES: &[u8] = b"odcopy1";
mod routes;
const PROFILE_TAG: &[u8; 6] = b"odvid1";
const CAPTURE_TAG: &[u8; 6] = b"odcap1";

// Only relay infrastructure explicitly trusted by this build can appear in invites.
fn relay_mode() -> RelayMode {
    let Some(extra) = option_env!("ONEDESK_RELAY_URL")
        .and_then(|s| s.parse::<RelayUrl>().ok())
        .filter(|url| url.scheme() == "https")
    else {
        return RelayMode::Default;
    };
    let mut urls: Vec<RelayUrl> = RelayMode::Default.relay_map().urls();
    urls.push(extra);
    RelayMode::custom(urls)
}

pub struct Invitation {
    address: EndpointAddr,
    code: [u8; CODE_LEN],
}

impl Invitation {
    pub fn recognizes(input: &str) -> bool {
        matches!(
            input.split_once('|'),
            Some((INVITE_PREFIX | DIRECT_INVITE_PREFIX, _))
        )
    }

    pub fn endpoint_id(&self) -> EndpointId {
        self.address.id
    }
}

impl FromStr for Invitation {
    type Err = io::Error;

    fn from_str(input: &str) -> io::Result<Self> {
        let bad = || {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Convite OneDesk inválido; cole a linha inteira",
            )
        };
        if input.len() > 512 {
            return Err(bad());
        }
        // A console selection or chat message can wrap a single invitation over multiple lines.
        let canonical: String = input
            .chars()
            .filter(|character| !character.is_whitespace())
            .collect();
        let mut fields = canonical.split('|');
        let with_direct = match fields.next() {
            Some(INVITE_PREFIX) => false,
            Some(DIRECT_INVITE_PREFIX) => true,
            _ => return Err(bad()),
        };
        let id = fields.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        let relay: RelayUrl = fields.next().ok_or_else(bad)?.parse().map_err(|_| bad())?;
        if relay_mode().relay_map().get(&relay).is_none() {
            return Err(bad());
        }
        let secret = fields.next().ok_or_else(bad)?;
        if secret.len() != CODE_LEN * 2 || !secret.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let mut address = EndpointAddr::new(id).with_relay_url(relay);
        if with_direct {
            let direct = fields.next().ok_or_else(bad)?;
            for (index, item) in direct.split(',').enumerate() {
                let socket: SocketAddr = item.parse().map_err(|_| bad())?;
                if index >= MAX_DIRECT_ADDRESSES || !is_candidate(socket) {
                    return Err(bad());
                }
                address = address.with_ip_addr(socket);
            }
        }
        if fields.next().is_some() {
            return Err(bad());
        }
        let mut code = [0; CODE_LEN];
        for (index, byte) in code.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&secret[index * 2..index * 2 + 2], 16).map_err(|_| bad())?;
        }
        Ok(Self { address, code })
    }
}

fn is_candidate(addr: SocketAddr) -> bool {
    if addr.port() == 0
        || addr.ip().is_unspecified()
        || addr.ip().is_multicast()
        || addr.ip().is_loopback()
    {
        return false;
    }
    match addr.ip() {
        IpAddr::V4(ip) => !ip.is_broadcast() && !ip.is_link_local(),
        IpAddr::V6(ip) => !ip.is_unicast_link_local(),
    }
}

pub struct Internet {
    endpoint: Endpoint,
    runtime: Runtime,
}

impl Internet {
    pub fn close(&self) {
        self.runtime.block_on(self.endpoint.close());
    }

    pub fn bind(relay_only: bool) -> Result<Self> {
        let mut builder = Endpoint::builder(presets::Minimal).relay_mode(relay_mode());
        if relay_only {
            builder = builder.clear_ip_transports();
        }
        Self::bind_endpoint(builder)
    }

    pub fn bind_saved_host(key: &[u8; 32]) -> Result<Self> {
        Self::bind_endpoint(
            Endpoint::builder(presets::N0)
                .relay_mode(relay_mode())
                .secret_key(SecretKey::from_bytes(key))
                .addr_filter(AddrFilter::relay_only()),
        )
    }

    pub fn bind_viewer() -> Result<Self> {
        Self::bind_endpoint(
            Endpoint::builder(presets::Minimal)
                .relay_mode(relay_mode())
                .address_lookup(DnsAddressLookup::n0_dns())
                .address_lookup(PkarrResolver::n0_dns()),
        )
    }

    fn bind_endpoint(builder: Builder) -> Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let endpoint = runtime.block_on(
            builder
                .path_selector(Arc::new(routes::Interactive))
                .alpns(vec![ALPN.to_vec()])
                .bind(),
        )?;
        Ok(Self { endpoint, runtime })
    }

    pub fn invite(&self, code: &[u8; CODE_LEN]) -> Result<String> {
        self.runtime
            .block_on(async { timeout(CONNECT_TIMEOUT, self.endpoint.online()).await })
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Relay indisponível. Confira a internet e tente novamente.",
                )
            })?;
        let statuses = self.endpoint.home_relay_status().get();
        let relay = statuses
            .iter()
            .find(|status| status.is_connected())
            .map(|status| status.url())
            .ok_or_else(|| io::Error::other("O relay não forneceu um endereço"))?;
        let secret: String = code.iter().map(|byte| format!("{byte:02x}")).collect();
        Ok(format!(
            "{INVITE_PREFIX}|{}|{relay}|{secret}",
            self.endpoint.id()
        ))
    }

    pub fn invite_with_direct(&self, code: &[u8; CODE_LEN]) -> Result<String> {
        let invitation = self.invite(code)?;
        let direct: Vec<_> = self
            .endpoint
            .addr()
            .ip_addrs()
            .copied()
            .filter(|addr| is_candidate(*addr))
            .take(MAX_DIRECT_ADDRESSES)
            .map(|addr| addr.to_string())
            .collect();
        if direct.is_empty() {
            return Ok(invitation);
        }
        Ok(format!(
            "{DIRECT_INVITE_PREFIX}{}|{}",
            &invitation[INVITE_PREFIX.len()..],
            direct.join(",")
        ))
    }

    pub fn serve(
        &self,
        code: &[u8; CODE_LEN],
        mut view: impl FnMut(InternetStream) -> Result<()>,
    ) -> Result<()> {
        loop {
            let stream = self.accept(code)?;
            let close = stream.closer();
            let result = view(stream);
            close();
            result?;
        }
    }

    pub fn accept(&self, code: &[u8; CODE_LEN]) -> Result<InternetStream> {
        loop {
            let incoming = self
                .runtime
                .block_on(self.endpoint.accept())
                .ok_or_else(|| io::Error::other("O transmissor foi encerrado"))?;
            let connection = match self
                .runtime
                .block_on(async { timeout(IO_TIMEOUT, incoming).await })
            {
                Ok(Ok(connection)) => connection,
                _ => continue,
            };
            let streams = self
                .runtime
                .block_on(async { timeout(IO_TIMEOUT, connection.accept_bi()).await });
            let Ok(Ok((send, recv))) = streams else {
                connection.close(0u32.into(), b"timeout");
                continue;
            };
            let mut stream = InternetStream {
                motions: Default::default(),
                send,
                recv,
                connection,
                runtime: self.runtime.handle().clone(),
            };
            if session::authorize_code(&mut stream, code).is_ok() {
                return Ok(stream);
            }
        }
    }

    pub fn connect(&self, invite: &Invitation) -> Result<InternetStream> {
        let connection = self
            .runtime
            .block_on(async {
                timeout(
                    CONNECT_TIMEOUT,
                    self.endpoint.connect(invite.address.clone(), ALPN),
                )
                .await
            })
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "O transmissor não respondeu; confira se o convite ainda está ativo",
                )
            })??;
        self.open_stream(connection, &invite.code)
    }

    pub fn reconnect(&self, invite: &Invitation) -> Result<InternetStream> {
        let connection = self.runtime.block_on(async {
            if let Ok(Ok(connection)) = timeout(Duration::from_secs(5), self.endpoint.connect(invite.address.clone(), ALPN)).await {
                return Ok(connection);
            }
            timeout(CONNECT_TIMEOUT, self.endpoint.connect(EndpointAddr::new(invite.endpoint_id()), ALPN))
                .await
                .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "O computador salvo não está respondendo. Abra o painel de compartilhamento nele e tente novamente."))?
                .map_err(io::Error::other)
        })?;
        self.open_stream(connection, &invite.code)
    }

    fn open_stream(&self, connection: Connection, code: &[u8; CODE_LEN]) -> Result<InternetStream> {
        let (send, recv) = self
            .runtime
            .block_on(async { timeout(IO_TIMEOUT, connection.open_bi()).await })??;
        let mut stream = InternetStream {
            motions: Default::default(),
            send,
            recv,
            connection,
            runtime: self.runtime.handle().clone(),
        };
        session::send_code(&mut stream, code)?;
        Ok(stream)
    }
}

type MotionHandler = Box<dyn Fn([u8; 20]) + Send + Sync>;
#[derive(Clone, Default)]
struct MotionBus(Arc<Mutex<Option<MotionHandler>>>);
pub struct MotionLease(MotionBus);
impl Drop for MotionLease {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().take();
    }
}
pub struct InternetStream {
    motions: MotionBus,
    send: SendStream,
    recv: RecvStream,
    connection: Connection,
    runtime: Handle,
}

impl InternetStream {
    #[cfg(windows)]
    pub fn capture_probe_sender(&self) -> impl Fn(CaptureProbe) + use<> {
        let connection = self.connection.clone();
        move |probe| {
            let mut packet = CAPTURE_TAG.to_vec();
            for value in [
                probe.id,
                probe.sequence,
                probe.host_capture_us,
                probe.backend,
            ] {
                packet.extend_from_slice(&value.to_be_bytes());
            }
            let _ = connection.send_datagram(packet.into());
        }
    }
    #[cfg(windows)]
    pub fn split_video(self) -> (impl Write + Send + 'static, impl Read + Send + 'static) {
        (
            StreamWriter(self.send, self.runtime.clone()),
            StreamReader(self.recv, self.runtime),
        )
    }

    pub fn control_channel(
        &self,
        initiate: bool,
    ) -> impl Fn() -> io::Result<ControlStream> + Send + use<> {
        let connection = self.connection.clone();
        let runtime = self.runtime.clone();
        let motions = self.motions.clone();
        move || {
            let (send, recv) = runtime
                .block_on(async {
                    if initiate {
                        timeout(Duration::from_secs(5), connection.open_bi()).await
                    } else {
                        // An older viewer may never open a control stream.
                        Ok(connection.accept_bi().await)
                    }
                })
                .map_err(io::Error::other)?
                .map_err(io::Error::other)?;
            send.set_priority(1).map_err(io::Error::other)?;
            Ok(ControlStream {
                connection: connection.clone(),
                motions: motions.clone(),
                send,
                recv,
                runtime: runtime.clone(),
            })
        }
    }
    pub fn profile_sender(&self) -> impl Fn(u8) + Send + Sync + use<> {
        let connection = self.connection.clone();
        move |profile| {
            let mut packet = PROFILE_TAG.to_vec();
            // Older senders ignore the extra capability advertisement.
            if profile == 4 {
                #[cfg(windows)]
                {
                    let _ = connection.send_datagram(COPY_TILES.to_vec().into());
                    let _ = connection.send_datagram(FINE.to_vec().into());
                }
                let mut capability = packet.clone();
                capability.push(if cfg!(target_os = "android") { 6 } else { 5 });
                let _ = connection.send_datagram(capability.into());
            }
            packet.push(profile);
            let _ = connection.send_datagram(packet.into());
        }
    }

    pub fn watch_profile(&self) -> VideoPreference {
        let connection = self.connection.clone();
        let preference = VideoPreference::default();
        let output = preference.0.clone();
        let copies = preference.1.clone();
        let tracing = preference.2.clone();
        let motions = self.motions.clone();
        self.runtime.spawn(async move {
            while let Ok(packet) = connection.read_datagram().await {
                if let Some(bytes) = packet.strip_prefix(b"odmov1")
                    && let Ok(data) = bytes.try_into()
                {
                    if let Some(handler) = motions.0.lock().unwrap().as_ref() {
                        handler(data);
                    }
                    continue;
                }
                if packet.as_ref() == TRACE {
                    *tracing.lock().unwrap() = Some(Instant::now());
                    continue;
                }
                if packet.as_ref() == COPY_TILES {
                    copies.fetch_or(1, Ordering::Relaxed);
                } else if packet.as_ref() == FINE {
                    copies.fetch_or(3, Ordering::Relaxed);
                }
                if let Some([profile @ 1..=7]) = packet.strip_prefix(PROFILE_TAG) {
                    let old = output.load(Ordering::Relaxed);
                    if (*profile < 4 || *profile > old) || old < 4 {
                        output.store(*profile, Ordering::Relaxed);
                    }
                }
            }
        });
        preference
    }

    pub fn latency_sender(&self) -> impl Fn(u32, FrameLatency) + use<> {
        let connection = self.connection.clone();
        move |sequence, sample| {
            let micros = |elapsed: Duration| u32::try_from(elapsed.as_micros()).unwrap_or(u32::MAX);
            let mut packet = [0; 14];
            packet[..6].copy_from_slice(LATENCY_TAG);
            packet[6..10].copy_from_slice(&sequence.to_be_bytes());
            packet[10..].copy_from_slice(&micros(sample.median).to_be_bytes());
            // A stale or dropped measurement must never block the video stream.
            let _ = connection.send_datagram(packet.to_vec().into());
            let rtt = connection
                .paths()
                .iter()
                .find(|path| path.is_selected())
                .map_or(u32::MAX, |path| micros(path.rtt()));
            let mut details = LATENCY_DETAILS_TAG.to_vec();
            for value in [
                sequence,
                micros(sample.mean),
                micros(sample.preparation),
                rtt,
            ] {
                details.extend_from_slice(&value.to_be_bytes());
            }
            let _ = connection.send_datagram(details.into());
            let mut report = LATENCY_REPORT_TAG.to_vec();
            for value in [
                sequence,
                micros(sample.mean),
                micros(sample.preparation),
                rtt,
                micros(sample.median),
                micros(sample.p95),
                sample.frames,
            ] {
                report.extend_from_slice(&value.to_be_bytes());
            }
            let _ = connection.send_datagram(report.into());
        }
    }

    pub fn watch_latency(&self) -> Latency {
        let connection = self.connection.clone();
        let latest = Latency::default();
        let output = latest.0.clone();
        let probes = latest.1.clone();
        let traces = latest.2.clone();
        self.runtime.spawn(async move {
            while let Ok(packet) = connection.read_datagram().await {
                if let Some(raw) = packet.strip_prefix(TRACE)
                    && raw.len() == std::mem::size_of::<FrameTrace>()
                {
                    let row = std::array::from_fn(|i| {
                        u64::from_be_bytes(raw[i * 8..i * 8 + 8].try_into().unwrap())
                    });
                    let mut queue = traces.lock().unwrap();
                    if queue.len() >= 128 {
                        queue.pop_front();
                    }
                    queue.push_back(row);
                    continue;
                }
                if let Some(probe) = parse_capture_probe(&packet) {
                    let mut probes = probes.lock().unwrap();
                    if probes.len() >= 128 {
                        probes.pop_front();
                    }
                    probes.push_back(probe);
                    continue;
                }
                let Some((sequence, reading)) = parse_latency(&packet) else {
                    continue;
                };
                let mut latest = output.lock().unwrap();
                if let Some((_, previous, previous_reading)) = *latest {
                    let delta = sequence.wrapping_sub(previous);
                    if delta >= (1 << 31)
                        || (delta == 0 && previous_reading.rank() >= reading.rank())
                    {
                        continue;
                    }
                }
                *latest = Some((Instant::now(), sequence, reading));
            }
        });
        latest
    }

    pub fn is_direct(&self) -> Option<bool> {
        selected_ip_path(&self.connection)
    }

    pub fn path_sample(&self) -> impl Fn() -> Option<PathSample> + use<> {
        let connection = self.connection.clone();
        move || {
            connection
                .paths()
                .iter()
                .find(|p| p.is_selected())
                .map(|p| {
                    let stats = p.stats();
                    let family = match p.remote_addr() {
                        iroh::TransportAddr::Ip(ip) if ip.is_ipv4() => 4,
                        iroh::TransportAddr::Ip(_) => 6,
                        _ => 0,
                    };
                    PathSample {
                        rtt: p.rtt(),
                        cwnd: stats.cwnd,
                        bandwidth: stats.bandwidth_estimate.unwrap_or(0),
                        lost: stats.lost_packets,
                        sent: stats.sent_packets,
                        congestion: stats.congestion_events,
                        family,
                    }
                })
        }
    }
    pub fn trace_sender(&self) -> impl Fn(FrameTrace) + use<> {
        let connection = self.connection.clone();
        move |row| {
            let mut packet = TRACE.to_vec();
            for v in row {
                packet.extend_from_slice(&v.to_be_bytes());
            }
            let _ = connection.send_datagram(packet.into());
        }
    }
    pub fn request_trace(&self) -> impl Fn() + use<> {
        let connection = self.connection.clone();
        move || {
            let _ = connection.send_datagram(TRACE.to_vec().into());
        }
    }
    pub fn path_rtt(&self) -> impl Fn() -> Option<Duration> + use<> {
        let connection = self.connection.clone();
        move || {
            connection
                .paths()
                .iter()
                .find(|p| p.is_selected())
                .map(|p| p.rtt())
        }
    }
    pub fn route_reader(&self) -> impl Fn() -> Option<bool> + use<> {
        let connection = self.connection.clone();
        move || selected_ip_path(&connection)
    }

    pub fn is_relay_only(&self) -> bool {
        let paths = self.connection.paths();
        paths.iter().any(|path| path.is_relay()) && paths.iter().all(|path| !path.is_ip())
    }

    pub fn closer(&self) -> impl FnOnce() + use<> {
        let connection = self.connection.clone();
        move || connection.close(0u32.into(), b"closed")
    }
}

pub struct ControlStream {
    connection: Connection,
    motions: MotionBus,
    send: SendStream,
    recv: RecvStream,
    runtime: Handle,
}

impl ControlStream {
    pub fn motion_sender(&self) -> impl Fn([u8; 20]) -> bool + use<> {
        let c = self.connection.clone();
        move |data| {
            let mut packet = b"odmov1".to_vec();
            packet.extend_from_slice(&data);
            c.send_datagram(packet.into()).is_ok()
        }
    }
    pub fn listen_motion(&self, handler: impl Fn([u8; 20]) + Send + Sync + 'static) -> MotionLease {
        *self.motions.0.lock().unwrap() = Some(Box::new(handler));
        MotionLease(self.motions.clone())
    }
    pub fn clipboard(
        &self,
        initiate: bool,
        grant: [u8; 8],
    ) -> io::Result<(StreamWriter, StreamReader)> {
        let (mut send, mut recv) = self
            .runtime
            .block_on(async {
                timeout(Duration::from_secs(3), async {
                    if initiate {
                        self.connection.open_bi().await
                    } else {
                        self.connection.accept_bi().await
                    }
                })
                .await
            })
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        send.set_priority(-1).map_err(io::Error::other)?;
        if initiate {
            control_write(&self.runtime, &mut send, &grant)?;
        } else {
            let mut token = [0; 8];
            control_read(&self.runtime, &mut recv, &mut token, Duration::from_secs(3))?;
            if token != grant {
                return Err(io::Error::other("Sessão da área de transferência inválida"));
            }
        }
        Ok((
            StreamWriter(send, self.runtime.clone()),
            StreamReader(recv, self.runtime.clone()),
        ))
    }

    pub fn split(self) -> (StreamWriter, StreamReader) {
        (
            StreamWriter(self.send, self.runtime.clone()),
            StreamReader(self.recv, self.runtime),
        )
    }

    pub fn read_packet(&mut self, bytes: &mut [u8], limit: Duration) -> io::Result<()> {
        control_read(&self.runtime, &mut self.recv, bytes, limit)
    }

    pub fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        control_write(&self.runtime, &mut self.send, bytes)
    }
}

pub struct StreamWriter(SendStream, Handle);

impl StreamWriter {
    pub fn write_packet(&mut self, bytes: &[u8]) -> io::Result<()> {
        control_write(&self.1, &mut self.0, bytes)
    }
}

pub struct StreamReader(RecvStream, Handle);

impl StreamReader {
    pub fn read_packet(&mut self, bytes: &mut [u8], limit: Duration) -> io::Result<()> {
        control_read(&self.1, &mut self.0, bytes, limit)
    }
}

#[cfg(windows)]
impl Read for StreamReader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        read_video(&self.1, &mut self.0, buffer)
    }
}

#[cfg(windows)]
impl Write for StreamWriter {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        write_video(&self.1, &mut self.0, buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        flush_video(&self.1, &mut self.0)
    }
}

fn control_read(
    runtime: &Handle,
    recv: &mut RecvStream,
    bytes: &mut [u8],
    limit: Duration,
) -> io::Result<()> {
    runtime
        .block_on(async { timeout(limit, AsyncReadExt::read_exact(recv, bytes)).await })
        .map_err(io::Error::other)??;
    Ok(())
}

fn control_write(runtime: &Handle, send: &mut SendStream, bytes: &[u8]) -> io::Result<()> {
    runtime
        .block_on(async {
            timeout(
                Duration::from_secs(3),
                AsyncWriteExt::write_all(send, bytes),
            )
            .await
        })
        .map_err(io::Error::other)?
}

fn selected_ip_path(connection: &Connection) -> Option<bool> {
    connection
        .paths()
        .iter()
        .find(|path| path.is_selected())
        .map(|path| path.is_ip())
}

#[derive(Default, Clone)]
pub struct VideoPreference(Arc<AtomicU8>, Arc<AtomicU8>, Arc<Mutex<Option<Instant>>>);

impl VideoPreference {
    pub fn tracing(&self) -> bool {
        self.2
            .lock()
            .unwrap()
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3))
    }
    pub fn fine(&self) -> bool {
        self.1.load(Ordering::Relaxed) & 2 != 0
    }
    pub fn copy_tiles(&self) -> bool {
        self.1.load(Ordering::Relaxed) != 0
    }
    pub fn adaptive(&self) -> bool {
        self.0.load(Ordering::Relaxed) >= 5
    }
    pub fn hardware(&self) -> bool {
        self.0.load(Ordering::Relaxed) == 6
    }
    pub fn get(&self) -> VideoProfile {
        match self.0.load(Ordering::Relaxed) {
            1 => VideoProfile::Fast,
            2 => VideoProfile::Balanced,
            3 => VideoProfile::Sharp,
            4..=7 => VideoProfile::Native,
            _ => VideoProfile::Legacy,
        }
    }
}

#[derive(Clone, Copy)]
pub struct FrameLatency {
    pub median: Duration,
    pub mean: Duration,
    pub preparation: Duration,
    pub p95: Duration,
    pub frames: u32,
}

#[derive(Clone, Copy)]
pub struct LatencyReading {
    pub sequence: u32,
    pub millis: u32,
    pub is_mean: bool,
    pub preparation_millis: Option<u32>,
    pub rtt_millis: Option<u32>,
    pub window: Option<LatencyWindow>,
}

impl LatencyReading {
    fn rank(self) -> u8 {
        if self.window.is_some() {
            3
        } else if self.is_mean {
            2
        } else {
            1
        }
    }
}

#[derive(Clone, Copy)]
pub struct LatencyWindow {
    pub median_millis: u32,
    pub p95_millis: u32,
    pub frames: u32,
}

type RecentReading = Option<(Instant, u32, LatencyReading)>;

#[derive(Clone, Copy, Debug)]
pub struct CaptureProbe {
    pub id: u32,
    pub sequence: u32,
    pub host_capture_us: u32,
    pub backend: u32,
}

#[derive(Default)]
pub struct Latency(
    Arc<Mutex<RecentReading>>,
    Arc<Mutex<VecDeque<CaptureProbe>>>,
    Arc<Mutex<VecDeque<FrameTrace>>>,
);

impl Latency {
    pub fn take_traces(&self) -> Vec<FrameTrace> {
        self.2.lock().unwrap().drain(..).collect()
    }
    pub fn take_capture_probes(&self) -> Vec<CaptureProbe> {
        self.1.lock().unwrap().drain(..).collect()
    }
    pub fn millis(&self) -> Option<u32> {
        self.reading().map(|reading| reading.millis)
    }

    pub fn reading(&self) -> Option<LatencyReading> {
        self.0
            .lock()
            .unwrap()
            .filter(|(at, _, _)| at.elapsed() < Duration::from_secs(10))
            .map(|(_, _, reading)| reading)
    }
}

fn parse_capture_probe(packet: &[u8]) -> Option<CaptureProbe> {
    let values: &[u8; 16] = packet.strip_prefix(CAPTURE_TAG)?.try_into().ok()?;
    let [id, sequence, host_capture_us, backend] = [0, 4, 8, 12]
        .map(|offset| u32::from_be_bytes(values[offset..offset + 4].try_into().unwrap()));
    Some(CaptureProbe {
        id,
        sequence,
        host_capture_us,
        backend,
    })
}

fn parse_latency(packet: &[u8]) -> Option<(u32, LatencyReading)> {
    let (tag, payload) = packet.split_at_checked(6)?;
    let ms = |value: &[u8; 4]| u32::from_be_bytes(*value).div_ceil(1000);
    let rtt_ms = |value: &[u8; 4]| (u32::from_be_bytes(*value) != u32::MAX).then(|| ms(value));
    let (sequence, millis, preparation_millis, rtt_millis, window) =
        match (tag, payload.as_chunks::<4>()) {
            (tag, ([sequence, total], [])) if tag == LATENCY_TAG => {
                (sequence, total, None, None, None)
            }
            (tag, ([sequence, total, preparation, rtt], [])) if tag == LATENCY_DETAILS_TAG => {
                (sequence, total, Some(ms(preparation)), rtt_ms(rtt), None)
            }
            (tag, ([sequence, total, preparation, rtt, median, p95, frames], []))
                if tag == LATENCY_REPORT_TAG =>
            {
                (
                    sequence,
                    total,
                    Some(ms(preparation)),
                    rtt_ms(rtt),
                    Some(LatencyWindow {
                        median_millis: ms(median),
                        p95_millis: ms(p95),
                        frames: u32::from_be_bytes(*frames),
                    }),
                )
            }
            _ => return None,
        };
    let sequence = u32::from_be_bytes(*sequence);
    (sequence != 0).then_some((
        sequence,
        LatencyReading {
            sequence,
            millis: ms(millis),
            is_mean: preparation_millis.is_some(),
            preparation_millis,
            rtt_millis,
            window,
        },
    ))
}

impl Read for InternetStream {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        read_video(&self.runtime, &mut self.recv, buffer)
    }
}

impl Write for InternetStream {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        write_video(&self.runtime, &mut self.send, buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        flush_video(&self.runtime, &mut self.send)
    }
}

fn read_video(runtime: &Handle, recv: &mut RecvStream, buffer: &mut [u8]) -> io::Result<usize> {
    runtime.block_on(async {
        timeout(IO_TIMEOUT, AsyncReadExt::read(recv, buffer))
            .await
            .map_err(io::Error::from)?
    })
}

fn write_video(runtime: &Handle, send: &mut SendStream, buffer: &[u8]) -> io::Result<usize> {
    runtime.block_on(async {
        timeout(IO_TIMEOUT, AsyncWriteExt::write(send, buffer))
            .await
            .map_err(io::Error::from)?
    })
}

fn flush_video(runtime: &Handle, send: &mut SendStream) -> io::Result<()> {
    runtime.block_on(async {
        timeout(IO_TIMEOUT, AsyncWriteExt::flush(send))
            .await
            .map_err(io::Error::from)?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol;

    #[test]
    fn direct_invitation_adds_bounded_ip_paths_and_keeps_legacy_support() {
        let id = SecretKey::from_bytes(&[17; 32]).public();
        let relays = RelayMode::Default.relay_map();
        let relays: Vec<_> = relays.urls();
        let relay = relays.first().unwrap();
        let code = "01".repeat(CODE_LEN);
        let legacy = format!("onedesk1|{id}|{relay}|{code}");
        assert!(Invitation::recognizes(&legacy));
        assert_eq!(
            legacy
                .parse::<Invitation>()
                .unwrap()
                .address
                .ip_addrs()
                .count(),
            0
        );

        let prefix = format!("onedesk2|{id}|{relay}|{code}");
        let direct = format!("{prefix}|192.168.1.5:42201,[fd00::2]:42201");
        assert!(Invitation::recognizes(&direct));
        let invitation = direct.parse::<Invitation>().unwrap();
        assert_eq!(invitation.endpoint_id(), id);
        assert_eq!(invitation.address.ip_addrs().count(), 2);
        for invalid in [
            "",
            "127.0.0.1:1",
            "0.0.0.0:7",
            "192.168.1.5:0",
            "224.0.0.1:7",
            "192.168.1.1:1,192.168.1.2:1,192.168.1.3:1,192.168.1.4:1,192.168.1.5:1",
        ] {
            assert!(format!("{prefix}|{invalid}").parse::<Invitation>().is_err());
        }
    }

    #[test]
    fn same_transmitter_accepts_two_consecutive_direct_sessions() {
        let loopback = || {
            Internet::bind_endpoint(
                Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled),
            )
            .unwrap()
        };
        let host = loopback();
        let port = host
            .endpoint
            .bound_sockets()
            .into_iter()
            .find(SocketAddr::is_ipv4)
            .unwrap()
            .port();
        let code = [15; CODE_LEN];
        let invitation = Invitation {
            address: EndpointAddr::new(host.endpoint.id())
                .with_ip_addr(SocketAddr::from(([127, 0, 0, 1], port))),
            code,
        };
        let (acknowledged, acks) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let mut visits = 0;
            let stopped = host.serve(&code, |mut stream| {
                visits += 1;
                if visits == 1 {
                    let profile = stream.watch_profile();
                    let deadline = Instant::now() + Duration::from_secs(3);
                    while (matches!(profile.get(), VideoProfile::Legacy)
                        || (cfg!(windows) && (!profile.copy_tiles() || !profile.fine())))
                        && Instant::now() < deadline
                    {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    assert!(matches!(profile.get(), VideoProfile::Native));
                    #[cfg(windows)]
                    assert!(profile.copy_tiles() && profile.fine());
                    protocol::NativeEncoder::default().write(
                        &mut stream,
                        visits,
                        1,
                        1,
                        vec![10, 20, 30, 255],
                    )?;
                } else {
                    protocol::write_frame(&mut stream, visits, 1, 1, &[10, 20, 30, 255])?;
                }
                if visits == 1 {
                    let mut input = stream.control_channel(false)()?;
                    let mut packet = [0; 4];
                    input.read_packet(&mut packet, Duration::from_secs(3))?;
                    assert_eq!(&packet, b"ping");
                    let (sent, moves) = std::sync::mpsc::channel();
                    let _lease = input.listen_motion(move |p| {
                        let _ = sent.send(p);
                    });
                    input.write_packet(b"pong")?;
                    let (mut tx, mut rx) = input.clipboard(false, [7; 8])?;
                    rx.read_packet(&mut packet, Duration::from_secs(3))?;
                    assert_eq!(&packet, b"text");
                    assert_eq!(moves.recv_timeout(Duration::from_secs(3)).unwrap(), [4; 20]);
                    tx.write_packet(b"read")?;
                    // Keep the stream alive until the peer has consumed the reply.
                    input.read_packet(&mut packet, Duration::from_secs(3))?;
                    assert_eq!(&packet, b"done");
                }
                protocol::read_ack(&mut stream, visits)?;
                stream.latency_sender()(
                    visits,
                    FrameLatency {
                        median: Duration::from_micros(26_200),
                        mean: Duration::from_micros(28_200),
                        preparation: Duration::from_millis(4),
                        p95: Duration::from_millis(34),
                        frames: 5,
                    },
                );
                acknowledged.send(visits)?;
                let disconnect = protocol::read_ack(&mut stream, visits + 1).unwrap_err();
                assert_ne!(disconnect.kind(), io::ErrorKind::TimedOut);
                if visits == 2 {
                    return Err("teste concluído".into());
                }
                Ok(())
            });
            assert_eq!(stopped.unwrap_err().to_string(), "teste concluído");
        });
        for expected in 1..=2 {
            let viewer = loopback();
            let mut stream = viewer.connect(&invitation).unwrap();
            let latency = (expected == 1).then(|| stream.watch_latency());
            if expected == 1 {
                stream.profile_sender()(4);
            }
            let frame = if expected == 1 {
                let received = protocol::read_viewer_frame(
                    &mut stream,
                    &mut protocol::NativeDecoder::default(),
                )
                .unwrap()
                .unwrap();
                assert!(received.native_full);
                assert_eq!(received.frame.pixels, [0x001e140a]);
                received.frame
            } else {
                protocol::wait_for_first_frame(&mut stream).unwrap()
            };
            assert_eq!(frame.sequence, expected);
            assert_eq!(stream.is_direct(), Some(true));
            let _control = if expected == 1 {
                let mut input = stream.control_channel(true)().unwrap();
                input.write_packet(b"ping").unwrap();
                let mut packet = [0; 4];
                input
                    .read_packet(&mut packet, Duration::from_secs(3))
                    .unwrap();
                assert_eq!(&packet, b"pong");
                let (mut tx, mut rx) = input.clipboard(true, [7; 8]).unwrap();
                assert!(input.motion_sender()([4; 20]));
                tx.write_packet(b"text").unwrap();
                rx.read_packet(&mut packet, Duration::from_secs(3)).unwrap();
                assert_eq!(&packet, b"read");
                input.write_packet(b"done").unwrap();
                Some(input)
            } else {
                None
            };
            protocol::write_ack(&mut stream, expected).unwrap();
            assert_eq!(acks.recv_timeout(Duration::from_secs(3)).unwrap(), expected);
            if let Some(latency) = latency {
                let deadline = Instant::now() + Duration::from_secs(3);
                while !latency.reading().is_some_and(|reading| reading.is_mean)
                    && Instant::now() < deadline
                {
                    std::thread::sleep(Duration::from_millis(10));
                }
                let reading = latency.reading().unwrap();
                assert!(reading.is_mean);
                assert_eq!(reading.millis, 29);
                assert_eq!(reading.preparation_millis, Some(4));
            }
            stream.closer()();
            viewer.close();
        }
        server.join().unwrap();
    }

    #[test]
    #[ignore = "usa a descoberta e o relay público do Iroh, com imagem sintética"]
    fn saved_invitation_reconnects_after_host_restart() {
        let mut seed = [0; 32];
        let mut code = [0; CODE_LEN];
        getrandom::fill(&mut seed).unwrap();
        getrandom::fill(&mut code).unwrap();
        let first = Internet::bind_saved_host(&seed).unwrap();
        let saved: Invitation = first.invite(&code).unwrap().parse().unwrap();
        first.runtime.block_on(first.endpoint.close());
        drop(first);

        let reopened = Internet::bind_saved_host(&seed).unwrap();
        let renewed: Invitation = reopened.invite(&code).unwrap().parse().unwrap();
        assert_eq!(saved.endpoint_id(), renewed.endpoint_id());
        let sender = std::thread::spawn(move || {
            let mut stream = reopened.accept(&code).unwrap();
            protocol::write_frame(&mut stream, 1, 1, 1, &[10, 20, 30, 255]).unwrap();
            protocol::read_ack(&mut stream, 1).unwrap();
        });
        let receiver = Internet::bind_viewer().unwrap();
        let mut stream = receiver.reconnect(&saved).unwrap();
        let frame = protocol::wait_for_first_frame(&mut stream).unwrap();
        assert_eq!(frame.pixels, [0x001e140a]);
        protocol::write_ack(&mut stream, frame.sequence).unwrap();
        sender.join().unwrap();
    }
}
