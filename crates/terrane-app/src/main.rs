//! `terrane-app`: the desktop app (plan 2.8). Stub by E0a; owner A0. Module list by E0a.

mod cli;
mod eframe_host;
mod gpu;
mod kittest_host;
mod panels;
mod record;
mod render_bridge;

fn main() {
    println!(
        "terrane-app {} (stub: the window arrives with A0)",
        env!("CARGO_PKG_VERSION")
    );
}
