// SPDX-License-Identifier: Zlib
// SPDX-FileCopyrightText: Copyright (C) 2008 bushing

//! Network of the Wii. The I/O processor runs the connection and the sockets.

use alloc::boxed::Box;
use alloc::vec;
use alloc::vec::Vec;
use core::net::{Ipv4Addr, SocketAddrV4};
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use core::time::Duration;

use bitflags::bitflags;
use ogc_core::net::{ADDRESS_SIZE, decode_address, encode_address, find_gateway};
use ogc_hw::interrupt::IrqCell;

pub use ogc_core::net::{Error, Host};

use crate::ipc::{self, Device, Fd, Mode};
use crate::thread;

/// Answer of a network call.
pub type Result<T> = core::result::Result<T, Error>;

/// Commands of the services.
#[allow(dead_code)]
mod command {
    pub const NWC24_STARTUP: u32 = 0x06;
    pub const NWC24_CLEANUP: u32 = 0x07;
    pub const NCD_SET_CONFIG_3: u32 = 0x03;
    pub const NCD_SET_CONFIG_4: u32 = 0x04;
    pub const NCD_GET_LINK_STATUS: u32 = 0x07;
    pub const NCD_GET_MAC_ADDRESS: u32 = 0x08;

    pub const ACCEPT: u32 = 0x01;
    pub const BIND: u32 = 0x02;
    pub const CLOSE: u32 = 0x03;
    pub const CONNECT: u32 = 0x04;
    pub const FCNTL: u32 = 0x05;
    pub const GET_PEER_NAME: u32 = 0x06;
    pub const GET_SOCKET_NAME: u32 = 0x07;
    pub const SET_OPTION: u32 = 0x09;
    pub const LISTEN: u32 = 0x0a;
    pub const POLL: u32 = 0x0b;
    pub const RECEIVE_FROM: u32 = 0x0c;
    pub const SEND_TO: u32 = 0x0d;
    pub const SHUT_DOWN: u32 = 0x0e;
    pub const SOCKET: u32 = 0x0f;
    pub const GET_HOST_ID: u32 = 0x10;
    pub const GET_HOST_BY_NAME: u32 = 0x11;
    pub const GET_INTERFACE_OPTION: u32 = 0x1c;
    pub const STARTUP: u32 = 0x1f;
}

/// Options of the network interface.
mod interface {
    pub const LEVEL: u32 = 0xfffe;
    pub const IP_CONFIG: u32 = 0x4003;
    pub const ROUTING_SIZE: u32 = 0x4005;
    pub const ROUTING: u32 = 0x4006;
}

/// Bytes that one request carries.
const MAX_BLOCK: usize = 0x8000;

/// Pause between two attempts.
const RETRY: Duration = Duration::from_millis(100);

struct State {
    device: Option<Device>,
    is_starting: bool,
    last: Result<()>,
}

static STATE: IrqCell<State> = IrqCell::new(State {
    device: None,
    is_starting: false,
    last: Err(Error::NetworkDown),
});
static ABORT: AtomicBool = AtomicBool::new(false);

impl From<ipc::Error> for Error {
    fn from(error: ipc::Error) -> Error {
        Error::from_code(error.0)
    }
}

fn ioctl(fd: Fd, command: u32, input: &[u8], output: &mut [u8]) -> Result<u32> {
    // SAFETY: the services only use the buffers, no command takes an address.
    #[allow(unsafe_code)]
    let result = unsafe { fd.ioctl(command, input, output) };
    Ok(result?)
}

fn ioctlv(fd: Fd, command: u32, inputs: &[&[u8]], outputs: &mut [&mut [u8]]) -> Result<u32> {
    // SAFETY: the services only use the buffers, no command takes an address.
    #[allow(unsafe_code)]
    let result = unsafe { fd.ioctlv(command, inputs, outputs) };
    Ok(result?)
}

fn device() -> Result<Fd> {
    STATE
        .with(|s| s.device.as_ref().filter(|d| !d.is_stale()).map(Device::fd))
        .ok_or(Error::NotInitialized)
}

/// Big endian words of a request.
fn words<const N: usize, const BYTES: usize>(words: [u32; N]) -> [u8; BYTES] {
    let mut bytes = [0; BYTES];
    for (chunk, word) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(words) {
        *chunk = word.to_be_bytes();
    }
    bytes
}

fn send(command: u32, input: &[u8]) -> Result<u32> {
    ioctl(device()?, command, input, &mut [])
}

/// Connects to the network with the settings of the console, and waits until it
/// has an address.
#[doc(alias = "net_init")]
pub fn init() -> Result<()> {
    if !begin()? {
        return Ok(());
    }
    finish(start())
}

/// Same as [`init`] on a thread of its own, which calls `done` at the end.
#[doc(alias = "net_init_async")]
#[doc(alias = "netcallback")]
pub fn init_async(done: impl FnOnce(Result<()>) + Send + 'static) -> Result<()> {
    if !begin()? {
        return Ok(());
    }
    let done: Box<dyn FnOnce(Result<()>) + Send> = Box::new(done);
    drop(thread::spawn(move || done(finish(start()))));
    Ok(())
}

/// Reserves the start. Returns `false` when the network runs already.
fn begin() -> Result<bool> {
    if device().is_ok() {
        return Ok(false);
    }
    STATE.with(|s| {
        if s.is_starting {
            return Err(Error::Busy);
        }
        s.is_starting = true;
        s.last = Err(Error::Busy);
        Ok(true)
    })?;
    ABORT.store(false, Relaxed);
    Ok(true)
}

fn finish(result: Result<Device>) -> Result<()> {
    let (last, device) = match result {
        Ok(device) => (Ok(()), Some(device)),
        Err(error) => (Err(error), None),
    };
    let old = STATE.with(|s| {
        s.is_starting = false;
        s.last = last;
        core::mem::replace(&mut s.device, device)
    });
    drop(old);
    last
}

fn pause() -> Result<()> {
    thread::sleep(RETRY);
    if ABORT.load(Relaxed) {
        return Err(Error::Canceled);
    }
    Ok(())
}

#[doc(alias = "net_init_chain")]
fn start() -> Result<Device> {
    // The service appears some time after the system program started.
    let manage = loop {
        match ipc::open("/dev/net/ncd/manage", Mode::None) {
            Err(ipc::Error::NOT_FOUND) => pause()?,
            result => break result?,
        }
    };
    ioctlv(
        manage.fd(),
        command::NCD_GET_LINK_STATUS,
        &[],
        &mut [&mut [0; 32]],
    )?;
    drop(manage);

    let device = ipc::open("/dev/net/ip/top", Mode::None)?;
    let request = ipc::open("/dev/net/kd/request", Mode::None)?;
    let mut retries = 32;
    loop {
        let mut out = [0; 32];
        ioctl(request.fd(), command::NWC24_STARTUP, &[], &mut out)?;
        match i32::from_be_bytes([out[0], out[1], out[2], out[3]]) {
            // The service is busy.
            -29 if retries > 1 => retries -= 1,
            // The service runs already.
            -15 => break,
            code if code < 0 => return Err(Error::from_code(code)),
            _ => break,
        }
        pause()?;
    }
    drop(request);

    for _ in 0..=100 {
        ioctl(device.fd(), command::STARTUP, &[], &mut [])?;
        if host_id(device.fd()).is_some() {
            return Ok(device);
        }
        pause()?;
    }
    Err(Error::TimedOut)
}

/// Result of the last start. It is [`Error::Busy`] during one.
#[doc(alias = "net_get_status")]
pub fn status() -> Result<()> {
    STATE.with(|s| s.last)
}

/// Ends the connection, or a start that is under way.
#[doc(alias = "net_deinit")]
pub fn deinit() {
    ABORT.store(true, Relaxed);
    while STATE.with(|s| s.is_starting) {
        thread::sleep(Duration::from_millis(1));
    }
    let device = STATE.with(|s| {
        s.last = Err(Error::NetworkDown);
        s.device.take()
    });
    drop(device);
}

/// Stops the service that downloads messages, which other titles cannot do.
#[doc(alias = "net_wc24cleanup")]
pub fn stop_wiiconnect24() {
    if let Ok(request) = ipc::open("/dev/net/kd/request", Mode::None) {
        // The title starts anyway.
        let _ = ioctl(request.fd(), command::NWC24_CLEANUP, &[], &mut [0; 32]);
    }
}

/// The service returns the address as its result, which can look like an error.
fn host_id(fd: Fd) -> Option<Ipv4Addr> {
    // SAFETY: the command has no buffers.
    #[allow(unsafe_code)]
    let id = match unsafe { fd.ioctl(command::GET_HOST_ID, &[], &mut []) } {
        Ok(id) => id,
        Err(error) => error.0 as u32,
    };
    (id != 0).then(|| Ipv4Addr::from(id))
}

/// Address of the console.
#[doc(alias = "net_gethostip")]
pub fn host_ip() -> Option<Ipv4Addr> {
    let fd = device().ok()?;
    (0..5).find_map(|_| {
        host_id(fd).or_else(|| {
            thread::sleep(RETRY);
            None
        })
    })
}

/// Hardware address of the network adapter.
#[doc(alias = "net_get_mac_address")]
pub fn mac_address() -> Result<[u8; 6]> {
    let manage = ipc::open("/dev/net/ncd/manage", Mode::None)?;
    let (mut status, mut address) = ([0; 32], [0; 6]);
    ioctlv(
        manage.fd(),
        command::NCD_GET_MAC_ADDRESS,
        &[],
        &mut [&mut status, &mut address],
    )?;
    match i32::from_be_bytes([status[0], status[1], status[2], status[3]]) {
        code if code < 0 => Err(Error::from_code(code)),
        _ => Ok(address),
    }
}

/// Addresses of the network interface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InterfaceConfig {
    pub ip: Ipv4Addr,
    pub netmask: Ipv4Addr,
    pub broadcast: Ipv4Addr,
    pub gateway: Option<Ipv4Addr>,
}

fn interface_option(fd: Fd, option: u32, out: &mut [u8]) -> Result<()> {
    let mut len = (out.len() as u32).to_be_bytes();
    let input: [u8; 8] = words([interface::LEVEL, option]);
    ioctlv(
        fd,
        command::GET_INTERFACE_OPTION,
        &[&input],
        &mut [out, &mut len],
    )
    .map(drop)
}

/// Connects if that is necessary, and returns the addresses.
#[doc(alias = "if_config")]
#[doc(alias = "if_configex")]
pub fn configure() -> Result<InterfaceConfig> {
    let mut result = init();
    for _ in 1..32 {
        if !matches!(result, Err(Error::WouldBlock | Error::TimedOut)) {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        result = init();
    }
    result?;
    let fd = device()?;
    let mut config = [0; 12];
    interface_option(fd, interface::IP_CONFIG, &mut config)?;
    let address =
        |at: usize| Ipv4Addr::new(config[at], config[at + 1], config[at + 2], config[at + 3]);
    let mut size = [0; 4];
    interface_option(fd, interface::ROUTING_SIZE, &mut size)?;
    let mut routes = vec![0; u32::from_be_bytes(size) as usize * 24];
    interface_option(fd, interface::ROUTING, &mut routes)?;
    Ok(InterfaceConfig {
        ip: address(0),
        netmask: address(4),
        broadcast: address(8),
        gateway: find_gateway(&routes),
    })
}

/// Looks up a name.
#[doc(alias = "net_gethostbyname")]
pub fn resolve(name: &str) -> Result<Host> {
    let mut input = Vec::from(name);
    input.push(0);
    let mut answer = vec![0; Host::SIZE];
    ioctl(device()?, command::GET_HOST_BY_NAME, &input, &mut answer)?;
    Host::parse(&answer).ok_or(Error::BadMessage)
}

/// Kind of socket.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum SocketType {
    /// TCP connection.
    #[doc(alias = "SOCK_STREAM")]
    Stream = 1,
    /// UDP packets.
    #[doc(alias = "SOCK_DGRAM")]
    Datagram = 2,
    #[doc(alias = "SOCK_RAW")]
    Raw = 3,
}

/// Direction of a connection that ends.
#[doc(alias = "Shutdown")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum Direction {
    Read = 0,
    Write = 1,
    Both = 2,
}

/// Levels and names of socket options, for [`Socket::set_option`].
pub mod option {
    #[doc(alias = "SOL_SOCKET")]
    pub const LEVEL_SOCKET: u32 = 0xffff;
    #[doc(alias = "IPPROTO_IP")]
    pub const LEVEL_IP: u32 = 0;
    #[doc(alias = "IPPROTO_TCP")]
    pub const LEVEL_TCP: u32 = 6;

    #[doc(alias = "SO_DEBUG")]
    pub const DEBUG: u32 = 0x0001;
    #[doc(alias = "SO_ACCEPTCONN")]
    pub const ACCEPTS_CONNECTIONS: u32 = 0x0002;
    #[doc(alias = "SO_REUSEADDR")]
    pub const REUSE_ADDRESS: u32 = 0x0004;
    #[doc(alias = "SO_KEEPALIVE")]
    pub const KEEP_ALIVE: u32 = 0x0008;
    #[doc(alias = "SO_DONTROUTE")]
    pub const DONT_ROUTE: u32 = 0x0010;
    #[doc(alias = "SO_BROADCAST")]
    pub const BROADCAST: u32 = 0x0020;
    #[doc(alias = "SO_USELOOPBACK")]
    pub const USE_LOOPBACK: u32 = 0x0040;
    #[doc(alias = "SO_LINGER")]
    pub const LINGER: u32 = 0x0080;
    #[doc(alias = "SO_DONTLINGER")]
    pub const DONT_LINGER: u32 = !LINGER;
    #[doc(alias = "SO_OOBINLINE")]
    pub const OUT_OF_BAND_INLINE: u32 = 0x0100;
    #[doc(alias = "SO_REUSEPORT")]
    pub const REUSE_PORT: u32 = 0x0200;
    #[doc(alias = "SO_SNDBUF")]
    pub const SEND_BUFFER: u32 = 0x1001;
    #[doc(alias = "SO_RCVBUF")]
    pub const RECEIVE_BUFFER: u32 = 0x1002;
    #[doc(alias = "SO_SNDLOWAT")]
    pub const SEND_LOW_WATER: u32 = 0x1003;
    #[doc(alias = "SO_RCVLOWAT")]
    pub const RECEIVE_LOW_WATER: u32 = 0x1004;
    #[doc(alias = "SO_SNDTIMEO")]
    pub const SEND_TIMEOUT: u32 = 0x1005;
    #[doc(alias = "SO_RCVTIMEO")]
    pub const RECEIVE_TIMEOUT: u32 = 0x1006;
    #[doc(alias = "SO_ERROR")]
    pub const ERROR: u32 = 0x1007;
    #[doc(alias = "SO_TYPE")]
    pub const TYPE: u32 = 0x1008;

    #[doc(alias = "TCP_NODELAY")]
    pub const TCP_NO_DELAY: u32 = 0x01;
    #[doc(alias = "TCP_KEEPALIVE")]
    pub const TCP_KEEP_ALIVE: u32 = 0x02;
}

/// Values for the type of service of a packet.
pub mod type_of_service {
    #[doc(alias = "IPTOS_TOS_MASK")]
    #[doc(alias = "IPTOS_TOS")]
    pub const MASK: u8 = 0x1e;
    #[doc(alias = "IPTOS_LOWDELAY")]
    pub const LOW_DELAY: u8 = 0x10;
    #[doc(alias = "IPTOS_THROUGHPUT")]
    pub const THROUGHPUT: u8 = 0x08;
    #[doc(alias = "IPTOS_RELIABILITY")]
    pub const RELIABILITY: u8 = 0x04;
    #[doc(alias = "IPTOS_LOWCOST")]
    #[doc(alias = "IPTOS_MINCOST")]
    pub const LOW_COST: u8 = 0x02;
    #[doc(alias = "IPTOS_PREC_MASK")]
    #[doc(alias = "IPTOS_PREC")]
    pub const PRECEDENCE_MASK: u8 = 0xe0;
    #[doc(alias = "IPTOS_PREC_NETCONTROL")]
    pub const NET_CONTROL: u8 = 0xe0;
    #[doc(alias = "IPTOS_PREC_INTERNETCONTROL")]
    pub const INTERNET_CONTROL: u8 = 0xc0;
    #[doc(alias = "IPTOS_PREC_CRITIC_ECP")]
    pub const CRITICAL: u8 = 0xa0;
    #[doc(alias = "IPTOS_PREC_FLASHOVERRIDE")]
    pub const FLASH_OVERRIDE: u8 = 0x80;
    #[doc(alias = "IPTOS_PREC_FLASH")]
    pub const FLASH: u8 = 0x60;
    #[doc(alias = "IPTOS_PREC_IMMEDIATE")]
    pub const IMMEDIATE: u8 = 0x40;
    #[doc(alias = "IPTOS_PREC_PRIORITY")]
    pub const PRIORITY: u8 = 0x20;
    #[doc(alias = "IPTOS_PREC_ROUTINE")]
    pub const ROUTINE: u8 = 0x00;
}

bitflags! {
    /// What can happen on a socket.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Events: u32 {
        const READ_NORMAL = 0x01;
        const READ_BAND = 0x02;
        const PRIORITY = 0x04;
        const WRITE_NORMAL = 0x08;
        const WRITE_BAND = 0x10;
        const ERROR = 0x20;
        const HANG_UP = 0x40;
        const INVALID = 0x80;
        /// Data or a connection is there.
        const READ = Self::READ_NORMAL.bits() | Self::READ_BAND.bits();
        /// Data can be sent.
        const WRITE = Self::WRITE_NORMAL.bits();
    }
}

/// Socket to watch with [`poll`].
#[doc(alias = "pollsd")]
#[derive(Clone, Copy, Debug)]
pub struct PollItem<'a> {
    pub socket: &'a Socket,
    /// Events to wait for.
    pub events: Events,
    /// Events that happened.
    pub happened: Events,
}

/// Waits until something happens on a socket, and returns on how many it did.
/// Without a timeout it can wait forever.
#[doc(alias = "net_poll")]
#[doc(alias = "net_select")]
pub fn poll(items: &mut [PollItem<'_>], timeout: Option<Duration>) -> Result<u32> {
    if items.is_empty() {
        return Err(Error::InvalidArgument);
    }
    let timeout = timeout.map_or(-1, |t| i32::try_from(t.as_millis()).unwrap_or(i32::MAX));
    let mut list = Vec::with_capacity(items.len() * 12);
    for item in items.iter() {
        list.extend(item.socket.0.to_be_bytes());
        list.extend(item.events.bits().to_be_bytes());
        list.extend([0; 4]);
    }
    let input: [u8; 8] = words([0, timeout as u32]);
    let count = ioctl(device()?, command::POLL, &input, &mut list)?;
    for (item, bytes) in items.iter_mut().zip(list.as_chunks::<12>().0) {
        let happened = u32::from_be_bytes([bytes[8], bytes[9], bytes[10], bytes[11]]);
        item.happened = Events::from_bits_retain(happened);
    }
    Ok(count)
}

/// Flags of a single send or receive call.
#[doc(alias = "MSG_DONTWAIT")]
pub const DONT_WAIT: u32 = 0x40;
/// Flag of a socket whose calls do not wait.
const NON_BLOCKING: u32 = 0x04;

/// Network socket. It closes when it is dropped.
#[derive(Debug)]
pub struct Socket(u32);

impl Socket {
    /// Creates a socket. Protocol 0 is the usual one for the type.
    #[doc(alias = "net_socket")]
    pub fn new(kind: SocketType, protocol: u32) -> Result<Socket> {
        const INTERNET: u32 = 2;
        let input: [u8; 12] = words([INTERNET, kind as u32, protocol]);
        let socket = Socket(send(command::SOCKET, &input)?);
        // The connection works with the smaller default as well.
        let window = 0x8000_u32.to_be_bytes();
        let _ = socket.set_option(option::LEVEL_SOCKET, option::RECEIVE_BUFFER, &window);
        Ok(socket)
    }

    /// Socket, a flag for the address, and the address.
    fn with_address(&self, address: SocketAddrV4) -> [u8; 36] {
        let mut input: [u8; 36] = words([self.0, 1]);
        input[8..8 + ADDRESS_SIZE].copy_from_slice(&encode_address(address));
        input
    }

    /// Chooses the local address.
    #[doc(alias = "net_bind")]
    pub fn bind(&self, address: SocketAddrV4) -> Result<()> {
        send(command::BIND, &self.with_address(address)).map(drop)
    }

    /// Waits for connections, of which `backlog` can queue up.
    #[doc(alias = "net_listen")]
    pub fn listen(&self, backlog: u32) -> Result<()> {
        send(command::LISTEN, &words::<2, 8>([self.0, backlog])).map(drop)
    }

    /// Accepts the next connection.
    #[doc(alias = "net_accept")]
    pub fn accept(&self) -> Result<(Socket, SocketAddrV4)> {
        let mut address = encode_address(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        let socket = ioctl(
            device()?,
            command::ACCEPT,
            &self.0.to_be_bytes(),
            &mut address,
        )?;
        Ok((Socket(socket), decode_address(&address)))
    }

    /// Connects to another host.
    #[doc(alias = "net_connect")]
    pub fn connect(&self, address: SocketAddrV4) -> Result<()> {
        send(command::CONNECT, &self.with_address(address)).map(drop)
    }

    /// Sends all bytes, and returns their number.
    #[doc(alias = "net_send")]
    #[doc(alias = "net_write")]
    pub fn send(&self, data: &[u8], flags: u32) -> Result<usize> {
        self.send_blocks(data, flags, None)
    }

    /// Sends bytes to an address.
    #[doc(alias = "net_sendto")]
    pub fn send_to(&self, data: &[u8], flags: u32, to: SocketAddrV4) -> Result<usize> {
        self.send_blocks(data, flags, Some(to))
    }

    fn send_blocks(&self, data: &[u8], flags: u32, to: Option<SocketAddrV4>) -> Result<usize> {
        let mut input: [u8; 40] = words([self.0, flags, u32::from(to.is_some())]);
        if let Some(to) = to {
            input[12..12 + ADDRESS_SIZE].copy_from_slice(&encode_address(to));
        }
        let fd = device()?;
        let mut sent = 0;
        while sent < data.len() {
            let block = &data[sent..data.len().min(sent + MAX_BLOCK)];
            match ioctlv(fd, command::SEND_TO, &[block, &input], &mut [])? {
                0 => return Ok(0),
                count => sent += count as usize,
            }
        }
        Ok(sent)
    }

    /// Receives bytes, and returns their number. Zero means that the connection
    /// has ended.
    #[doc(alias = "net_recv")]
    #[doc(alias = "net_read")]
    pub fn recv(&self, data: &mut [u8], flags: u32) -> Result<usize> {
        self.recv_blocks(data, flags, &mut [])
    }

    /// Receives bytes with the address of the sender.
    #[doc(alias = "net_recvfrom")]
    pub fn recv_from(&self, data: &mut [u8], flags: u32) -> Result<(usize, SocketAddrV4)> {
        let mut address = encode_address(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        let count = self.recv_blocks(data, flags, &mut address)?;
        Ok((count, decode_address(&address)))
    }

    fn recv_blocks(&self, data: &mut [u8], flags: u32, from: &mut [u8]) -> Result<usize> {
        if data.is_empty() {
            return Err(Error::InvalidArgument);
        }
        let input: [u8; 8] = words([self.0, flags]);
        let fd = device()?;
        let mut received = 0;
        for block in data.chunks_mut(MAX_BLOCK) {
            let size = block.len();
            let count = match ioctlv(fd, command::RECEIVE_FROM, &[&input], &mut [block, from]) {
                Ok(count) => count as usize,
                // The next call reports the error.
                Err(_) if received > 0 => break,
                Err(error) => return Err(error),
            };
            if count > size {
                return Err(Error::Overflow);
            }
            received += count;
            if count < size {
                break;
            }
        }
        Ok(received)
    }

    /// Ends one or both directions of the connection.
    #[doc(alias = "net_shutdown")]
    pub fn shutdown(&self, direction: Direction) -> Result<()> {
        send(
            command::SHUT_DOWN,
            &words::<2, 8>([self.0, direction as u32]),
        )
        .map(drop)
    }

    /// Sets an [`option`], whose value has at most 20 bytes.
    #[doc(alias = "net_setsockopt")]
    pub fn set_option(&self, level: u32, name: u32, value: &[u8]) -> Result<()> {
        let mut input: [u8; 36] = words([self.0, level, name, value.len() as u32]);
        input[16..]
            .get_mut(..value.len())
            .ok_or(Error::InvalidArgument)?
            .copy_from_slice(value);
        send(command::SET_OPTION, &input).map(drop)
    }

    /// Local address.
    #[doc(alias = "net_getsockname")]
    pub fn local_address(&self) -> Result<SocketAddrV4> {
        self.address(command::GET_SOCKET_NAME)
    }

    /// Address of the other end.
    pub fn peer_address(&self) -> Result<SocketAddrV4> {
        self.address(command::GET_PEER_NAME)
    }

    fn address(&self, command: u32) -> Result<SocketAddrV4> {
        let mut address = encode_address(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0));
        ioctl(device()?, command, &self.0.to_be_bytes(), &mut address)?;
        Ok(decode_address(&address))
    }

    /// Decides whether calls return [`Error::WouldBlock`] instead of waiting.
    #[doc(alias = "net_fcntl")]
    #[doc(alias = "net_ioctl")]
    #[doc(alias = "O_NONBLOCK")]
    pub fn set_nonblocking(&self, nonblocking: bool) -> Result<()> {
        const GET_FLAGS: u32 = 3;
        const SET_FLAGS: u32 = 4;
        let flags = send(command::FCNTL, &words::<3, 12>([self.0, GET_FLAGS, 0]))?;
        let flags = flags & !NON_BLOCKING | if nonblocking { NON_BLOCKING } else { 0 };
        send(command::FCNTL, &words::<3, 12>([self.0, SET_FLAGS, flags])).map(drop)
    }

    /// Closes the socket and reports errors, unlike a drop.
    #[doc(alias = "net_close")]
    pub fn close(self) -> Result<()> {
        let result = send(command::CLOSE, &self.0.to_be_bytes()).map(drop);
        core::mem::forget(self);
        result
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        let _ = send(command::CLOSE, &self.0.to_be_bytes());
    }
}
