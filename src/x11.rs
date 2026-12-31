//! GPUI 0.2.2 can leave MapNotify and Expose in the XCB queue during
//! synchronous window setup. There is no frame clock until MapNotify.
//! Request an expose if the first frame is still pending after setup.
//! No focus changes or input events, and no activity during steady state.
use gpui::{App, Timer, Window};
use std::{cell::Cell, rc::Rc, time::Duration};
use x11rb::protocol::xproto::{ConnectionExt, EXPOSE_EVENT, EventMask, ExposeEvent};

pub fn ensure_first_frame(window: &mut Window, cx: &App) {
    if std::env::var_os("DISPLAY").is_none() {
        return;
    }
    let pending = Rc::new(Cell::new(true));
    let flag = pending.clone();
    window.on_next_frame(move |_, _| flag.set(false));
    window
        .spawn(cx, async move |cx| {
            Timer::after(Duration::from_millis(250)).await;
            if pending.get() {
                cx.background_executor()
                    .spawn(async move {
                        let _ = request_expose();
                    })
                    .await;
            }
        })
        .detach();
}

fn request_expose() -> anyhow::Result<()> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::AtomEnum;
    let (conn, screen) = x11rb::connect(None)?;
    let root = conn.setup().roots[screen].root;
    let clients = conn.intern_atom(true, b"_NET_CLIENT_LIST")?.reply()?.atom;
    let pid = conn.intern_atom(true, b"_NET_WM_PID")?.reply()?.atom;
    if clients == 0 || pid == 0 {
        return Ok(());
    }
    let windows = conn
        .get_property(false, root, clients, AtomEnum::WINDOW, 0, 4096)?
        .reply()?;
    let requests = windows
        .value32()
        .into_iter()
        .flatten()
        .map(|id| {
            Ok((
                id,
                conn.get_property(false, id, pid, AtomEnum::CARDINAL, 0, 1)?,
            ))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    for (window, cookie) in requests {
        let Ok(prop) = cookie.reply() else { continue };
        if prop.value32().and_then(|mut p| p.next()) != Some(std::process::id()) {
            continue;
        }
        let event = ExposeEvent {
            response_type: EXPOSE_EVENT,
            window,
            ..Default::default()
        };
        conn.send_event(false, window, EventMask::EXPOSURE, event)?
            .check()?;
    }
    Ok(())
}
