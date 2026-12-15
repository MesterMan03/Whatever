//! Per-instance screen velocity for real moving meshes. A fullscreen depth
//! reprojection handles static geometry. Correct only changed transforms,
//! deformed characters and surfaces with their own moving image.
use crate::{
    ecs::Transform,
    renderer::{Scene, Vertex, Work, instancing::Mode, visibility::Frustum},
};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Quat, Vec3};
use std::collections::HashMap;
use wgpu::{Buffer, BufferUsages, CommandEncoder, Device, RenderPass};

#[derive(Clone, Copy, Pod, Zeroable)]
#[repr(C)]
struct Pose {
    now: [[f32; 4]; 3],
    before: [[f32; 4]; 3],
    reactive: f32,
}

fn rows(t: Mat4) -> [[f32; 4]; 3] {
    [
        t.row(0).to_array(),
        t.row(1).to_array(),
        t.row(2).to_array(),
    ]
}

fn matrix(t: &Transform) -> Mat4 {
    Mat4::from_scale_rotation_translation(
        Vec3::from_array(t.scale),
        Quat::from_array(t.rotation),
        Vec3::from_array(t.position),
    )
}

pub(super) fn layouts() -> [wgpu::VertexBufferLayout<'static>; 3] {
    const PRIMARY: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![0=>Float32x3];
    const OLD: [wgpu::VertexAttribute; 1] = wgpu::vertex_attr_array![1=>Float32x3];
    const POSES: [wgpu::VertexAttribute; 7] = wgpu::vertex_attr_array![2=>Float32x4,3=>Float32x4,4=>Float32x4,
        5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32];
    let position = |attributes| wgpu::VertexBufferLayout {
        array_stride: size_of::<Vertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes,
    };
    [
        position(&PRIMARY),
        position(&OLD),
        wgpu::VertexBufferLayout {
            array_stride: size_of::<Pose>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &POSES,
        },
    ]
}

struct Previous {
    last: u64,
    revision: u64,
    transform: Transform,
    source: Buffer,
    deformed: Option<Buffer>,
}

#[derive(Default)]
pub(super) struct Motion {
    history: HashMap<u32, Previous>,
    samples: Vec<Pose>,
    stream: Option<Buffer>,
    draws: Vec<u32>,
    copies: Vec<u32>,
    number: u64,
}

impl Motion {
    pub fn clear(&mut self) {
        self.history.clear();
        self.draws.clear();
        self.copies.clear();
    }
    pub fn collect(
        &mut self,
        device: &Device,
        queue: &wgpu::Queue,
        scene: &Scene,
        frustum: &Frustum,
        reset: bool,
        mask: bool,
    ) -> Work {
        self.number += 1;
        self.draws.clear();
        self.samples.clear();
        self.copies.clear();
        let mut work = Work::default();
        for (&id, mesh) in &scene.entity_meshes {
            if !mesh.visible_in(false) || !frustum.contains(mesh.world_bounds) {
                continue;
            }
            let history = self.history.entry(id).or_insert_with(|| Previous {
                last: 0,
                revision: 0,
                transform: mesh.transform.clone(),
                source: mesh.vertex_buffer.clone(),
                deformed: None,
            });
            let contiguous = history.last > 0 && history.last + 1 == self.number;
            let same = history.source == mesh.vertex_buffer;
            let changed = !same || history.revision != mesh.revision;
            let valid = contiguous && same && !reset;
            // Keep the glass plane velocity for coverage, but don't
            // accumulate its reflected image as static scenery.
            let reactive = mask
                && (mesh.receiver.is_some()
                    || mesh.feed.is_some()
                    || mesh.panel_material.is_some());
            if !same {
                history.deformed = None;
                history.source = mesh.vertex_buffer.clone();
            }
            if mesh.skinned() && (!contiguous || changed) {
                history.deformed.get_or_insert_with(|| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("previous posed vertices"),
                        size: mesh.vertex_buffer.size(),
                        usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                });
                self.copies.push(id);
            }
            if (changed && valid) || reactive {
                // Skinned positions and non-instanced vertices are already
                // world space. Recover rigid motion without copying their
                // vertex streams. Only deformation needs a second buffer.
                let current = if mesh.mode == Mode::Cpu {
                    Mat4::IDENTITY
                } else {
                    matrix(&mesh.transform)
                };
                let before = if !valid || mesh.skinned() {
                    current
                } else if mesh.mode == Mode::Cpu {
                    let shift = matrix(&history.transform) * matrix(&mesh.transform).inverse();
                    if shift.is_finite() { shift } else { current }
                } else {
                    matrix(&history.transform)
                };
                self.draws.push(id);
                self.samples.push(Pose {
                    now: rows(current),
                    before: rows(before),
                    reactive: if reactive { 0.88 } else { 0. },
                });
                work.draws += 1;
                work.instances += 1;
                work.triangles += mesh.index_buffer.size() / 12;
            }
            history.last = self.number;
            if changed {
                history.revision = mesh.revision;
                history.transform.clone_from(&mesh.transform);
            }
        }
        self.history
            .retain(|_, entry| entry.last + 2 >= self.number);
        if !self.samples.is_empty() {
            let bytes = bytemuck::cast_slice(&self.samples);
            if self
                .stream
                .as_ref()
                .is_none_or(|b| b.size() < (bytes.len() as u64))
            {
                self.stream = Some(device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("current and previous object matrices"),
                    size: bytes.len().next_power_of_two() as u64,
                    usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            }
            if let Some(stream) = &self.stream {
                queue.write_buffer(stream, 0, bytes);
            }
        }
        work
    }
    pub fn draw(&self, pass: &mut RenderPass<'_>, scene: &Scene) {
        let Some(stream) = &self.stream else {
            return;
        };
        if self.draws.is_empty() {
            return;
        }
        pass.set_vertex_buffer(2, stream.slice(..));
        for (i, key) in self.draws.iter().enumerate() {
            let m = &scene.entity_meshes[key];
            let past = self.history[key]
                .deformed
                .as_ref()
                .unwrap_or(&m.vertex_buffer);
            pass.set_vertex_buffer(0, m.vertex_buffer.slice(..));
            pass.set_vertex_buffer(1, past.slice(..));
            pass.set_index_buffer(m.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            let n = i as u32;
            pass.draw_indexed(0..(m.index_buffer.size() / 4) as u32, 0, n..n + 1);
        }
    }
    pub fn retain(&self, encoder: &mut CommandEncoder, scene: &Scene) {
        for id in &self.copies {
            let m = &scene.entity_meshes[id];
            if let Some(previous) = &self.history[id].deformed {
                encoder.copy_buffer_to_buffer(
                    &m.vertex_buffer,
                    0,
                    previous,
                    0,
                    m.vertex_buffer.size(),
                );
            }
        }
    }
}
