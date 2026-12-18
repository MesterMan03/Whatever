//! Merge adjacent UI meshes whose scissor cannot discard a pixel. A panel
//! tree often creates a separate scissor for every label. Keep partial clips,
//! texture changes and callbacks in their original order.
use egui::{ClippedPrimitive, Rect, epaint::Primitive};

pub(super) fn batch(jobs: &mut Vec<ClippedPrimitive>, scale: f32) {
    if jobs.len() < 2 {
        return;
    }
    for job in jobs.iter_mut() {
        let Primitive::Mesh(mesh) = &job.primitive else {
            continue;
        };
        let clip = job.clip_rect;
        // egui-wgpu rounds scissor edges in physical pixels. The UI pass is
        // single-sampled, so the closest excluded center is half a pixel away.
        let min = (clip.min * scale).round() - egui::vec2(0.48, 0.48);
        let max = (clip.max * scale).round() + egui::vec2(0.48, 0.48);
        let safe = Rect::from_min_max(min, max);
        if mesh.vertices.iter().all(|v| safe.contains(v.pos * scale)) {
            job.clip_rect = Rect::EVERYTHING;
        }
    }
    jobs.dedup_by(|next, prev| {
        if prev.clip_rect != next.clip_rect {
            return false;
        }
        match (&mut prev.primitive, &mut next.primitive) {
            (Primitive::Mesh(a), Primitive::Mesh(b)) if a.texture_id == b.texture_id => {
                a.append(std::mem::take(b));
                true
            }
            _ => false,
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel(x: f32) -> ClippedPrimitive {
        let mut mesh = egui::Mesh::default();
        mesh.add_colored_rect(
            Rect::from_min_max(egui::pos2(x, 1.), egui::pos2(x + 4., 5.)),
            egui::Color32::WHITE,
        );
        ClippedPrimitive {
            clip_rect: Rect::from_min_max(egui::pos2(0., 0.), egui::pos2(x + 5., 6.)),
            primitive: Primitive::Mesh(mesh),
        }
    }
    #[test]
    fn adjacent_only_and_keep_clipping() {
        let mut jobs = vec![panel(1.), panel(3.), panel(-1.), panel(4.)];
        batch(&mut jobs, 1.5);
        assert_eq!(jobs.len(), 3);
        assert_eq!(jobs[1].clip_rect, panel(-1.).clip_rect);
        let Primitive::Mesh(m) = &jobs[0].primitive else {
            unreachable!()
        };
        assert_eq!(m.vertices.len(), 8);
        assert!(m.is_valid());
    }
}
