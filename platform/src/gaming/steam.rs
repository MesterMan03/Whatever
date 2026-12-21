use super::{
    Op, Provider, Reply, SocketPort, StoreSockets,
    socket_api::{self, Frame},
    steam_files,
};
use anyhow::{Context, Result, ensure};
use libloading::Library;
use std::ffi::{CString, c_char, c_void};
use std::sync::Arc;

// SDK 1.65 replaced SteamUtils010 and its Steam Deck predicate. Resolve
// just this interface from the loaded redistributable. Importing the old
// steamworks-rs Utils symbols would prevent the entire bridge from loading.
type Interface = *mut c_void;
type Predicate = unsafe extern "C" fn(Interface) -> bool;
enum Hardware {
    Deck(Predicate),
    HardwareType(unsafe extern "C" fn(Interface) -> i32),
}
struct Utils {
    get: unsafe extern "C" fn() -> Interface,
    app_id: unsafe extern "C" fn(Interface) -> u32,
    overlay: Predicate,
    hardware: Hardware,
}

impl Utils {
    unsafe fn load(sdk: &Library) -> Result<Self> {
        // SAFETY: signatures from steam_api_flat.h. The Steam owner retains
        // the library and calls get only between Init and Shutdown.
        unsafe {
            let (get, hardware) = match sdk.get(b"SteamAPI_SteamUtils_v011\0") {
                Ok(get) => (
                    *get,
                    Hardware::HardwareType(
                        *sdk.get(b"SteamAPI_ISteamUtils_IsRunningOnSteamHardware\0")?,
                    ),
                ),
                Err(_) => (
                    *sdk.get(b"SteamAPI_SteamUtils_v010\0")?,
                    Hardware::Deck(*sdk.get(b"SteamAPI_ISteamUtils_IsSteamRunningOnSteamDeck\0")?),
                ),
            };
            Ok(Self {
                get,
                hardware,
                app_id: *sdk.get(b"SteamAPI_ISteamUtils_GetAppID\0")?,
                overlay: *sdk.get(b"SteamAPI_ISteamUtils_IsOverlayEnabled\0")?,
            })
        }
    }

    fn query(&self, op: Op) -> bool {
        // SAFETY: the acquired interface belongs to this live Steam client.
        unsafe {
            let utils = (self.get)();
            if utils.is_null() {
                return false;
            }
            if op == Op::SteamDeck {
                match self.hardware {
                    Hardware::Deck(test) => test(utils),
                    Hardware::HardwareType(kind) => kind(utils) == 1, // k_ESteamHardwareTypeSteamDeck
                }
            } else {
                (self.overlay)(utils)
            }
        }
    }
}

type Dispatch = unsafe extern "C" fn(Op, *const c_char, i64) -> Reply;
type NetworkCall = unsafe extern "C" fn(Interface, *mut Frame, *mut u8, usize) -> i32;
struct Net {
    interface: unsafe extern "C" fn() -> Interface,
    call: NetworkCall,
}
struct Owner {
    net: Option<Net>,
    dispatch: Dispatch,
    utils: Utils,
    // Drop the extension before its dependencies, after shutting down the client.
    _bridge: Library,
    _sdk: Library,
}

pub struct Steam(Arc<Owner>);

impl Steam {
    pub fn start(app: u32) -> Result<Self> {
        let (bridge, folder, sdk) =
            steam_files(std::env::consts::OS).context("unsupported Steam target")?;
        let exe = std::env::current_exe()?;
        let bin = exe.parent().context("missing player directory")?;
        let mut path = bin.join(sdk);
        if !path.is_file()
            && let Some(root) = std::env::var_os("STEAM_SDK_LOCATION")
        {
            let root = std::path::PathBuf::from(root);
            ensure!(root.is_absolute(), "STEAM_SDK_LOCATION must be absolute");
            path = root.join("redistributable_bin").join(folder).join(sdk);
        }
        // SAFETY: Load only fixed names at absolute installation/SDK paths. The
        // versioned entry shares protocol.rs and both libraries outlive all calls.
        let (sdk, bridge, dispatch, utils) = unsafe {
            let sdk = Library::new(&path).with_context(|| format!("load {}", path.display()))?;
            let utils = Utils::load(&sdk).context("incompatible Steamworks SDK")?;
            let bridge =
                Library::new(bin.join(bridge)).context("missing Steam bridge, run build:native")?;
            let dispatch = *bridge.get::<Dispatch>(b"whatever_steam_v1\0")?;
            (sdk, bridge, dispatch, utils)
        };
        // SAFETY: the empty C string is valid for this synchronous call.
        let result = unsafe { dispatch(Op::Init, c"".as_ptr(), app.into()) };
        ensure!(
            result == Reply::Ready,
            "check Steam is running, the active App ID matches {app} and the account owns the game"
        );
        // SDK 1.65 replaced SteamNetworkingSockets012 with 013. Resolve
        // only the getter dynamically. All flat functions used are shared.
        // SAFETY: both libraries remain owned by the Arc until shutdown.
        let net = unsafe {
            let interface = sdk
                .get(b"SteamAPI_SteamNetworkingSockets_SteamAPI_v013\0")
                .or_else(|_| sdk.get(b"SteamAPI_SteamNetworkingSockets_SteamAPI_v012\0"));
            interface
                .ok()
                .zip(bridge.get(b"whatever_steam_network_v1\0").ok())
                .map(|(interface, call)| Net {
                    interface: *interface,
                    call: *call,
                })
        };
        let steam = Self(Arc::new(Owner {
            net,
            dispatch,
            utils,
            _bridge: bridge,
            _sdk: sdk,
        }));
        // SAFETY: Init succeeded and the client is retained through the check.
        let matches = unsafe {
            let utils = (steam.0.utils.get)();
            !utils.is_null() && (steam.0.utils.app_id)(utils) == app
        };
        ensure!(
            matches,
            "active Steam app does not match project App ID {app}"
        );
        Ok(steam)
    }
}
impl Provider for Steam {
    fn network(&self) -> Option<SocketPort> {
        self.0.net.as_ref()?;
        Some(self.0.clone())
    }
    fn call(&mut self, op: Op, id: &str, value: i64) -> Reply {
        match op {
            Op::SteamDeck | Op::OverlayEnabled => {
                return if self.0.utils.query(op) {
                    Reply::Accepted
                } else {
                    Reply::Unavailable
                };
            }
            Op::ShowAchievements | Op::Friends | Op::Community
                if !self.0.utils.query(Op::OverlayEnabled) =>
            {
                return Reply::Unavailable;
            }
            _ => {}
        }
        let Ok(name) = CString::new(id) else {
            return Reply::Unavailable;
        };
        // SAFETY: the bridge copies the string before returning.
        unsafe { (self.0.dispatch)(op, name.as_ptr(), value) }
    }
}
impl StoreSockets for Owner {
    fn call(&self, frame: &mut Frame, data: &mut [u8]) -> i32 {
        let Some(net) = &self.net else {
            return socket_api::ERROR;
        };
        let status = frame.op == socket_api::STATUS;
        // SAFETY: all calls borrow data only for the duration of this call.
        // The returned interface is owned by the initialized Steam instance.
        let result = unsafe {
            let sockets = (net.interface)();
            if sockets.is_null() {
                return socket_api::ERROR;
            }
            (net.call)(sockets, frame, data.as_mut_ptr(), data.len())
        };
        if status && result == socket_api::OK {
            frame.listener = u32::from(self.utils.query(Op::OverlayEnabled));
        }
        result
    }
}
impl Drop for Owner {
    fn drop(&mut self) {
        // SAFETY: this is the final owner and both libraries are still live.
        unsafe {
            (self.dispatch)(Op::Shutdown, c"".as_ptr(), 0);
        }
    }
}
