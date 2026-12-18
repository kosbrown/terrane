//! E0a spike: egui_kittest with its own wgpu device (software Vulkan), no X server.
//!
//! Run in target-app:  tools/agent-env.sh E0a app -- cargo run --release -p terrane-spikes --features ui --bin spike-kittest [out.png]
//! Creates its own RenderState (own instance, adapter, device), renders a small UI to an image,
//! queries a widget through the AccessKit tree and optionally writes the PNG.

use std::error::Error;
use std::time::Instant;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use egui_kittest::wgpu::{WgpuTestRenderer, create_render_state, default_wgpu_setup};

fn main() -> Result<(), Box<dyn Error>> {
    let t = Instant::now();
    let rs = create_render_state(default_wgpu_setup(), Default::default());
    let i = rs.adapter.get_info();
    println!(
        "kittest: own device adapter={:?} type={:?} backend={:?} driver={:?} create_ms={:.0}",
        i.name,
        i.device_type,
        i.backend,
        i.driver,
        t.elapsed().as_secs_f64() * 1e3
    );
    let mut harness = Harness::builder()
        .with_size(egui::vec2(400.0, 240.0))
        .renderer(WgpuTestRenderer::from_render_state(rs))
        .build_ui(|ui| {
            ui.heading("Terrane kittest spike");
            let _ = ui.button("Evaluate");
            ui.label("rendered with an own wgpu device");
        });
    harness.run();
    let found = harness.query_by_label("Evaluate").is_some();
    let t = Instant::now();
    let img = harness.render()?;
    let render_ms = t.elapsed().as_secs_f64() * 1e3;
    let mut colours = std::collections::HashSet::new();
    for p in img.pixels() {
        colours.insert(p.0);
    }
    println!(
        "kittest: image={}x{} distinct_colours={} render_ms={render_ms:.0} accesskit_query_found_button={found}",
        img.width(),
        img.height(),
        colours.len()
    );
    if let Some(path) = std::env::args().nth(1) {
        img.save(&path)?;
        println!("kittest: wrote {path}");
    }
    if colours.len() < 3 || !found {
        return Err("kittest render or query failed".into());
    }
    Ok(())
}
