//! Receive touchpad pinch events on winit's existing Wayland display.
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use std::collections::BTreeMap;
use wayland_client::{
    protocol::{wl_pointer::WlPointer, wl_registry, wl_seat},
    Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::wp::pointer_gestures::zv1::client::{
    zwp_pointer_gesture_pinch_v1::{self as pinch, ZwpPointerGesturePinchV1},
    zwp_pointer_gestures_v1::ZwpPointerGesturesV1,
};

struct Seat {
    seat: wl_seat::WlSeat,
    pointer: Option<WlPointer>,
    gesture: Option<ZwpPointerGesturePinchV1>,
    last: Option<f64>,
}

impl Seat {
    fn clear_pointer(&mut self) {
        self.last = None;
        if let Some(g) = self.gesture.take() {
            g.destroy();
        }
        if let Some(p) = self.pointer.take() {
            if p.version() >= 3 {
                p.release();
            }
        }
    }
}
impl Drop for Seat {
    fn drop(&mut self) {
        self.clear_pointer();
        if self.seat.version() >= 5 {
            self.seat.release();
        }
    }
}

struct State {
    seats: BTreeMap<u32, Seat>,
    manager: Option<(u32, ZwpPointerGesturesV1)>,
    surface: usize,
    delta: f64,
}
impl State {
    fn bind_gestures(&mut self, qh: &QueueHandle<Self>) {
        if let Some((_, manager)) = &self.manager {
            for (id, seat) in &mut self.seats {
                if let (None, Some(pointer)) = (&seat.gesture, &seat.pointer) {
                    seat.gesture = Some(manager.get_pinch_gesture(pointer, qh, *id));
                }
            }
        }
    }
    fn clear_manager(&mut self) {
        for seat in self.seats.values_mut() {
            seat.last = None;
            if let Some(g) = seat.gesture.take() {
                g.destroy();
            }
        }
        if let Some((_, m)) = self.manager.take() {
            if m.version() >= 2 {
                m.release();
            }
        }
    }
}
impl Dispatch<wl_registry::WlRegistry, ()> for State {
    fn event(
        s: &mut Self,
        registry: &wl_registry::WlRegistry,
        event: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "wl_seat" => {
                s.seats.insert(
                    name,
                    Seat {
                        seat: registry.bind(name, version.min(7), qh, name),
                        pointer: None,
                        gesture: None,
                        last: None,
                    },
                );
            }
            wl_registry::Event::Global {
                name,
                interface,
                version,
            } if interface == "zwp_pointer_gestures_v1" && s.manager.is_none() => {
                s.manager = Some((name, registry.bind(name, version.min(3), qh, ())));
                s.bind_gestures(qh);
            }
            wl_registry::Event::GlobalRemove { name } => {
                s.seats.remove(&name);
                if s.manager.as_ref().is_some_and(|(id, _)| *id == name) {
                    s.clear_manager();
                }
            }
            _ => {}
        }
    }
}
impl Dispatch<wl_seat::WlSeat, u32> for State {
    fn event(
        s: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        id: &u32,
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(caps),
        } = event
        {
            let Some(seat) = s.seats.get_mut(id) else {
                return;
            };
            if caps.contains(wl_seat::Capability::Pointer) {
                if seat.pointer.is_none() {
                    seat.pointer = Some(seat.seat.get_pointer(qh, ()));
                }
                s.bind_gestures(qh);
            } else {
                seat.clear_pointer();
            }
        }
    }
}
fn update_scale(last: &mut Option<f64>, scale: f64) -> f64 {
    if let Some(previous) = last.as_mut() {
        if scale.is_finite() && scale > 0.0 {
            return scale / std::mem::replace(previous, scale);
        }
    }
    1.0
}
impl Dispatch<ZwpPointerGesturePinchV1, u32> for State {
    fn event(
        s: &mut Self,
        _: &ZwpPointerGesturePinchV1,
        event: pinch::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(seat) = s.seats.get_mut(id) else {
            return;
        };
        match event {
            pinch::Event::Begin { surface, .. } => {
                seat.last = (surface.id().as_ptr() as usize == s.surface).then_some(1.0);
            }
            pinch::Event::Update { scale, .. } => {
                s.delta *= update_scale(&mut seat.last, scale);
            }
            pinch::Event::End { .. } => {
                seat.last = None;
            }
            _ => {}
        }
    }
}
wayland_client::delegate_noop!(State: ignore WlPointer);
wayland_client::delegate_noop!(State: ignore ZwpPointerGesturesV1);

pub struct Pinch {
    queue: EventQueue<State>,
    conn: Connection,
    state: State,
}
impl Pinch {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let RawDisplayHandle::Wayland(display) = cc.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(window) = cc.window_handle().ok()?.as_raw() else {
            return None;
        };
        // Eframe owns the display and keeps it alive until after App::on_exit.
        let backend = unsafe {
            wayland_client::backend::Backend::from_foreign_display(display.display.as_ptr().cast())
        };
        let conn = Connection::from_backend(backend);
        let queue = conn.new_event_queue();
        conn.display().get_registry(&queue.handle(), ());
        conn.flush().ok()?;
        Some(Self {
            queue,
            conn,
            state: State {
                seats: BTreeMap::new(),
                manager: None,
                surface: window.surface.as_ptr() as usize,
                delta: 1.0,
            },
        })
    }
    pub fn poll(&mut self) -> f32 {
        // Winit reads the shared socket. Only drain events destined for this queue.
        let _ = self.queue.dispatch_pending(&mut self.state);
        let _ = self.conn.flush();
        std::mem::replace(&mut self.state.delta, 1.0) as f32
    }
}
impl Drop for Pinch {
    fn drop(&mut self) {
        self.state.seats.clear();
        self.state.clear_manager();
        let _ = self.conn.flush();
    }
}
#[cfg(test)]
mod tests {
    use super::update_scale;
    #[test]
    fn cumulative_scales_become_incremental_and_ignore_other_surfaces() {
        let mut last = None;
        assert_eq!(update_scale(&mut last, 1.2), 1.0);
        last = Some(1.0);
        for (scale, expected) in [(1.1, 1.1), (1.21, 1.1), (0., 1.), (0.99, 0.99 / 1.21)] {
            assert!((update_scale(&mut last, scale) - expected).abs() < 0.00001);
        }
    }
}
