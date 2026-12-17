use super::{Op, Provider, Reply, steam_files};
use anyhow::{Context, Result, ensure};
use libloading::Library;
use std::ffi::{CString, c_char, c_void};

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
pub struct Steam {
    dispatch: Dispatch,
    utils: Utils,
    // Drop the extension before its dependencies, after shutting down the client.
    _bridge: Library,
    _sdk: Library,
}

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
        let steam = Self {
            dispatch,
            utils,
            _bridge: bridge,
            _sdk: sdk,
        };
        // SAFETY: Init succeeded and the client is retained through the check.
        let matches = unsafe {
            let utils = (steam.utils.get)();
            !utils.is_null() && (steam.utils.app_id)(utils) == app
        };
        ensure!(
            matches,
            "active Steam app does not match project App ID {app}"
        );
        Ok(steam)
    }
}
impl Provider for Steam {
    fn call(&mut self, op: Op, id: &str, value: i64) -> Reply {
        match op {
            Op::SteamDeck | Op::OverlayEnabled => {
                return if self.utils.query(op) {
                    Reply::Accepted
                } else {
                    Reply::Unavailable
                };
            }
            Op::ShowAchievements | Op::Friends | Op::Community
                if !self.utils.query(Op::OverlayEnabled) =>
            {
                return Reply::Unavailable;
            }
            _ => {}
        }
        let Ok(name) = CString::new(id) else {
            return Reply::Unavailable;
        };
        // SAFETY: the bridge copies the string before returning.
        unsafe { (self.dispatch)(op, name.as_ptr(), value) }
    }
}
impl Drop for Steam {
    fn drop(&mut self) {
        self.call(Op::Shutdown, "", 0);
    }
}
