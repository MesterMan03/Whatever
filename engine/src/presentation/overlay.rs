pub fn render_debug_overlay(
    ctx: &egui::Context,
    fps: f32,
    tps: f32,
    entity_count: usize,
    fps_cap: Option<f64>,
    vsync: bool,
    script_vm: &str,
) {
    egui::Area::new(egui::Id::new("debug_overlay"))
        .fixed_pos(egui::pos2(8.0, 8.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame {
                fill: egui::Color32::from_rgba_premultiplied(0, 0, 0, 180),
                inner_margin: egui::Margin::same(8),
                corner_radius: egui::CornerRadius::same(4),
                ..Default::default()
            }
            .show(ui, |ui| {
                let font = egui::FontId::monospace(13.0);
                ui.visuals_mut().override_text_color = Some(egui::Color32::WHITE);
                ui.label(egui::RichText::new(format!("FPS        {fps:.1}")).font(font.clone()));
                let tps = if tps > 0.0 {
                    format!("{tps:.1}")
                } else {
                    "—".into()
                };
                ui.label(egui::RichText::new(format!("TPS        {tps}")).font(font.clone()));
                ui.label(egui::RichText::new(format!("Script VM  {script_vm}")).font(font.clone()));
                ui.label(
                    egui::RichText::new(format!("Entities   {entity_count}")).font(font.clone()),
                );
                let cap_str = fps_cap.map_or_else(|| "off".to_owned(), |c| format!("{c:.0}"));
                ui.label(egui::RichText::new(format!("FPS cap    {cap_str}")).font(font.clone()));
                ui.label(
                    egui::RichText::new(format!("VSync      {}", if vsync { "on" } else { "off" }))
                        .font(font),
                );
            });
        });
}
