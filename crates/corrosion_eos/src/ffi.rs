//! Minimal FFI to the EOS C SDK (v1.20 headers), loaded at runtime.
//!
//! Only the calls CORROSION needs are declared: platform lifetime, device-ID
//! login through the Connect interface, and P2P packets. Struct layouts and
//! API versions are transcribed from `eos_init.h`, `eos_types.h`,
//! `eos_connect_types.h` and `eos_p2p_types.h`. All enums are 32-bit.
#![allow(non_snake_case, non_camel_case_types, dead_code)]

use std::ffi::{c_char, c_void};
use std::path::{Path, PathBuf};

pub type EResult = i32;
pub type Bool = i32;
pub type HPlatform = *mut c_void;
pub type HConnect = *mut c_void;
pub type HP2P = *mut c_void;
pub type ProductUserId = *mut c_void;
pub type ContinuanceToken = *mut c_void;
pub type NotificationId = u64;

pub const SUCCESS: EResult = 0;
pub const INVALID_USER: EResult = 3;
pub const DUPLICATE_NOT_ALLOWED: EResult = 24;

pub const INITIALIZE_API_LATEST: i32 = 5;
pub const PLATFORM_OPTIONS_API_LATEST: i32 = 15;
pub const CONNECT_CREDENTIALS_API_LATEST: i32 = 1;
pub const CONNECT_USERLOGININFO_API_LATEST: i32 = 2;
pub const CONNECT_LOGIN_API_LATEST: i32 = 2;
pub const CONNECT_CREATEUSER_API_LATEST: i32 = 1;
pub const CONNECT_CREATEDEVICEID_API_LATEST: i32 = 1;
pub const CONNECT_ADDNOTIFYAUTHEXPIRATION_API_LATEST: i32 = 1;
pub const P2P_SOCKETID_API_LATEST: i32 = 1;
pub const P2P_SENDPACKET_API_LATEST: i32 = 3;
pub const P2P_GETNEXTRECEIVEDPACKETSIZE_API_LATEST: i32 = 2;
pub const P2P_RECEIVEPACKET_API_LATEST: i32 = 2;
pub const P2P_ADDNOTIFYPEERCONNECTIONREQUEST_API_LATEST: i32 = 1;
pub const P2P_ADDNOTIFYPEERCONNECTIONCLOSED_API_LATEST: i32 = 1;
pub const P2P_ACCEPTCONNECTION_API_LATEST: i32 = 1;
pub const P2P_CLOSECONNECTION_API_LATEST: i32 = 1;
pub const P2P_SETRELAYCONTROL_API_LATEST: i32 = 1;

pub const PF_DISABLE_OVERLAY: u64 = 0x2;
pub const PF_DISABLE_SOCIAL_OVERLAY: u64 = 0x4;
pub const ECT_DEVICEID_ACCESS_TOKEN: i32 = 10;
pub const PR_UNRELIABLE_UNORDERED: i32 = 0;
pub const RC_ALLOW_RELAYS: i32 = 1;
pub const LC_ALL_CATEGORIES: i32 = 0x7fff_ffff;
pub const LOG_ERROR: i32 = 200;
pub const LOG_WARNING: i32 = 300;
pub const LOG_INFO: i32 = 400;
pub const LOG_VERBOSE: i32 = 500;
pub const SOCKETNAME_SIZE: usize = 33;
pub const PRODUCTUSERID_MAX_LENGTH: usize = 32;

#[repr(C)]
pub struct InitializeOptions {
    pub ApiVersion: i32,
    pub AllocateMemoryFunction: *mut c_void,
    pub ReallocateMemoryFunction: *mut c_void,
    pub ReleaseMemoryFunction: *mut c_void,
    pub ProductName: *const c_char,
    pub ProductVersion: *const c_char,
    pub Reserved: *mut c_void,
    pub SystemInitializeOptions: *mut c_void,
    pub OverrideThreadAffinity: *mut c_void,
}

#[repr(C)]
pub struct ClientCredentials {
    pub ClientId: *const c_char,
    pub ClientSecret: *const c_char,
}

#[repr(C)]
pub struct PlatformOptions {
    pub ApiVersion: i32,
    pub Reserved: *mut c_void,
    pub ProductId: *const c_char,
    pub SandboxId: *const c_char,
    pub ClientCredentials: ClientCredentials,
    pub bIsServer: Bool,
    pub EncryptionKey: *const c_char,
    pub OverrideCountryCode: *const c_char,
    pub OverrideLocaleCode: *const c_char,
    pub DeploymentId: *const c_char,
    pub Flags: u64,
    pub CacheDirectory: *const c_char,
    pub TickBudgetInMilliseconds: u32,
    pub RTCOptions: *const c_void,
    pub IntegratedPlatformOptionsContainerHandle: *mut c_void,
    pub SystemSpecificOptions: *const c_void,
    pub TaskNetworkTimeoutSeconds: *mut f64,
}

#[repr(C)]
pub struct ConnectCredentials {
    pub ApiVersion: i32,
    pub Token: *const c_char,
    pub Type: i32,
}

#[repr(C)]
pub struct ConnectUserLoginInfo {
    pub ApiVersion: i32,
    pub DisplayName: *const c_char,
    pub NsaIdToken: *const c_char,
}

#[repr(C)]
pub struct ConnectLoginOptions {
    pub ApiVersion: i32,
    pub Credentials: *const ConnectCredentials,
    pub UserLoginInfo: *const ConnectUserLoginInfo,
}

#[repr(C)]
pub struct ConnectLoginCallbackInfo {
    pub ResultCode: EResult,
    pub ClientData: *mut c_void,
    pub LocalUserId: ProductUserId,
    pub ContinuanceToken: ContinuanceToken,
}

#[repr(C)]
pub struct ConnectCreateUserOptions {
    pub ApiVersion: i32,
    pub ContinuanceToken: ContinuanceToken,
}

#[repr(C)]
pub struct ConnectCreateUserCallbackInfo {
    pub ResultCode: EResult,
    pub ClientData: *mut c_void,
    pub LocalUserId: ProductUserId,
}

#[repr(C)]
pub struct ConnectCreateDeviceIdOptions {
    pub ApiVersion: i32,
    pub DeviceModel: *const c_char,
}

#[repr(C)]
pub struct ConnectCreateDeviceIdCallbackInfo {
    pub ResultCode: EResult,
    pub ClientData: *mut c_void,
}

#[repr(C)]
pub struct AddNotifyAuthExpirationOptions {
    pub ApiVersion: i32,
}

#[repr(C)]
pub struct AuthExpirationCallbackInfo {
    pub ClientData: *mut c_void,
    pub LocalUserId: ProductUserId,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SocketId {
    pub ApiVersion: i32,
    pub SocketName: [c_char; SOCKETNAME_SIZE],
}

impl SocketId {
    pub fn new(name: &str) -> Self {
        let mut s = SocketId { ApiVersion: P2P_SOCKETID_API_LATEST, SocketName: [0; SOCKETNAME_SIZE] };
        for (d, b) in s.SocketName.iter_mut().zip(name.bytes().take(SOCKETNAME_SIZE - 1)) {
            *d = b as c_char;
        }
        s
    }
}

#[repr(C)]
pub struct SendPacketOptions {
    pub ApiVersion: i32,
    pub LocalUserId: ProductUserId,
    pub RemoteUserId: ProductUserId,
    pub SocketId: *const SocketId,
    pub Channel: u8,
    pub DataLengthBytes: u32,
    pub Data: *const c_void,
    pub bAllowDelayedDelivery: Bool,
    pub Reliability: i32,
    pub bDisableAutoAcceptConnection: Bool,
}

#[repr(C)]
pub struct GetNextReceivedPacketSizeOptions {
    pub ApiVersion: i32,
    pub LocalUserId: ProductUserId,
    pub RequestedChannel: *const u8,
}

#[repr(C)]
pub struct ReceivePacketOptions {
    pub ApiVersion: i32,
    pub LocalUserId: ProductUserId,
    pub MaxDataSizeBytes: u32,
    pub RequestedChannel: *const u8,
}

#[repr(C)]
pub struct AddNotifyPeerConnectionRequestOptions {
    pub ApiVersion: i32,
    pub LocalUserId: ProductUserId,
    pub SocketId: *const SocketId,
}

#[repr(C)]
pub struct OnIncomingConnectionRequestInfo {
    pub ClientData: *mut c_void,
    pub LocalUserId: ProductUserId,
    pub RemoteUserId: ProductUserId,
    pub SocketId: *const SocketId,
}

#[repr(C)]
pub struct AddNotifyPeerConnectionClosedOptions {
    pub ApiVersion: i32,
    pub LocalUserId: ProductUserId,
    pub SocketId: *const SocketId,
}

#[repr(C)]
pub struct OnRemoteConnectionClosedInfo {
    pub ClientData: *mut c_void,
    pub LocalUserId: ProductUserId,
    pub RemoteUserId: ProductUserId,
    pub SocketId: *const SocketId,
    pub Reason: i32,
}

#[repr(C)]
pub struct AcceptConnectionOptions {
    pub ApiVersion: i32,
    pub LocalUserId: ProductUserId,
    pub RemoteUserId: ProductUserId,
    pub SocketId: *const SocketId,
}

#[repr(C)]
pub struct CloseConnectionOptions {
    pub ApiVersion: i32,
    pub LocalUserId: ProductUserId,
    pub RemoteUserId: ProductUserId,
    pub SocketId: *const SocketId,
}

#[repr(C)]
pub struct SetRelayControlOptions {
    pub ApiVersion: i32,
    pub RelayControl: i32,
}

#[repr(C)]
pub struct LogMessage {
    pub Category: *const c_char,
    pub Message: *const c_char,
    pub Level: i32,
}

pub type LoginCallback = extern "C" fn(*const ConnectLoginCallbackInfo);
pub type CreateUserCallback = extern "C" fn(*const ConnectCreateUserCallbackInfo);
pub type CreateDeviceIdCallback = extern "C" fn(*const ConnectCreateDeviceIdCallbackInfo);
pub type ConnectionRequestCallback = extern "C" fn(*const OnIncomingConnectionRequestInfo);
pub type ConnectionClosedCallback = extern "C" fn(*const OnRemoteConnectionClosedInfo);
pub type LogCallback = extern "C" fn(*const LogMessage);
pub type AuthExpirationCallback = extern "C" fn(*const AuthExpirationCallbackInfo);

/// Function table resolved from the shared library.
pub struct Api {
    pub Initialize: unsafe extern "C" fn(*const InitializeOptions) -> EResult,
    pub Shutdown: unsafe extern "C" fn() -> EResult,
    pub Platform_Create: unsafe extern "C" fn(*const PlatformOptions) -> HPlatform,
    pub Platform_Tick: unsafe extern "C" fn(HPlatform),
    pub Platform_Release: unsafe extern "C" fn(HPlatform),
    pub Platform_GetConnectInterface: unsafe extern "C" fn(HPlatform) -> HConnect,
    pub Platform_GetP2PInterface: unsafe extern "C" fn(HPlatform) -> HP2P,
    pub Connect_CreateDeviceId: unsafe extern "C" fn(HConnect, *const ConnectCreateDeviceIdOptions, *mut c_void, CreateDeviceIdCallback),
    pub Connect_Login: unsafe extern "C" fn(HConnect, *const ConnectLoginOptions, *mut c_void, LoginCallback),
    pub Connect_CreateUser: unsafe extern "C" fn(HConnect, *const ConnectCreateUserOptions, *mut c_void, CreateUserCallback),
    pub Connect_AddNotifyAuthExpiration:
        unsafe extern "C" fn(HConnect, *const AddNotifyAuthExpirationOptions, *mut c_void, AuthExpirationCallback) -> NotificationId,
    pub P2P_SendPacket: unsafe extern "C" fn(HP2P, *const SendPacketOptions) -> EResult,
    pub P2P_GetNextReceivedPacketSize: unsafe extern "C" fn(HP2P, *const GetNextReceivedPacketSizeOptions, *mut u32) -> EResult,
    pub P2P_ReceivePacket:
        unsafe extern "C" fn(HP2P, *const ReceivePacketOptions, *mut ProductUserId, *mut SocketId, *mut u8, *mut c_void, *mut u32) -> EResult,
    pub P2P_AddNotifyPeerConnectionRequest:
        unsafe extern "C" fn(HP2P, *const AddNotifyPeerConnectionRequestOptions, *mut c_void, ConnectionRequestCallback) -> NotificationId,
    pub P2P_AddNotifyPeerConnectionClosed:
        unsafe extern "C" fn(HP2P, *const AddNotifyPeerConnectionClosedOptions, *mut c_void, ConnectionClosedCallback) -> NotificationId,
    pub P2P_AcceptConnection: unsafe extern "C" fn(HP2P, *const AcceptConnectionOptions) -> EResult,
    pub P2P_CloseConnection: unsafe extern "C" fn(HP2P, *const CloseConnectionOptions) -> EResult,
    pub P2P_SetRelayControl: unsafe extern "C" fn(HP2P, *const SetRelayControlOptions) -> EResult,
    pub ProductUserId_ToString: unsafe extern "C" fn(ProductUserId, *mut c_char, *mut i32) -> EResult,
    pub ProductUserId_FromString: unsafe extern "C" fn(*const c_char) -> ProductUserId,
    pub EResult_ToString: unsafe extern "C" fn(EResult) -> *const c_char,
    pub Logging_SetCallback: unsafe extern "C" fn(LogCallback) -> EResult,
    pub Logging_SetLogLevel: unsafe extern "C" fn(i32, i32) -> EResult,
}

/// File name of the SDK library for this CPU.
pub fn library_name() -> &'static str {
    if cfg!(target_arch = "aarch64") { "libEOSSDK-LinuxArm64-Shipping.so" } else { "libEOSSDK-Linux-Shipping.so" }
}

/// Where the SDK library is looked for, in order.
pub fn library_candidates() -> Vec<PathBuf> {
    let name = library_name();
    let mut out = Vec::new();
    if let Some(p) = std::env::var_os("CORROSION_EOS_LIB") {
        out.push(PathBuf::from(p));
    }
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
        out.push(dir.join(name));
        out.push(dir.join("lib").join(name));
        out.push(dir.join("..").join("lib").join(name));
    }
    out.push(PathBuf::from("third_party/eos-sdk/SDK/Bin").join(name));
    // Developer checkouts: the SDK extracted inside the repository (git-ignored).
    out.push(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../third_party/eos-sdk/SDK/Bin")).join(name));
    out
}

impl Api {
    /// Loads the SDK from the first candidate path that exists. The library
    /// stays loaded for the rest of the process (EOS cannot be re-initialised).
    pub fn load() -> Result<&'static Api, String> {
        let path = library_candidates()
            .into_iter()
            .find(|p| p.is_file())
            .ok_or_else(|| format!("EOS SDK library {} not found (set CORROSION_EOS_LIB or place it next to the game)", library_name()))?;
        // SAFETY: loading a shared library runs its initialisers; the EOS SDK
        // is a well-behaved C library without problematic global constructors.
        let lib = unsafe { libloading::Library::new(&path) }.map_err(|e| format!("cannot load {}: {e}", path.display()))?;
        let lib: &'static libloading::Library = Box::leak(Box::new(lib));
        macro_rules! sym {
            ($name:literal) => {{
                // SAFETY: the symbol types above match the C declarations in the SDK headers.
                let s = unsafe { lib.get(concat!($name, "\0").as_bytes()) }.map_err(|e| format!("EOS SDK is missing {}: {e}", $name))?;
                *s
            }};
        }
        let api = Api {
            Initialize: sym!("EOS_Initialize"),
            Shutdown: sym!("EOS_Shutdown"),
            Platform_Create: sym!("EOS_Platform_Create"),
            Platform_Tick: sym!("EOS_Platform_Tick"),
            Platform_Release: sym!("EOS_Platform_Release"),
            Platform_GetConnectInterface: sym!("EOS_Platform_GetConnectInterface"),
            Platform_GetP2PInterface: sym!("EOS_Platform_GetP2PInterface"),
            Connect_CreateDeviceId: sym!("EOS_Connect_CreateDeviceId"),
            Connect_Login: sym!("EOS_Connect_Login"),
            Connect_CreateUser: sym!("EOS_Connect_CreateUser"),
            Connect_AddNotifyAuthExpiration: sym!("EOS_Connect_AddNotifyAuthExpiration"),
            P2P_SendPacket: sym!("EOS_P2P_SendPacket"),
            P2P_GetNextReceivedPacketSize: sym!("EOS_P2P_GetNextReceivedPacketSize"),
            P2P_ReceivePacket: sym!("EOS_P2P_ReceivePacket"),
            P2P_AddNotifyPeerConnectionRequest: sym!("EOS_P2P_AddNotifyPeerConnectionRequest"),
            P2P_AddNotifyPeerConnectionClosed: sym!("EOS_P2P_AddNotifyPeerConnectionClosed"),
            P2P_AcceptConnection: sym!("EOS_P2P_AcceptConnection"),
            P2P_CloseConnection: sym!("EOS_P2P_CloseConnection"),
            P2P_SetRelayControl: sym!("EOS_P2P_SetRelayControl"),
            ProductUserId_ToString: sym!("EOS_ProductUserId_ToString"),
            ProductUserId_FromString: sym!("EOS_ProductUserId_FromString"),
            EResult_ToString: sym!("EOS_EResult_ToString"),
            Logging_SetCallback: sym!("EOS_Logging_SetCallback"),
            Logging_SetLogLevel: sym!("EOS_Logging_SetLogLevel"),
        };
        log::info!("Loaded EOS SDK from {}", path.display());
        Ok(Box::leak(Box::new(api)))
    }

    /// Human-readable name of a result code.
    pub fn result_name(&self, r: EResult) -> String {
        // SAFETY: EOS_EResult_ToString returns a static, NUL-terminated string.
        let p = unsafe { (self.EResult_ToString)(r) };
        if p.is_null() {
            return format!("EOS error {r}");
        }
        // SAFETY: non-null pointer to a static C string owned by the SDK.
        unsafe { std::ffi::CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    /// The textual form of a Product User ID (the join code).
    pub fn user_id_string(&self, id: ProductUserId) -> Option<String> {
        let mut buf = [0 as c_char; PRODUCTUSERID_MAX_LENGTH + 1];
        let mut len = buf.len() as i32;
        // SAFETY: the buffer is large enough per EOS_PRODUCTUSERID_MAX_LENGTH and `len` holds its size.
        let r = unsafe { (self.ProductUserId_ToString)(id, buf.as_mut_ptr(), &mut len) };
        if r != SUCCESS {
            return None;
        }
        // SAFETY: on success the SDK wrote a NUL-terminated string into `buf`.
        Some(unsafe { std::ffi::CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned())
    }

    pub fn user_id_from_string(&self, s: &str) -> Option<ProductUserId> {
        let c = std::ffi::CString::new(s).ok()?;
        // SAFETY: `c` is a valid NUL-terminated string for the duration of the call.
        let id = unsafe { (self.ProductUserId_FromString)(c.as_ptr()) };
        (!id.is_null()).then_some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn struct_layouts_match_the_c_headers() {
        use std::mem::{offset_of, size_of};
        // Values printed by a C program compiled against the v1.20 SDK headers
        // (x86_64 Linux, gcc): sizeof / offsetof of the real structs.
        assert_eq!(size_of::<InitializeOptions>(), 72);
        assert_eq!(size_of::<PlatformOptions>(), 144);
        assert_eq!(size_of::<ClientCredentials>(), 16);
        assert_eq!(offset_of!(PlatformOptions, bIsServer), 48);
        assert_eq!(offset_of!(PlatformOptions, Flags), 88);
        assert_eq!(offset_of!(PlatformOptions, CacheDirectory), 96);
        assert_eq!(offset_of!(PlatformOptions, TickBudgetInMilliseconds), 104);
        assert_eq!(offset_of!(PlatformOptions, TaskNetworkTimeoutSeconds), 136);
        assert_eq!(size_of::<ConnectCredentials>(), 24);
        assert_eq!(size_of::<ConnectUserLoginInfo>(), 24);
        assert_eq!(size_of::<ConnectLoginOptions>(), 24);
        assert_eq!(size_of::<ConnectLoginCallbackInfo>(), 32);
        assert_eq!(size_of::<ConnectCreateUserOptions>(), 16);
        assert_eq!(size_of::<ConnectCreateUserCallbackInfo>(), 24);
        assert_eq!(size_of::<ConnectCreateDeviceIdOptions>(), 16);
        assert_eq!(size_of::<ConnectCreateDeviceIdCallbackInfo>(), 16);
        assert_eq!(size_of::<SocketId>(), 40);
        assert_eq!(size_of::<SendPacketOptions>(), 64);
        assert_eq!(offset_of!(SendPacketOptions, Channel), 32);
        assert_eq!(offset_of!(SendPacketOptions, DataLengthBytes), 36);
        assert_eq!(offset_of!(SendPacketOptions, Data), 40);
        assert_eq!(offset_of!(SendPacketOptions, bAllowDelayedDelivery), 48);
        assert_eq!(offset_of!(SendPacketOptions, Reliability), 52);
        assert_eq!(offset_of!(SendPacketOptions, bDisableAutoAcceptConnection), 56);
        assert_eq!(size_of::<GetNextReceivedPacketSizeOptions>(), 24);
        assert_eq!(size_of::<ReceivePacketOptions>(), 32);
        assert_eq!(offset_of!(ReceivePacketOptions, MaxDataSizeBytes), 16);
        assert_eq!(offset_of!(ReceivePacketOptions, RequestedChannel), 24);
        assert_eq!(size_of::<AddNotifyPeerConnectionRequestOptions>(), 24);
        assert_eq!(size_of::<OnIncomingConnectionRequestInfo>(), 32);
        assert_eq!(size_of::<AddNotifyPeerConnectionClosedOptions>(), 24);
        assert_eq!(size_of::<OnRemoteConnectionClosedInfo>(), 40);
        assert_eq!(size_of::<AcceptConnectionOptions>(), 32);
        assert_eq!(size_of::<CloseConnectionOptions>(), 32);
        assert_eq!(size_of::<SetRelayControlOptions>(), 8);
        assert_eq!(size_of::<LogMessage>(), 24);
        assert_eq!(size_of::<AddNotifyAuthExpirationOptions>(), 4);
        assert_eq!(size_of::<AuthExpirationCallbackInfo>(), 16);
    }

    #[test]
    fn socket_names_are_nul_terminated() {
        let s = SocketId::new("CORROSION");
        assert_eq!(s.SocketName[9], 0);
        let long = SocketId::new(&"x".repeat(100));
        assert_eq!(long.SocketName[SOCKETNAME_SIZE - 1], 0);
    }
}
