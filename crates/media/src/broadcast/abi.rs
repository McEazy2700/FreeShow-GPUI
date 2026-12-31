//! C ABI subset for the documented NDIlib_v5_load interface. No SDK
//! sources or import libraries are linked or distributed with this crate.
use super::{Crop, Request};
use anyhow::{Result, ensure};
use std::ffi::{CString, c_char, c_void};

#[repr(C)]
pub(super) struct Options {
    name: *const c_char,
    groups: *const c_char,
    video_clock: bool,
    audio_clock: bool,
}
#[repr(C)]
pub(super) struct Video {
    width: i32,
    height: i32,
    format: u32,
    rate: i32,
    divisor: i32,
    aspect: f32,
    scan: i32,
    timecode: i64,
    pixels: *mut u8,
    stride: i32,
    metadata: *const c_char,
    timestamp: i64,
}

pub(super) type Handle = *mut c_void;
pub(super) type Init = unsafe extern "C" fn() -> bool;
pub(super) type Shutdown = unsafe extern "C" fn();
pub(super) type Create = unsafe extern "C" fn(*const Options) -> Handle;
pub(super) type Destroy = unsafe extern "C" fn(Handle);
pub(super) type Count = unsafe extern "C" fn(Handle, u32) -> i32;
pub(super) type SendFrame = unsafe extern "C" fn(Handle, *const Video);

#[repr(C)]
pub(super) struct Api {
    pub init: Option<Init>,
    pub shutdown: Option<Shutdown>,
    reserved_a: [*const c_void; 6],
    pub create: Option<Create>,
    pub destroy: Option<Destroy>,
    reserved_b: [*const c_void; 7],
    pub count: Option<Count>,
    reserved_c: [*const c_void; 32],
    pub send: Option<SendFrame>,
}

pub(super) fn options<T>(request: &Request, call: impl FnOnce(&Options) -> T) -> Result<T> {
    let name = CString::new(request.name())?;
    let groups = CString::new(request.groups())?;
    Ok(call(&Options {
        name: name.as_ptr(),
        groups: if request.groups().is_empty() {
            std::ptr::null()
        } else {
            groups.as_ptr()
        },
        video_clock: false,
        audio_clock: false,
    }))
}

pub(super) fn frame(
    crop: Crop,
    data: &mut [u8],
    fps: u32,
    send: impl FnOnce(&Video),
) -> Result<()> {
    ensure!(data.len() == crop.len(), "Incomplete audience frame");
    send(&Video {
        width: crop.width as i32,
        height: crop.height as i32,
        format: u32::from_le_bytes(*b"BGRX"),
        rate: fps as i32,
        divisor: 1,
        aspect: crop.width as f32 / crop.height as f32,
        scan: 1,
        timecode: i64::MAX,
        pixels: data.as_mut_ptr(),
        stride: 4 * crop.width as i32,
        metadata: std::ptr::null(),
        timestamp: 0,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        ffi::CStr,
        mem::{offset_of, size_of},
    };
    #[test]
    fn v5_function_offsets_and_video_v2_layout() {
        let slot = size_of::<Handle>();
        assert_eq!(offset_of!(Api, create), 8 * slot);
        assert_eq!(offset_of!(Api, destroy), 9 * slot);
        assert_eq!(offset_of!(Api, count), 17 * slot);
        assert_eq!(offset_of!(Api, send), 50 * slot);
        if slot == 8 {
            assert_eq!(size_of::<Options>(), 24);
            assert_eq!(size_of::<Video>(), 72);
            assert_eq!(offset_of!(Video, timecode), 32);
            assert_eq!(offset_of!(Video, pixels), 40);
            assert_eq!(offset_of!(Video, stride), 48);
            assert_eq!(offset_of!(Video, metadata), 56);
        }
    }
    #[test]
    fn sender_settings_and_bgrx_bytes_are_borrowed_only_during_call() {
        let request = Request::new("Audience", "", 25).unwrap();
        options(&request, |opts| {
            assert!(opts.groups.is_null() && !opts.video_clock && !opts.audio_clock);
            assert_eq!(unsafe { CStr::from_ptr(opts.name) }.to_bytes(), b"Audience");
        })
        .unwrap();
        let crop = Crop::new([4, 2], [0, 0], [4, 2]).unwrap();
        let mut bytes = vec![1u8; crop.len()];
        frame(crop, &mut bytes, 25, |v| {
            assert_eq!(v.format.to_le_bytes(), *b"BGRX");
            assert_eq!(
                (v.width, v.height, v.stride, v.rate, v.divisor),
                (4, 2, 16, 25, 1)
            );
            assert_eq!(v.timecode, i64::MAX);
            assert_eq!(v.scan, 1);
            assert!(v.metadata.is_null());
        })
        .unwrap();
        assert!(frame(crop, &mut bytes[..5], 25, |_| panic!()).is_err());
    }
}
