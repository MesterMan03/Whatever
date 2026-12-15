//! Native capture exports. Never let a label become markup or a path.
use super::History;
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

fn json_script(data: &str) -> String {
    data.replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
}

fn file(base: &Path, name: &str) -> Result<BufWriter<File>> {
    Ok(BufWriter::new(File::create_new(base.join(name))?))
}

impl History {
    /// Each export owns a fresh directory, even when two players capture simultaneously.
    pub fn export(&self, parent: &Path, game: &str) -> Result<PathBuf> {
        anyhow::ensure!(!self.frames.is_empty(), "No frames recorded");
        let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
        fs::create_dir_all(parent)?;
        let dir = parent.join(format!("capture-{stamp}-{}", std::process::id()));
        fs::create_dir(&dir).context("create capture directory")?;
        let data = serde_json::to_string(self)?;
        let mut raw = file(&dir, "capture.json")?;
        raw.write_all(data.as_bytes())?;
        raw.flush()?;
        let mut csv = file(&dir, "frames.csv")?;
        self.csv(&mut csv)?;
        csv.flush()?;
        let mut events = file(&dir, "trace.json")?;
        self.trace(&mut events)?;
        events.flush()?;
        let mut page = file(&dir, "index.html")?;
        let (head, tail) = include_str!("viewer.html")
            .split_once("<!--DATA-->")
            .context("viewer template")?;
        write!(
            page,
            "{head}<script id=\"data\" type=\"application/json\">{{\"game\":{},\"capture\":{}}}</script>{tail}",
            json_script(&serde_json::to_string(game)?),
            json_script(&data)
        )?;
        page.flush()?;
        Ok(dir)
    }

    fn csv(&self, mut w: impl Write) -> Result<()> {
        writeln!(
            w,
            "frame,tick,world_interval_ms,cpu_ms,acquire_ms,encode_ms,submit_ms,present_ms,gpu_ms,tick_ms,draws,triangles,instances,mesh_bytes,visible_meshes,world_width,world_height,output_width,output_height,glass_passes,glass_pixels,glass_gpu_ms,post_ms,reconstruction_ms,endpoint_cpu_ms,endpoint_gpu_ms,copy_gpu_ms,skin_dispatches,palette_bytes,skinned_vertices,requested_upscaler,upscaler,frame_generator"
        )?;
        let value = |v: Option<f64>| v.map(|n| format!("{n:.5}")).unwrap_or_default();
        use crate::renderer::Submission;
        for f in &self.frames {
            let t = &f.timing;
            let work = f.work();
            let extra = |kind| {
                value(
                    f.gpu
                        .iter()
                        .find(|g| g.submission == kind)
                        .and_then(|g| g.total_ms),
                )
            };
            writeln!(
                w,
                "{},{},{:.5},{:.5},{:.5},{:.5},{:.5},{:.5},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                f.id(),
                f.tick,
                t.frame_ms,
                t.cpu_ms,
                t.acquire_ms,
                t.encode_ms,
                t.submit_ms,
                t.present_ms,
                value(f.gpu_ms()),
                value(self.tick(f.tick).map(|s| s.ms)),
                t.draw_calls,
                work.triangles,
                work.instances,
                f.counters.bytes,
                f.counters.visible,
                t.render_width,
                t.render_height,
                t.width,
                t.height,
                t.reflections.passes,
                t.reflections.pixels,
                value(f.world().and_then(|g| g.reflection_ms)),
                value(
                    f.world()
                        .filter(|g| g.total_ms.is_some())
                        .map(|g| g.camera_ms)
                ),
                value(
                    f.world()
                        .filter(|g| g.total_ms.is_some())
                        .map(|g| g.reconstruction_ms)
                ),
                value(f.endpoint_cpu_ms),
                extra(Submission::Endpoint),
                extra(Submission::Copy),
                f.counters.skin_dispatches,
                f.counters.palette_bytes,
                f.counters.skinned_vertices,
                t.requested_upscaler.key(),
                t.upscaler,
                t.frame_generator,
            )?;
        }
        Ok(())
    }

    /// Chrome Trace Event format for Perfetto. Each GPU clock is aligned once
    /// at first submission, not per frame. Presentation waits can overlap CPU work.
    fn trace(&self, mut w: impl Write) -> Result<()> {
        w.write_all(b"{\"traceEvents\":[")?;
        let mut comma = false;
        {
            let mut add = |event: Value| -> Result<()> {
                if comma {
                    w.write_all(b",")?;
                }
                comma = true;
                serde_json::to_writer(&mut w, &event)?;
                Ok(())
            };
            for (tid, name) in [
                (1, "Render thread"),
                (2, "Simulation"),
                (3, "Script VM"),
                (4, "GPU · relative clock"),
                (5, "Presentation"),
                (6, "Counters"),
            ] {
                add(json!({"name":"thread_name","ph":"M","pid":1,"tid":tid,"args":{"name":name}}))?;
            }
            let event = |tid: u32, name: &str, at: f64, ms: f64, args: Value| json!({"ph":"X","pid":1,"tid":tid,"name":name,"ts":at*1000.,"dur":ms*1000.,"args":args});
            let mut offset = None;
            for f in &self.frames {
                let t = &f.timing;
                let id = f.id();
                for s in &f.spans {
                    add(event(
                        1,
                        &s.name,
                        s.start_ms,
                        s.ms,
                        json!({"frame":id,"tick":f.tick}),
                    ))?;
                }
                add(event(
                    5,
                    "World interval",
                    f.presented_ms - t.frame_ms,
                    t.frame_ms,
                    json!({"frame":id,"acquireMs":t.acquire_ms,"presentMs":t.present_ms}),
                ))?;
                if let (Some(at), Some(cpu)) = (f.endpoint_ms, f.endpoint_cpu_ms) {
                    add(event(
                        1,
                        "Endpoint",
                        at - cpu,
                        cpu,
                        json!({"frame":id,"acquireMs":f.endpoint_acquire_ms}),
                    ))?;
                }
                add(
                    json!({"ph":"C","name":"Scene","pid":1,"tid":6,"ts":f.start_ms*1000.,
                    "args":{"draws":t.draw_calls,"visible":f.counters.visible,"lights":t.lighting.visible,
                    "reflections":t.reflections.passes,"triangles":f.work().triangles}}),
                )?;
                for g in &f.gpu {
                    let Some(clock) = g.clock_ms else { continue };
                    let start = f
                        .spans
                        .iter()
                        .find(|s| s.name == "Submit")
                        .map_or(f.start_ms, |s| s.start_ms);
                    let base = clock + *offset.get_or_insert(start - clock);
                    for s in &g.spans {
                        let (Some(at), Some(ms)) = (s.start_ms, s.ms) else {
                            continue;
                        };
                        let name = format!("{} {}", s.stage.label(), s.label);
                        add(event(
                            4,
                            name.trim_end(),
                            base + at,
                            ms,
                            json!({"frame":id,"submission":g.submission,"work":s.work}),
                        ))?;
                    }
                }
            }
            for t in &self.ticks {
                for s in &t.spans {
                    add(event(
                        2,
                        &s.name,
                        s.start_ms,
                        s.ms,
                        json!({"tick":t.number}),
                    ))?;
                }
                for script in &t.scripts {
                    add(event(
                        3,
                        &script.id,
                        script.start_ms,
                        script.ms,
                        json!({"tick":t.number,"calls":script.calls,"memory":script.memory}),
                    ))?;
                    for s in &script.scopes {
                        add(event(
                            3,
                            &s.name,
                            s.start_ms,
                            s.ms,
                            json!({"mod":script.id,"tick":t.number}),
                        ))?;
                    }
                }
            }
        }
        w.write_all(b"],\"displayTimeUnit\":\"ms\"}")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{profiler::Track, runtime::FrameTimings};
    #[test]
    fn inline_labels_cannot_terminate_script_nodes() {
        let text = serde_json::to_string("</script><img src=x>&").expect("label");
        let encoded = json_script(&text);
        assert!(!encoded.contains('<'));
        let actual: String = serde_json::from_str(&encoded).expect("round trip");
        assert_eq!(actual, "</script><img src=x>&");
    }
    #[test]
    fn csv_and_trace_are_standalone_and_leave_unavailable_gpu_empty() {
        let mut h = History::new(240, 60);
        let mut track = Track::new(true);
        track.mark("Render");
        h.frame(
            FrameTimings {
                frame_number: 123,
                ..Default::default()
            },
            17,
            track,
            Default::default(),
        );
        let mut data = Vec::new();
        h.csv(&mut data).expect("CSV");
        let raw = String::from_utf8(data).expect("plain");
        let rows: Vec<_> = raw
            .lines()
            .map(|r| r.split(',').collect::<Vec<_>>())
            .collect();
        assert_eq!(rows[0].len(), rows[1].len());
        assert_eq!(rows[1][8], "");
        let mut trace = Vec::new();
        h.trace(&mut trace).expect("trace");
        let events: Value = serde_json::from_slice(&trace).expect("valid");
        assert!(
            events["traceEvents"]
                .as_array()
                .expect("list")
                .iter()
                .any(|e| e["args"]["frame"] == 123)
        );
    }
}
