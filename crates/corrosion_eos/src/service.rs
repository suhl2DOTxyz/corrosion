//! The EOS service thread. The SDK is not thread-safe, so one thread owns it:
//! it initialises the platform, logs in with a device ID, then forwards
//! datagrams between local UDP sockets and EOS P2P until the process exits.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{CString, c_void};
use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::Credentials;
use crate::ffi::{self, Api, ProductUserId};
use crate::frag::{MAX_P2P_PACKET, Reassembler, Splitter};

/// P2P socket name shared by host and joiners.
const SOCKET_NAME: &str = "CORROSION";
const CHANNEL: u8 = 0;
/// Hosted peers that send nothing for this long are dropped.
const PEER_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_PEERS: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginState {
    /// EOS has not been started in this process.
    Off,
    LoggingIn,
    /// Logged in; `code` is this player's join code (Product User ID).
    Ready { code: String },
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionState {
    Idle,
    Hosting { peers: usize },
    Joining { host: String, receiving: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    pub login: LoginState,
    pub session: SessionState,
}

enum Command {
    Host { game: SocketAddr },
    Join { code: String, reply: Sender<Result<SocketAddr, String>> },
    Stop,
}

struct Service {
    tx: Mutex<Sender<Command>>,
}

static SERVICE: OnceLock<Service> = OnceLock::new();
static STATUS: Mutex<Status> = Mutex::new(Status { login: LoginState::Off, session: SessionState::Idle });

fn set_login(l: LoginState) {
    if let Ok(mut s) = STATUS.lock() {
        s.login = l;
    }
}

fn set_session(x: SessionState) {
    if let Ok(mut s) = STATUS.lock() {
        s.session = x;
    }
}

pub fn status() -> Status {
    STATUS.lock().map(|s| s.clone()).unwrap_or(Status { login: LoginState::Off, session: SessionState::Idle })
}

pub fn start(creds: Credentials, display_name: &str, cache: PathBuf) -> Result<(), String> {
    if SERVICE.get().is_some() {
        return Ok(());
    }
    let api = Api::load()?;
    let (tx, rx) = mpsc::channel();
    let name = display_name.to_string();
    set_login(LoginState::LoggingIn);
    std::thread::Builder::new()
        .name("eos".into())
        .spawn(move || {
            if let Err(e) = run(api, &creds, &name, &cache, rx) {
                log::warn!("EOS: {e}");
                set_login(LoginState::Failed(e));
            }
        })
        .map_err(|e| e.to_string())?;
    let _ = SERVICE.set(Service { tx: Mutex::new(tx) });
    Ok(())
}

fn send(cmd: Command) -> Result<(), String> {
    let service = SERVICE.get().ok_or("EOS is not running")?;
    service.tx.lock().map_err(|_| "EOS service poisoned")?.send(cmd).map_err(|_| "EOS service stopped".to_string())
}

pub fn command_host(game: SocketAddr) -> Result<(), String> {
    send(Command::Host { game })
}

pub fn command_join(code: String) -> Result<SocketAddr, String> {
    let (reply, rx) = mpsc::channel();
    send(Command::Join { code, reply })?;
    rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "EOS did not answer".to_string())?
}

pub fn command_stop() {
    let _ = send(Command::Stop);
}

// ---- callbacks (run inside EOS_Platform_Tick on the service thread) ----

/// Heap slot a one-shot callback writes into. Leaked if the callback never
/// fires, so a late callback can never touch freed memory.
struct Slot<T: Copy>(Cell<Option<T>>);

type LoginOutcome = (ffi::EResult, ProductUserId, ffi::ContinuanceToken);

extern "C" fn on_device_id(info: *const ffi::ConnectCreateDeviceIdCallbackInfo) {
    // SAFETY: the SDK passes a valid pointer for the duration of the call, and
    // ClientData is the `Slot` we allocated for this request.
    unsafe {
        let info = &*info;
        (*(info.ClientData as *const Slot<ffi::EResult>)).0.set(Some(info.ResultCode));
    }
}

extern "C" fn on_login(info: *const ffi::ConnectLoginCallbackInfo) {
    // SAFETY: as above.
    unsafe {
        let info = &*info;
        (*(info.ClientData as *const Slot<LoginOutcome>)).0.set(Some((info.ResultCode, info.LocalUserId, info.ContinuanceToken)));
    }
}

extern "C" fn on_create_user(info: *const ffi::ConnectCreateUserCallbackInfo) {
    // SAFETY: as above.
    unsafe {
        let info = &*info;
        (*(info.ClientData as *const Slot<(ffi::EResult, ProductUserId)>)).0.set(Some((info.ResultCode, info.LocalUserId)));
    }
}

extern "C" fn on_connection_request(info: *const ffi::OnIncomingConnectionRequestInfo) {
    // SAFETY: ClientData is the leaked `RefCell` owned by the service thread,
    // which is the only thread that ticks the platform.
    unsafe {
        let info = &*info;
        if let Ok(mut q) = (*(info.ClientData as *const RefCell<Vec<ProductUserId>>)).try_borrow_mut() {
            q.push(info.RemoteUserId);
        }
    }
}

extern "C" fn on_connection_closed(info: *const ffi::OnRemoteConnectionClosedInfo) {
    // SAFETY: as above.
    unsafe {
        let info = &*info;
        if let Ok(mut q) = (*(info.ClientData as *const RefCell<Vec<(ProductUserId, i32)>>)).try_borrow_mut() {
            q.push((info.RemoteUserId, info.Reason));
        }
    }
}

extern "C" fn on_auth_expiring(info: *const ffi::AuthExpirationCallbackInfo) {
    // SAFETY: ClientData is the leaked flag owned by the service thread.
    unsafe { (*((*info).ClientData as *const Cell<bool>)).set(true) };
}

extern "C" fn on_log(msg: *const ffi::LogMessage) {
    // SAFETY: the SDK passes valid NUL-terminated strings for the call's duration.
    let (cat, text, level) = unsafe {
        let m = &*msg;
        let s = |p: *const std::ffi::c_char| if p.is_null() { String::new() } else { std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned() };
        (s(m.Category), s(m.Message), m.Level)
    };
    match level {
        l if l <= ffi::LOG_ERROR => log::error!("EOS {cat}: {text}"),
        l if l <= ffi::LOG_WARNING => log::warn!("EOS {cat}: {text}"),
        _ => log::info!("EOS {cat}: {text}"),
    }
}

// ---- the service ----

struct Platform {
    api: &'static Api,
    handle: ffi::HPlatform,
}

impl Platform {
    fn tick(&self) {
        // SAFETY: `handle` is a live platform created on this thread.
        unsafe { (self.api.Platform_Tick)(self.handle) }
    }

    /// Ticks until the callback fills `slot` or `timeout` passes.
    fn wait<T: Copy>(&self, slot: *const Slot<T>, timeout: Duration) -> Option<T> {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            self.tick();
            // SAFETY: the slot is a live leaked/boxed allocation (see `Slot`).
            if let Some(v) = unsafe { (*slot).0.get() } {
                // SAFETY: completed, so the SDK will not use the pointer again.
                drop(unsafe { Box::from_raw(slot as *mut Slot<T>) });
                return Some(v);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // Leak the slot: the SDK may still call back later.
        None
    }
}

fn cstring(s: &str) -> Result<CString, String> {
    CString::new(s).map_err(|_| "credential contains a NUL byte".to_string())
}

fn login(p: &Platform, connect: ffi::HConnect, display_name: &str) -> Result<ProductUserId, String> {
    let api = p.api;
    // A device ID is an anonymous credential stored on this machine; it may already exist.
    let model = cstring("PC Linux")?;
    let opts = ffi::ConnectCreateDeviceIdOptions { ApiVersion: ffi::CONNECT_CREATEDEVICEID_API_LATEST, DeviceModel: model.as_ptr() };
    let slot = Box::into_raw(Box::new(Slot::<ffi::EResult>(Cell::new(None))));
    // SAFETY: valid options and a callback with the matching signature; slot outlives the call.
    unsafe { (api.Connect_CreateDeviceId)(connect, &opts, slot as *mut c_void, on_device_id) };
    match p.wait(slot, Duration::from_secs(20)) {
        Some(ffi::SUCCESS) | Some(ffi::DUPLICATE_NOT_ALLOWED) => {}
        Some(r) => return Err(format!("creating a device ID failed: {}", api.result_name(r))),
        None => return Err("creating a device ID timed out (no internet connection?)".into()),
    }

    let name = cstring(&display_name.chars().take(32).collect::<String>())?;
    let credentials = ffi::ConnectCredentials {
        ApiVersion: ffi::CONNECT_CREDENTIALS_API_LATEST,
        Token: std::ptr::null(),
        Type: ffi::ECT_DEVICEID_ACCESS_TOKEN,
    };
    let info = ffi::ConnectUserLoginInfo { ApiVersion: ffi::CONNECT_USERLOGININFO_API_LATEST, DisplayName: name.as_ptr(), NsaIdToken: std::ptr::null() };
    let opts = ffi::ConnectLoginOptions { ApiVersion: ffi::CONNECT_LOGIN_API_LATEST, Credentials: &credentials, UserLoginInfo: &info };
    let slot = Box::into_raw(Box::new(Slot::<LoginOutcome>(Cell::new(None))));
    // SAFETY: as above.
    unsafe { (api.Connect_Login)(connect, &opts, slot as *mut c_void, on_login) };
    let (result, user, continuance) = p.wait(slot, Duration::from_secs(20)).ok_or("logging in to EOS timed out")?;
    if result == ffi::SUCCESS {
        return Ok(user);
    }
    if result != ffi::INVALID_USER {
        return Err(format!("EOS login failed: {}", api.result_name(result)));
    }
    // First run on this machine: create the product user for the device ID.
    let opts = ffi::ConnectCreateUserOptions { ApiVersion: ffi::CONNECT_CREATEUSER_API_LATEST, ContinuanceToken: continuance };
    let slot = Box::into_raw(Box::new(Slot::<(ffi::EResult, ProductUserId)>(Cell::new(None))));
    // SAFETY: as above.
    unsafe { (api.Connect_CreateUser)(connect, &opts, slot as *mut c_void, on_create_user) };
    match p.wait(slot, Duration::from_secs(20)) {
        Some((ffi::SUCCESS, user)) => Ok(user),
        Some((r, _)) => Err(format!("creating the EOS user failed: {}", api.result_name(r))),
        None => Err("creating the EOS user timed out".into()),
    }
}

struct HostPeer {
    id: ProductUserId,
    socket: UdpSocket,
    split: Splitter,
    reasm: Reassembler,
    last: Instant,
}

struct Join {
    host: ProductUserId,
    host_code: String,
    socket: UdpSocket,
    client: Option<SocketAddr>,
    split: Splitter,
    reasm: Reassembler,
    receiving: bool,
}

enum Mode {
    Idle,
    Host { game: SocketAddr, peers: HashMap<String, HostPeer> },
    Join(Join),
}

struct P2p {
    api: &'static Api,
    handle: ffi::HP2P,
    local: ProductUserId,
    socket: ffi::SocketId,
}

impl P2p {
    fn send(&self, to: ProductUserId, data: &[u8]) {
        let opts = ffi::SendPacketOptions {
            ApiVersion: ffi::P2P_SENDPACKET_API_LATEST,
            LocalUserId: self.local,
            RemoteUserId: to,
            SocketId: &self.socket,
            Channel: CHANNEL,
            DataLengthBytes: data.len() as u32,
            Data: data.as_ptr() as *const c_void,
            bAllowDelayedDelivery: 1,
            Reliability: ffi::PR_UNRELIABLE_UNORDERED,
            bDisableAutoAcceptConnection: 0,
        };
        // SAFETY: `data` and `socket` outlive the call; the SDK copies the packet.
        let r = unsafe { (self.api.P2P_SendPacket)(self.handle, &opts) };
        if r != ffi::SUCCESS {
            log::debug!("EOS send failed: {}", self.api.result_name(r));
        }
    }

    /// Next received packet: (sender, bytes written into `buf`).
    fn receive(&self, buf: &mut [u8]) -> Option<(ProductUserId, usize)> {
        let opts = ffi::GetNextReceivedPacketSizeOptions {
            ApiVersion: ffi::P2P_GETNEXTRECEIVEDPACKETSIZE_API_LATEST,
            LocalUserId: self.local,
            RequestedChannel: std::ptr::null(),
        };
        let mut size = 0u32;
        // SAFETY: valid handle and options.
        if unsafe { (self.api.P2P_GetNextReceivedPacketSize)(self.handle, &opts, &mut size) } != ffi::SUCCESS {
            return None;
        }
        let opts = ffi::ReceivePacketOptions {
            ApiVersion: ffi::P2P_RECEIVEPACKET_API_LATEST,
            LocalUserId: self.local,
            MaxDataSizeBytes: buf.len() as u32,
            RequestedChannel: std::ptr::null(),
        };
        let mut peer: ProductUserId = std::ptr::null_mut();
        let mut socket = ffi::SocketId::new("");
        let mut channel = 0u8;
        let mut written = 0u32;
        // SAFETY: all out-pointers are valid; `buf` holds MaxDataSizeBytes bytes.
        let r = unsafe {
            (self.api.P2P_ReceivePacket)(self.handle, &opts, &mut peer, &mut socket, &mut channel, buf.as_mut_ptr() as *mut c_void, &mut written)
        };
        (r == ffi::SUCCESS && !peer.is_null()).then_some((peer, written as usize))
    }

    fn accept(&self, remote: ProductUserId) {
        let opts = ffi::AcceptConnectionOptions {
            ApiVersion: ffi::P2P_ACCEPTCONNECTION_API_LATEST,
            LocalUserId: self.local,
            RemoteUserId: remote,
            SocketId: &self.socket,
        };
        // SAFETY: valid handle and options.
        let r = unsafe { (self.api.P2P_AcceptConnection)(self.handle, &opts) };
        if r != ffi::SUCCESS {
            log::warn!("EOS: could not accept a connection: {}", self.api.result_name(r));
        }
    }

    fn close(&self, remote: ProductUserId) {
        let opts = ffi::CloseConnectionOptions {
            ApiVersion: ffi::P2P_CLOSECONNECTION_API_LATEST,
            LocalUserId: self.local,
            RemoteUserId: remote,
            SocketId: &self.socket,
        };
        // SAFETY: valid handle and options.
        unsafe { (self.api.P2P_CloseConnection)(self.handle, &opts) };
    }
}

fn local_udp() -> Result<UdpSocket, String> {
    let s = UdpSocket::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    s.set_nonblocking(true).map_err(|e| e.to_string())?;
    Ok(s)
}

fn run(api: &'static Api, creds: &Credentials, display_name: &str, cache: &std::path::Path, rx: Receiver<Command>) -> Result<(), String> {
    let product = cstring("CORROSION")?;
    let version = cstring(env!("CARGO_PKG_VERSION"))?;
    let init = ffi::InitializeOptions {
        ApiVersion: ffi::INITIALIZE_API_LATEST,
        AllocateMemoryFunction: std::ptr::null_mut(),
        ReallocateMemoryFunction: std::ptr::null_mut(),
        ReleaseMemoryFunction: std::ptr::null_mut(),
        ProductName: product.as_ptr(),
        ProductVersion: version.as_ptr(),
        Reserved: std::ptr::null_mut(),
        SystemInitializeOptions: std::ptr::null_mut(),
        OverrideThreadAffinity: std::ptr::null_mut(),
    };
    // SAFETY: valid options; called once per process (guarded by SERVICE).
    let r = unsafe { (api.Initialize)(&init) };
    if r != ffi::SUCCESS {
        return Err(format!("EOS_Initialize failed: {}", api.result_name(r)));
    }
    // Logging can only be configured once the SDK is initialised.
    // SAFETY: plain FFI calls with valid arguments.
    unsafe {
        (api.Logging_SetCallback)(on_log);
        // CORROSION_EOS_VERBOSE=1 shows the SDK's detailed log (for diagnosing setup problems).
        let level = if std::env::var_os("CORROSION_EOS_VERBOSE").is_some() { ffi::LOG_VERBOSE } else { ffi::LOG_WARNING };
        (api.Logging_SetLogLevel)(ffi::LC_ALL_CATEGORIES, level);
    }
    let _ = std::fs::create_dir_all(cache);
    let (product_id, sandbox, deployment) = (cstring(&creds.product_id)?, cstring(&creds.sandbox_id)?, cstring(&creds.deployment_id)?);
    let (client_id, client_secret) = (cstring(&creds.client_id)?, cstring(&creds.client_secret)?);
    let cache_c = cstring(&cache.to_string_lossy())?;
    let opts = ffi::PlatformOptions {
        ApiVersion: ffi::PLATFORM_OPTIONS_API_LATEST,
        Reserved: std::ptr::null_mut(),
        ProductId: product_id.as_ptr(),
        SandboxId: sandbox.as_ptr(),
        ClientCredentials: ffi::ClientCredentials { ClientId: client_id.as_ptr(), ClientSecret: client_secret.as_ptr() },
        bIsServer: 0,
        EncryptionKey: std::ptr::null(),
        OverrideCountryCode: std::ptr::null(),
        OverrideLocaleCode: std::ptr::null(),
        DeploymentId: deployment.as_ptr(),
        Flags: ffi::PF_DISABLE_OVERLAY | ffi::PF_DISABLE_SOCIAL_OVERLAY,
        CacheDirectory: cache_c.as_ptr(),
        TickBudgetInMilliseconds: 0,
        RTCOptions: std::ptr::null(),
        IntegratedPlatformOptionsContainerHandle: std::ptr::null_mut(),
        SystemSpecificOptions: std::ptr::null(),
        TaskNetworkTimeoutSeconds: std::ptr::null_mut(),
    };
    // SAFETY: all strings live until after the call; the SDK copies them.
    let handle = unsafe { (api.Platform_Create)(&opts) };
    if handle.is_null() {
        return Err("EOS platform could not be created; check the product, sandbox and deployment IDs".into());
    }
    let platform = Platform { api, handle };
    // SAFETY: valid platform handle.
    let (connect, p2p_handle) = unsafe { ((api.Platform_GetConnectInterface)(handle), (api.Platform_GetP2PInterface)(handle)) };
    let relay = ffi::SetRelayControlOptions { ApiVersion: ffi::P2P_SETRELAYCONTROL_API_LATEST, RelayControl: ffi::RC_ALLOW_RELAYS };
    // SAFETY: valid handle and options.
    unsafe { (api.P2P_SetRelayControl)(p2p_handle, &relay) };

    let local = login(&platform, connect, display_name)?;
    // Device logins expire; EOS warns shortly before, and logging in again
    // refreshes the token (same device, same Product User ID).
    let expiring: &'static Cell<bool> = Box::leak(Box::new(Cell::new(false)));
    let exp_opts = ffi::AddNotifyAuthExpirationOptions { ApiVersion: ffi::CONNECT_ADDNOTIFYAUTHEXPIRATION_API_LATEST };
    // SAFETY: the flag is leaked ('static) and only touched on this thread.
    unsafe { (api.Connect_AddNotifyAuthExpiration)(connect, &exp_opts, expiring as *const _ as *mut c_void, on_auth_expiring) };
    let code = api.user_id_string(local).ok_or("could not read the EOS user ID")?;
    log::info!("EOS ready; join code {}", crate::pretty_join_code(&code));
    set_login(LoginState::Ready { code });

    let mut p2p = P2p { api, handle: p2p_handle, local, socket: ffi::SocketId::new(SOCKET_NAME) };
    let requests: &'static RefCell<Vec<ProductUserId>> = Box::leak(Box::new(RefCell::new(Vec::new())));
    let closed: &'static RefCell<Vec<(ProductUserId, i32)>> = Box::leak(Box::new(RefCell::new(Vec::new())));
    let req_opts = ffi::AddNotifyPeerConnectionRequestOptions {
        ApiVersion: ffi::P2P_ADDNOTIFYPEERCONNECTIONREQUEST_API_LATEST,
        LocalUserId: local,
        SocketId: &p2p.socket,
    };
    let closed_opts = ffi::AddNotifyPeerConnectionClosedOptions {
        ApiVersion: ffi::P2P_ADDNOTIFYPEERCONNECTIONCLOSED_API_LATEST,
        LocalUserId: local,
        SocketId: &p2p.socket,
    };
    // SAFETY: the queues are leaked ('static) and only touched on this thread.
    unsafe {
        (api.P2P_AddNotifyPeerConnectionRequest)(p2p_handle, &req_opts, requests as *const _ as *mut c_void, on_connection_request);
        (api.P2P_AddNotifyPeerConnectionClosed)(p2p_handle, &closed_opts, closed as *const _ as *mut c_void, on_connection_closed);
    }

    let mut mode = Mode::Idle;
    let mut buf = vec![0u8; MAX_P2P_PACKET];
    let mut udp_buf = vec![0u8; 2048];
    loop {
        platform.tick();
        if expiring.replace(false) {
            log::info!("EOS: refreshing login");
            match login(&platform, connect, display_name) {
                Ok(user) => p2p.local = user,
                Err(e) => log::warn!("EOS: could not refresh the login: {e}"),
            }
        }
        // Commands from the game.
        loop {
            match rx.try_recv() {
                Ok(Command::Host { game }) => {
                    stop(&p2p, &mut mode);
                    log::info!("EOS: sharing the game server at {game}");
                    mode = Mode::Host { game, peers: HashMap::new() };
                    set_session(SessionState::Hosting { peers: 0 });
                }
                Ok(Command::Join { code, reply }) => {
                    stop(&p2p, &mut mode);
                    let result = (|| {
                        let host = api.user_id_from_string(&code).ok_or("invalid join code")?;
                        let socket = local_udp()?;
                        let addr = socket.local_addr().map_err(|e| e.to_string())?;
                        mode = Mode::Join(Join {
                            host,
                            host_code: code.clone(),
                            socket,
                            client: None,
                            split: Splitter::default(),
                            reasm: Reassembler::default(),
                            receiving: false,
                        });
                        set_session(SessionState::Joining { host: code.clone(), receiving: false });
                        log::info!("EOS: joining {} via {addr}", crate::pretty_join_code(&code));
                        Ok(addr)
                    })();
                    let _ = reply.send(result);
                }
                Ok(Command::Stop) => {
                    stop(&p2p, &mut mode);
                    set_session(SessionState::Idle);
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    stop(&p2p, &mut mode);
                    // SAFETY: valid handle; nothing uses it afterwards.
                    unsafe {
                        (api.Platform_Release)(handle);
                        (api.Shutdown)();
                    }
                    return Ok(());
                }
            }
        }
        // Incoming connection requests: hosts accept everyone (netcode decides
        // who may play); joiners only accept their host.
        for remote in requests.borrow_mut().drain(..) {
            let ok = match &mode {
                Mode::Host { peers, .. } => peers.len() < MAX_PEERS,
                Mode::Join(j) => api.user_id_string(remote).as_deref() == Some(j.host_code.as_str()),
                Mode::Idle => false,
            };
            if ok {
                p2p.accept(remote);
            }
        }
        for (remote, reason) in closed.borrow_mut().drain(..) {
            if let (Mode::Host { peers, .. }, Some(code)) = (&mut mode, api.user_id_string(remote))
                && peers.remove(&code).is_some()
            {
                log::info!("EOS: peer {} left (reason {reason})", crate::pretty_join_code(&code));
            }
        }
        let mut busy = false;
        // P2P -> UDP.
        while let Some((from, len)) = p2p.receive(&mut buf) {
            busy = true;
            let packet = &buf[..len];
            match &mut mode {
                Mode::Host { game, peers } => {
                    let Some(code) = api.user_id_string(from) else { continue };
                    if !peers.contains_key(&code) {
                        if peers.len() >= MAX_PEERS {
                            continue;
                        }
                        let Ok(socket) = local_udp() else { continue };
                        if socket.connect(*game).is_err() {
                            continue;
                        }
                        log::info!("EOS: peer {} connected", crate::pretty_join_code(&code));
                        peers.insert(code.clone(), HostPeer { id: from, socket, split: Splitter::default(), reasm: Reassembler::default(), last: Instant::now() });
                    }
                    if let Some(peer) = peers.get_mut(&code) {
                        peer.last = Instant::now();
                        if let Some(d) = peer.reasm.push(packet) {
                            let _ = peer.socket.send(&d);
                        }
                    }
                }
                Mode::Join(j) => {
                    if api.user_id_string(from).as_deref() != Some(j.host_code.as_str()) {
                        continue;
                    }
                    if let Some(d) = j.reasm.push(packet)
                        && let Some(client) = j.client
                    {
                        let _ = j.socket.send_to(&d, client);
                        if !j.receiving {
                            j.receiving = true;
                            set_session(SessionState::Joining { host: j.host_code.clone(), receiving: true });
                        }
                    }
                }
                Mode::Idle => {}
            }
        }
        // UDP -> P2P.
        match &mut mode {
            Mode::Host { peers, .. } => {
                for peer in peers.values_mut() {
                    while let Ok(n) = peer.socket.recv(&mut udp_buf) {
                        busy = true;
                        for p in peer.split.split(&udp_buf[..n]) {
                            p2p.send(peer.id, &p);
                        }
                    }
                }
                let before = peers.len();
                peers.retain(|_, p| p.last.elapsed() < PEER_TIMEOUT);
                if peers.len() != before || matches!(status().session, SessionState::Hosting { peers: n } if n != peers.len()) {
                    set_session(SessionState::Hosting { peers: peers.len() });
                }
            }
            Mode::Join(j) => {
                while let Ok((n, from)) = j.socket.recv_from(&mut udp_buf) {
                    busy = true;
                    j.client = Some(from);
                    for p in j.split.split(&udp_buf[..n]) {
                        p2p.send(j.host, &p);
                    }
                }
            }
            Mode::Idle => {}
        }
        std::thread::sleep(Duration::from_millis(if busy { 1 } else { 4 }));
    }
}

fn stop(p2p: &P2p, mode: &mut Mode) {
    match std::mem::replace(mode, Mode::Idle) {
        Mode::Host { peers, .. } => {
            for peer in peers.values() {
                p2p.close(peer.id);
            }
        }
        Mode::Join(j) => p2p.close(j.host),
        Mode::Idle => {}
    }
}
