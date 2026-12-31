//! Dropping files onto the window under Wayland. winit does not support that (yet),
//! so a separate event queue listens on the same connection.
use std::ffi::{OsString, c_void};
use std::io::{Read, Write};
use std::os::fd::{AsFd, AsRawFd};
use std::os::unix::{ffi::OsStringExt, net::UnixStream};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use wayland_backend::client::Backend;
use wayland_client::protocol::{
    wl_data_device::{self, WlDataDevice},
    wl_data_device_manager::{DndAction, WlDataDeviceManager},
    wl_data_offer::{self, WlDataOffer},
    wl_registry::{self, WlRegistry},
    wl_seat::WlSeat,
};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, delegate_noop, event_created_child,
};

const MIME: &str = "text/uri-list";

pub enum Event {
    Hover(bool),
    Files(Vec<PathBuf>),
}

type Callback = Arc<dyn Fn(Event) + Send + Sync>;

struct State {
    manager: Option<WlDataDeviceManager>,
    seat: Option<WlSeat>,
    device: Option<WlDataDevice>,
    offer: Option<WlDataOffer>,
    callback: Callback,
}

impl State {
    fn connect(&mut self, qh: &QueueHandle<Self>) {
        if let (None, Some(m), Some(s)) = (&self.device, &self.manager, &self.seat) {
            self.device = Some(m.get_data_device(s, qh, ()));
        }
    }
}

impl Dispatch<WlRegistry, ()> for State {
    fn event(
        st: &mut Self,
        reg: &WlRegistry,
        ev: wl_registry::Event,
        _: &(),
        _: &Connection,
        qh: &QueueHandle<Self>,
    ) {
        if let wl_registry::Event::Global {
            name,
            interface,
            version,
        } = ev
        {
            if interface == WlDataDeviceManager::interface().name && version >= 3 {
                st.manager = Some(reg.bind(name, 3, qh, ()));
            } else if interface == WlSeat::interface().name && st.seat.is_none() {
                st.seat = Some(reg.bind(name, 1, qh, ()));
            }
            st.connect(qh);
        }
    }
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlDataDeviceManager);

type Mimes = Mutex<Vec<String>>;

impl Dispatch<WlDataOffer, Mimes> for State {
    fn event(
        _: &mut Self,
        _: &WlDataOffer,
        ev: wl_data_offer::Event,
        mimes: &Mimes,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_data_offer::Event::Offer { mime_type } = ev {
            mimes.lock().unwrap().push(mime_type);
        }
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    fn event(
        st: &mut Self,
        _: &WlDataDevice,
        ev: wl_data_device::Event,
        _: &(),
        conn: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match ev {
            wl_data_device::Event::Enter {
                serial,
                id: Some(offer),
                ..
            } => {
                let fits = offer
                    .data::<Mimes>()
                    .is_some_and(|m| m.lock().unwrap().iter().any(|m| m == MIME));
                if fits {
                    offer.accept(serial, Some(MIME.into()));
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                    (st.callback)(Event::Hover(true));
                    st.offer = Some(offer);
                } else {
                    offer.accept(serial, None);
                    offer.destroy();
                }
            }
            wl_data_device::Event::Leave => {
                if let Some(o) = st.offer.take() {
                    o.destroy();
                    (st.callback)(Event::Hover(false));
                }
            }
            wl_data_device::Event::Drop => {
                let Some(offer) = st.offer.take() else { return };
                (st.callback)(Event::Hover(false));
                let Ok((mut rx, tx)) = std::io::pipe() else {
                    return;
                };
                offer.receive(MIME.into(), tx.as_fd());
                _ = conn.flush();
                drop(tx);
                let (callback, conn) = (st.callback.clone(), conn.clone());
                // Read in the background so a slow peer blocks nothing
                std::thread::spawn(move || {
                    let mut data = Vec::new();
                    _ = rx.read_to_end(&mut data);
                    offer.finish();
                    offer.destroy();
                    _ = conn.flush();
                    callback(Event::Files(parse(&data)));
                });
            }
            // Clipboard: egui takes care of it
            wl_data_device::Event::Selection { id: Some(offer) } => offer.destroy(),
            _ => {}
        }
    }

    event_created_child!(State, WlDataDevice, [
        wl_data_device::EVT_DATA_OFFER_OPCODE => (WlDataOffer, Mimes::default()),
    ]);
}

fn parse(data: &[u8]) -> Vec<PathBuf> {
    let hex = |b: &[u8]| u8::from_str_radix(std::str::from_utf8(b).ok()?, 16).ok();
    data.split(|&b| b == b'\n' || b == b'\r')
        .filter_map(|l| l.strip_prefix(b"file://"))
        .filter_map(|l| l.get(l.iter().position(|&b| b == b'/')?..))
        .map(|l| {
            let (mut out, mut i) = (Vec::new(), 0);
            while i < l.len() {
                match l.get(i + 1..i + 3).filter(|_| l[i] == b'%').and_then(hex) {
                    Some(b) => {
                        out.push(b);
                        i += 3;
                    }
                    None => {
                        out.push(l[i]);
                        i += 1;
                    }
                }
            }
            PathBuf::from(OsString::from_vec(out))
        })
        .collect()
}

/// Listens in the background until dropped
pub struct Listener {
    stop: UnixStream,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    /// # Safety
    /// `display` must be a valid `wl_display` pointer that outlives the listener.
    pub unsafe fn new(
        display: *mut c_void,
        callback: impl Fn(Event) + Send + Sync + 'static,
    ) -> Option<Self> {
        let (stop, wake) = UnixStream::pair().ok()?;
        // SAFETY: guaranteed by the caller
        let conn =
            Connection::from_backend(unsafe { Backend::from_foreign_display(display.cast()) });
        let thread = std::thread::spawn(move || {
            _ = listen(&conn, &wake, Arc::new(callback));
        });
        Some(Self {
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        _ = self.stop.write_all(b"x");
        if let Some(t) = self.thread.take() {
            _ = t.join();
        }
    }
}

fn listen(
    conn: &Connection,
    wake: &UnixStream,
    callback: Callback,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut queue = conn.new_event_queue();
    conn.display().get_registry(&queue.handle(), ());
    let mut st = State {
        manager: None,
        seat: None,
        device: None,
        offer: None,
        callback,
    };
    loop {
        queue.dispatch_pending(&mut st)?;
        queue.flush()?;
        let Some(guard) = queue.prepare_read() else {
            continue;
        };
        let poll = |fd| libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        let mut fds = [
            poll(guard.connection_fd().as_raw_fd()),
            poll(wake.as_raw_fd()),
        ];
        // SAFETY: fds is valid and both descriptors are open
        let n = unsafe { libc::poll(fds.as_mut_ptr(), 2, -1) };
        if fds[1].revents != 0 {
            break;
        }
        if n > 0 && fds[0].revents != 0 {
            guard.read()?;
        }
    }
    if let Some(d) = st.device {
        // Version 3 has release()
        d.release();
    }
    queue.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uris() {
        let got =
            parse(b"# x\r\nfile:///tmp/a%20b%C3%A4.png\r\nfile://host/c%.mp4\r\nhttp://x/y\r\n");
        assert_eq!(
            got,
            [PathBuf::from("/tmp/a bä.png"), PathBuf::from("/c%.mp4")]
        );
    }
}
