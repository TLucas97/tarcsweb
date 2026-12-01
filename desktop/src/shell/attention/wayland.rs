use gpui::Window;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle,
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_surface::WlSurface},
};
use wayland_protocols::xdg::activation::v1::client::xdg_activation_v1::XdgActivationV1;

struct ActivationQueue;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for ActivationQueue {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(ActivationQueue: ignore XdgActivationV1);

pub(super) fn activate(window: &Window, token: String) -> Option<()> {
    let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
        return None;
    };
    let RawWindowHandle::Wayland(surface) = HasWindowHandle::window_handle(window).ok()?.as_raw()
    else {
        return None;
    };
    // SAFETY: GPUI owns both proxies. The borrowed connection and surface stay within this call.
    let (connection, surface_id) = unsafe {
        let backend = Backend::from_foreign_display(display.display.as_ptr().cast());
        let surface =
            ObjectId::from_ptr(WlSurface::interface(), surface.surface.as_ptr().cast()).ok()?;
        (Connection::from_backend(backend), surface)
    };
    let surface = WlSurface::from_id(&connection, surface_id).ok()?;
    let (globals, queue) = registry_queue_init::<ActivationQueue>(&connection).ok()?;
    let activation: XdgActivationV1 = globals.bind(&queue.handle(), 1..=1, ()).ok()?;
    activation.activate(token, &surface);
    activation.destroy();
    globals.destroy();
    connection.flush().ok()
}
