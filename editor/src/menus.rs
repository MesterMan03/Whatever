#[cfg(windows)]
use anyhow::Context;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Home,
    Preferences,
    ModSettings,
    NewScript,
    Copy,
    Cut,
    Paste,
    Duplicate,
    Rename,
    NewProject,
    OpenProject,
    CreateMod,
    NewScene,
    OpenScene,
    Save,
    SaveAs,
    Quit,
    Undo,
    Redo,
    Delete,
    AddEntity,
    Prefabs,
    ImportLibrary,
    ExportLibrary,
    SavePrefab,
    Camera,
    AmbientLight,
    DirectionalLight,
    PointLight,
    SpotLight,
    ScreenPanel,
    Frame,
    NewMod,
    AddMod,
    Settings,
    Build,
}

pub(super) const PRESETS: &[(&str, Action)] = &[
    ("Empty Entity", Action::AddEntity),
    ("Prefab…", Action::Prefabs),
    ("Camera", Action::Camera),
    ("Ambient Light", Action::AmbientLight),
    ("Directional Light", Action::DirectionalLight),
    ("Point Light", Action::PointLight),
    ("Spot Light", Action::SpotLight),
    ("Screen Panel", Action::ScreenPanel),
];

impl Action {
    pub fn shortcut(self) -> Option<egui::KeyboardShortcut> {
        use egui::{Key, Modifiers as M};
        let cmd = M::COMMAND;
        let shift = cmd | M::SHIFT;
        let (mods, key) = match self {
            Self::NewProject => (cmd, Key::N),
            Self::NewScene => (shift, Key::N),
            Self::OpenProject => (cmd, Key::O),
            Self::OpenScene => (shift, Key::O),
            Self::Save => (cmd, Key::S),
            Self::SaveAs => (shift, Key::S),
            Self::Undo => (cmd, Key::Z),
            Self::Redo => (shift, Key::Z),
            Self::Copy => (cmd, Key::C),
            Self::Cut => (cmd, Key::X),
            Self::Paste => (cmd, Key::V),
            Self::Duplicate => (cmd, Key::D),
            Self::Delete => (M::NONE, Key::Delete),
            Self::Rename => (M::NONE, Key::F2),
            Self::Preferences => (cmd, Key::Comma),
            Self::Build => (cmd, Key::B),
            Self::Settings => (shift, Key::B),
            Self::Frame => (M::NONE, Key::F),
            Self::AddEntity => (shift, Key::E),
            Self::NewScript => (cmd | M::ALT, Key::N),
            Self::Quit => (cmd, Key::Q),
            _ => return None,
        };
        Some(egui::KeyboardShortcut::new(mods, key))
    }
}
type MenuEntry = (&'static str, &'static str, Action);
pub(super) const GROUPS: &[(&str, &[MenuEntry])] = &[
    (
        "File",
        &[
            ("home", "Welcome / Close Project", Action::Home),
            ("new_project", "New Project…", Action::NewProject),
            ("open_project", "Open Project…", Action::OpenProject),
            ("create_mod", "Create User Mod…", Action::CreateMod),
            ("new_scene", "New Scene…", Action::NewScene),
            ("open_scene", "Open Scene…", Action::OpenScene),
            ("save", "Save Scene", Action::Save),
            ("save_as", "Save Scene As…", Action::SaveAs),
            ("quit", "Exit", Action::Quit),
        ],
    ),
    (
        "Edit",
        &[
            ("undo", "Undo", Action::Undo),
            ("redo", "Redo", Action::Redo),
            ("copy", "Copy Entity", Action::Copy),
            ("cut", "Cut Entity", Action::Cut),
            ("paste", "Paste Entity", Action::Paste),
            ("duplicate", "Duplicate Entity", Action::Duplicate),
            ("rename", "Rename Entity", Action::Rename),
            ("delete", "Delete Entity", Action::Delete),
            ("preferences", "Editor Settings…", Action::Preferences),
        ],
    ),
    (
        "Scene",
        &[
            ("entity", "Empty Entity", Action::AddEntity),
            ("prefab", "Instantiate Prefab…", Action::Prefabs),
            (
                "save_prefab",
                "Save Selected as Prefab…",
                Action::SavePrefab,
            ),
            ("camera", "Camera", Action::Camera),
            ("ambient", "Ambient Light", Action::AmbientLight),
            ("directional", "Directional Light", Action::DirectionalLight),
            ("point", "Point Light", Action::PointLight),
            ("spot", "Spot Light", Action::SpotLight),
            ("panel", "Screen Panel", Action::ScreenPanel),
            ("frame", "Frame Selected", Action::Frame),
        ],
    ),
    (
        "Project",
        &[
            ("mod_settings", "Edit Active Mod…", Action::ModSettings),
            ("new_script", "New Script…", Action::NewScript),
            (
                "import_library",
                "Import Asset Library…",
                Action::ImportLibrary,
            ),
            (
                "export_library",
                "Export Asset Library…",
                Action::ExportLibrary,
            ),
            ("new_mod", "Create Mod…", Action::NewMod),
            ("add_mod", "Add Existing Mod…", Action::AddMod),
            ("settings", "Project & Build Settings…", Action::Settings),
        ],
    ),
    ("Build", &[("build", "Build Game…", Action::Build)]),
];

#[cfg(any(windows, target_os = "macos"))]
pub(super) struct Menus {
    pub bar: muda::Menu,
}

#[cfg(any(windows, target_os = "macos"))]
impl Menus {
    pub fn new() -> anyhow::Result<Self> {
        use muda::{Menu, MenuItem, Submenu};
        let bar = Menu::new();
        for (name, items) in GROUPS {
            let submenu = Submenu::new(name, true);
            for (id, label, _) in *items {
                let item = MenuItem::with_id(*id, *label, true, None);
                submenu.append(&item)?;
            }
            bar.append(&submenu)?;
        }
        Ok(Self { bar })
    }
    pub fn attach(&self, window: &winit::window::Window) -> anyhow::Result<()> {
        #[cfg(windows)]
        {
            use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let RawWindowHandle::Win32(handle) = window.window_handle()?.as_raw() {
                // The native menu is owned for the lifetime of this window.
                unsafe { self.bar.init_for_hwnd(handle.hwnd.get()) }
                    .context("attach native menu")?;
                unsafe {
                    self.bar
                        .set_theme_for_hwnd(handle.hwnd.get(), muda::MenuTheme::Dark)
                }
                .context("theme native menu")?;
                unsafe { self.bar.hide_for_hwnd(handle.hwnd.get()) }
                    .context("use Studio menu bar")?;
            }
        }
        #[cfg(target_os = "macos")]
        {
            let _ = window;
            self.bar.init_for_nsapp();
        }
        Ok(())
    }
    pub fn poll(&self) -> Vec<Action> {
        let mut actions = Vec::new();
        while let Ok(event) = muda::MenuEvent::receiver().try_recv() {
            if let Some((_, _, action)) = GROUPS
                .iter()
                .flat_map(|(_, items)| items.iter())
                .find(|(id, _, _)| event.id == *id)
            {
                actions.push(*action);
            }
        }
        actions
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
pub(super) struct Menus;
#[cfg(not(any(windows, target_os = "macos")))]
impl Menus {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self)
    }
    pub fn attach(&self, _: &winit::window::Window) -> anyhow::Result<()> {
        Ok(())
    }
    pub fn poll(&self) -> Vec<Action> {
        Vec::new()
    }
}
