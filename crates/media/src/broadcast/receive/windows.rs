use super::super::loader::Runtime;
use super::{Slot, Source, abi, stream::Connection};
use anyhow::{Result, ensure};
use std::{
    ffi::{CString, c_char},
    ptr::null,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

// Destroy instances on their creating thread, before dropping the runtime lease.
struct Instance {
    raw: abi::Handle,
    destroy: abi::Destroy,
}
impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { (self.destroy)(self.raw) }
    }
}

// The SDK owns each NUL terminated string through the next finder operation.
// Cap the walk even for an unexpectedly long advertisement.
unsafe fn bounded_string(start: *const c_char, limit: usize) -> Option<String> {
    if start.is_null() {
        return None;
    }
    for i in 0..=limit {
        if unsafe { *start.add(i) } == 0 {
            return std::str::from_utf8(unsafe { std::slice::from_raw_parts(start.cast(), i) })
                .ok()
                .map(str::to_owned);
        }
    }
    None
}
pub(super) fn discover(stop: &AtomicBool) -> Result<Vec<Source>> {
    let runtime = Runtime::acquire()?;
    let api = runtime.api();
    let (Some(find), Some(destroy), Some(wait), Some(sources)) =
        (api.find, api.close_finder, api.wait, api.sources)
    else {
        anyhow::bail!("Incomplete NDI discovery interface")
    };
    let options = abi::FindOptions {
        local: false,
        groups: null(),
        extra_ips: null(),
    };
    ensure!(!stop.load(Ordering::Acquire), "Scan cancelled");
    let raw = unsafe { find(&options) };
    ensure!(!raw.is_null(), "Cannot start NDI discovery");
    let _finder = Instance { raw, destroy };
    let start = Instant::now();
    let mut count = 0;
    let mut items = null();
    while start.elapsed() < Duration::from_secs(2) {
        ensure!(!stop.load(Ordering::Acquire), "Scan cancelled");
        // Read the snapshot after each change so wait_for_sources can block again.
        unsafe {
            wait(raw, 100);
            items = sources(raw, &mut count);
        }
    }
    if count == 0 {
        return Ok(Vec::new());
    }
    ensure!(
        !items.is_null() && count <= 512,
        "Invalid or oversized NDI source list"
    );
    let mut list = Vec::new();
    let seen = Instant::now();
    for item in unsafe { std::slice::from_raw_parts(items, count as usize) } {
        let Some(name) = (unsafe { bounded_string(item.name, 253) }) else {
            continue;
        };
        let Some(address) = (unsafe { bounded_string(item.address, 96) }) else {
            continue;
        };
        if let Ok(source) = Source::discovered(&name, &address, seen) {
            list.push(source);
        }
    }
    list.sort_by(|a, b| a.name.cmp(&b.name).then(a.address.cmp(&b.address)));
    list.dedup_by(|a, b| a.name == b.name && a.address == b.address);
    list.truncate(64);
    Ok(list)
}
pub(super) fn receive(source: &Source, stop: &AtomicBool, frames: &Mutex<Slot>) -> Result<()> {
    let runtime = Runtime::acquire()?;
    let api = runtime.api();
    let (Some(create), Some(destroy), Some(capture), Some(release), Some(connected)) = (
        api.receive,
        api.close_receiver,
        api.capture,
        api.release,
        api.connected,
    ) else {
        anyhow::bail!("Incomplete NDI receiver interface")
    };
    let name = CString::new(source.name())?;
    let address = CString::new(source.address().to_string())?;
    let options = abi::ReceiverOptions {
        source: abi::Source {
            name: name.as_ptr(),
            address: address.as_ptr(),
        },
        color: 0,       // NDIlib_recv_color_format_BGRX_BGRA
        bandwidth: 100, // highest
        fields: false,
        name: c"FreeShow GPUI Preview".as_ptr(),
    };
    ensure!(
        !source.expired() && !stop.load(Ordering::Acquire),
        "Selection cancelled or expired"
    );
    let raw = unsafe { create(&options) };
    ensure!(!raw.is_null(), "Cannot open this NDI source");
    let _receiver = Instance { raw, destroy };
    Connection {
        raw,
        capture,
        release,
        connected,
    }
    .pump(stop, frames)
}
