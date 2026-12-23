mod bridge;
mod component_rows;
mod startup;
pub use startup::{StartupProgress, StartupView};
mod config;
mod mode;
mod scheduler;
pub(crate) use scheduler::TickClock;
#[cfg(not(target_arch = "wasm32"))]
mod server;
mod simulation;
pub use bridge::SimulationHandle;
pub use config::{GameSource, LaunchOptions, LoadedGame, installation_root};
pub use mode::RuntimeMode;
#[cfg(not(target_arch = "wasm32"))]
pub use server::run_server;

mod editor;
mod editor_transport;
pub use editor::{
    EditorBatch, EditorReply, EntityEdit, ParentEdit, SiblingOrder, ValueEdit, editor_scene,
    read_only,
};
pub use editor_transport::{EditorClient, EditorFrame, EditorServer};

mod performance;
pub use performance::{FrameTimings, ReflectionStats, TickTimings};

#[cfg(target_arch = "wasm32")]
pub use bridge::RuntimeInput;
#[cfg(target_arch = "wasm32")]
pub use simulation::web::{WebFrame, WebSimulation};
