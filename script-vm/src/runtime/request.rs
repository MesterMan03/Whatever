//! Simulation operations shared by native and browser VMs.
use serde_json::Value;

pub enum HostRequest {
    Json(Value),
    Sync(Value),
    Columns(Value),
    Commit(Value, Vec<u8>),
    ReadPose {
        entity: String,
        world: bool,
    },
    Pose {
        entity: String,
        field: i32,
        values: [f32; 4],
    },
    Scalar {
        entity: String,
        kind: String,
        instance: u64,
        field: usize,
        value: f64,
    },
    MoveMany(Vec<u8>),
    GraphicsWrite(Value, Vec<u8>),
}

pub enum HostReply {
    Json(Value),
    Bytes(Vec<u8>),
}
