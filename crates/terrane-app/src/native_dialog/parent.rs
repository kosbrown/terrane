//! The app window in the form the portal wants for the parent of a dialog: `x11:<window id>`, or
//! `wayland:<handle>` with a handle that the compositor gives for an exported surface
//! (`xdg-foreign`). Without a parent the dialog still opens, but the desktop can put it behind
//! the app window.

use raw_window_handle::{
    HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle, WaylandDisplayHandle,
    WaylandWindowHandle,
};
use wayland_backend::sys::client::{Backend, ObjectId};
use wayland_client::protocol::{wl_registry, wl_surface::WlSurface};
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle};
use wayland_protocols::xdg::foreign::zv2::client::{
    zxdg_exported_v2::{self, ZxdgExportedV2},
    zxdg_exporter_v2::{self, ZxdgExporterV2},
};

/// The app window; made on the window thread, used on the dialog thread.
pub enum ParentWindow {
    None,
    X11(u64),
    Wayland(Connection, WlSurface),
}

/// The parent as the desktop can find it, until this value is dropped.
pub enum ExportedParent {
    None,
    X11(u64),
    Wayland(Exported),
}

impl ParentWindow {
    pub fn of(window: &(impl HasWindowHandle + HasDisplayHandle)) -> Self {
        let (Ok(surface), Ok(display)) = (window.window_handle(), window.display_handle()) else {
            return Self::None;
        };
        match (surface.as_raw(), display.as_raw()) {
            (RawWindowHandle::Xlib(w), _) => Self::X11(w.window),
            (RawWindowHandle::Xcb(w), _) => Self::X11(w.window.get().into()),
            (RawWindowHandle::Wayland(s), RawDisplayHandle::Wayland(d)) => {
                wayland_surface(s, d).unwrap_or(Self::None)
            }
            _ => Self::None,
        }
    }

    /// Make the window known to the desktop. On Wayland this waits for the compositor.
    pub fn export(self) -> ExportedParent {
        match self {
            Self::None => ExportedParent::None,
            Self::X11(id) => ExportedParent::X11(id),
            Self::Wayland(connection, surface) => match export(connection, &surface) {
                Some(exported) => ExportedParent::Wayland(exported),
                None => {
                    crate::log::info("file dialog: the compositor gives no handle for the window");
                    ExportedParent::None
                }
            },
        }
    }
}

impl ExportedParent {
    /// The text for the portal; empty for no parent.
    pub fn identifier(&self) -> String {
        match self {
            Self::None => String::new(),
            Self::X11(id) => format!("x11:{id:x}"),
            Self::Wayland(exported) => format!("wayland:{}", exported.handle),
        }
    }
}

/// The surface of the window on the connection that the window already has.
#[allow(unsafe_code)]
fn wayland_surface(
    window: WaylandWindowHandle,
    display: WaylandDisplayHandle,
) -> Option<ParentWindow> {
    // SAFETY: `display` is the live `wl_display` of the app window: the handle was borrowed from
    // it in this call. The window library keeps the display until the event loop ends, and the
    // process ends right after it. `Backend` does not close a foreign display.
    let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
    let connection = Connection::from_backend(backend);
    // SAFETY: `window` is the live `wl_surface` of the same window and display, borrowed in this
    // call, and the app has one window, which lives as long as the event loop.
    let id = unsafe { ObjectId::from_ptr(WlSurface::interface(), window.surface.as_ptr().cast()) }
        .ok()?;
    let surface = WlSurface::from_id(&connection, id).ok()?;
    Some(ParentWindow::Wayland(connection, surface))
}

/// A surface that other programs can use as a parent.
pub struct Exported {
    connection: Connection,
    object: ZxdgExportedV2,
    handle: String,
}

impl Drop for Exported {
    fn drop(&mut self) {
        self.object.destroy();
        let _ = self.connection.flush();
    }
}

/// Export `surface`; `None` when the compositor has no `xdg-foreign`.
fn export(connection: Connection, surface: &WlSurface) -> Option<Exported> {
    // A queue of its own: the events of the window stay with the window thread.
    let mut queue = connection.new_event_queue();
    let mut found = Found::default();
    connection.display().get_registry(&queue.handle(), ());
    queue.roundtrip(&mut found).ok()?;
    let exporter = found.exporter.take()?;
    let object = exporter.export_toplevel(surface, &queue.handle(), ());
    let answered = queue.roundtrip(&mut found);
    exporter.destroy();
    let exported = Exported {
        connection,
        object,
        handle: found.handle,
    };
    (answered.is_ok() && !exported.handle.is_empty()).then_some(exported)
}

/// What the compositor told us.
#[derive(Default)]
struct Found {
    exporter: Option<ZxdgExporterV2>,
    handle: String,
}

impl Dispatch<wl_registry::WlRegistry, ()> for Found {
    fn event(
        found: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name, interface, ..
        } = event
            && interface == ZxdgExporterV2::interface().name
        {
            found.exporter = Some(registry.bind(name, 1, queue, ()));
        }
    }
}

impl Dispatch<ZxdgExporterV2, ()> for Found {
    fn event(
        _: &mut Self,
        _: &ZxdgExporterV2,
        _: zxdg_exporter_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // it has no events
    }
}

impl Dispatch<ZxdgExportedV2, ()> for Found {
    fn event(
        found: &mut Self,
        _: &ZxdgExportedV2,
        event: zxdg_exported_v2::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zxdg_exported_v2::Event::Handle { handle } = event {
            found.handle = handle;
        }
    }
}
