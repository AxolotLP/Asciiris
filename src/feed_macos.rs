//! OBS offers its camera extension a second stream that takes pictures, reached through CoreMediaIO.
use std::ffi::{c_char, c_void};
use std::ptr::{null, null_mut};

use super::{Plane, nv12};
use crate::convert::Rgb;

type Ref = *mut c_void;

#[repr(C)]
struct Address {
    selector: u32,
    scope: u32,
    element: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Time {
    value: i64,
    scale: i32,
    flags: u32,
    epoch: i64,
}

#[repr(C)]
struct Timing {
    duration: Time,
    presentation: Time,
    decode: Time,
}

const NO_TIME: Time = Time {
    value: 0,
    scale: 0,
    flags: 0,
    epoch: 0,
};

#[link(name = "CoreMediaIO", kind = "framework")]
unsafe extern "C" {
    fn CMIOObjectGetPropertyDataSize(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: *mut u32,
    ) -> i32;
    fn CMIOObjectGetPropertyData(
        object: u32,
        address: *const Address,
        qualifier_size: u32,
        qualifier: *const c_void,
        size: u32,
        used: *mut u32,
        data: *mut c_void,
    ) -> i32;
    fn CMIOStreamCopyBufferQueue(
        stream: u32,
        changed: extern "C" fn(u32, *mut c_void, *mut c_void),
        context: *mut c_void,
        queue: *mut Ref,
    ) -> i32;
    fn CMIODeviceStartStream(device: u32, stream: u32) -> i32;
    fn CMIODeviceStopStream(device: u32, stream: u32) -> i32;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    fn CMVideoFormatDescriptionCreateForImageBuffer(
        allocator: Ref,
        image: Ref,
        description: *mut Ref,
    ) -> i32;
    fn CMSampleBufferCreateForImageBuffer(
        allocator: Ref,
        image: Ref,
        ready: u8,
        make_ready: *const c_void,
        context: *mut c_void,
        description: Ref,
        timing: *const Timing,
        sample: *mut Ref,
    ) -> i32;
    fn CMSimpleQueueEnqueue(queue: Ref, element: *const c_void) -> i32;
    fn CMClockGetHostTimeClock() -> Ref;
    fn CMClockGetTime(clock: Ref) -> Time;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferIOSurfacePropertiesKey: Ref;
    fn CVPixelBufferCreate(
        allocator: Ref,
        width: usize,
        height: usize,
        format: u32,
        attributes: Ref,
        buffer: *mut Ref,
    ) -> i32;
    fn CVPixelBufferLockBaseAddress(buffer: Ref, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: Ref, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddressOfPlane(buffer: Ref, plane: usize) -> *mut u8;
    fn CVPixelBufferGetBytesPerRowOfPlane(buffer: Ref, plane: usize) -> usize;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: c_void;
    static kCFTypeDictionaryValueCallBacks: c_void;
    fn CFDictionaryCreate(
        allocator: Ref,
        keys: *const Ref,
        values: *const Ref,
        count: isize,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> Ref;
    fn CFStringGetCString(string: Ref, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFRelease(object: Ref);
}

/// Everything from Create and Copy functions has to be released once
struct Owned(Ref);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: we own one reference
            unsafe { CFRelease(self.0) }
        }
    }
}

fn check(what: &str, code: i32) -> Result<(), String> {
    match code {
        0 => Ok(()),
        _ => Err(format!("OBS Virtual Camera: {what} ({code})")),
    }
}

fn address(selector: &[u8; 4]) -> Address {
    Address {
        selector: u32::from_be_bytes(*selector),
        scope: u32::from_be_bytes(*b"glob"),
        element: 0,
    }
}

/// List of object numbers
fn list(object: u32, selector: &[u8; 4]) -> Vec<u32> {
    let (address, mut size) = (address(selector), 0);
    // SAFETY: the system writes at most `size` bytes, and that is how much there is
    unsafe {
        if CMIOObjectGetPropertyDataSize(object, &raw const address, 0, null(), &raw mut size) != 0
        {
            return Vec::new();
        }
        let mut ids = vec![0u32; size as usize / 4];
        let (size, mut used) = (ids.len() as u32 * 4, 0);
        let data = ids.as_mut_ptr().cast();
        let r = CMIOObjectGetPropertyData(
            object,
            &raw const address,
            0,
            null(),
            size,
            &raw mut used,
            data,
        );
        ids.truncate(if r == 0 { used as usize / 4 } else { 0 });
        ids
    }
}

fn name(object: u32) -> String {
    const UTF8: u32 = 0x0800_0100;
    let address = address(b"lnam");
    let (mut string, mut used): (Ref, u32) = (null_mut(), 0);
    // SAFETY: the property is a string that we own afterwards
    unsafe {
        let data = (&raw mut string).cast();
        let r = CMIOObjectGetPropertyData(
            object,
            &raw const address,
            0,
            null(),
            size_of::<Ref>() as u32,
            &raw mut used,
            data,
        );
        let string = Owned(string);
        let mut text = [0u8; 256];
        if r != 0
            || string.0.is_null()
            || CFStringGetCString(string.0, text.as_mut_ptr().cast(), 256, UTF8) == 0
        {
            return String::new();
        }
        let end = text.iter().position(|&b| b == 0).unwrap_or(0);
        String::from_utf8_lossy(&text[..end]).into_owned()
    }
}

/// Device and the stream that takes pictures
fn find() -> Option<(u32, u32)> {
    const SYSTEM: u32 = 1;
    let device = list(SYSTEM, b"dev#")
        .into_iter()
        .find(|&d| name(d) == "OBS Virtual Camera")?;
    Some((device, *list(device, b"stm#").get(1)?))
}

pub fn exists() -> bool {
    find().is_some()
}

extern "C" fn changed(_: u32, _: *mut c_void, _: *mut c_void) {}

pub struct Feed {
    device: u32,
    stream: u32,
    queue: Owned,
    attributes: Owned,
    size: (usize, usize),
}

// SAFETY: these objects may be used from any thread, and only one has the Feed
unsafe impl Send for Feed {}

impl Feed {
    pub fn open(size: (usize, usize)) -> Result<Self, String> {
        let (device, stream) = find().ok_or("OBS Virtual Camera: not found")?;
        // SAFETY: all pointers are valid during the calls, results are checked
        unsafe {
            let mut queue = null_mut();
            let r = CMIOStreamCopyBufferQueue(stream, changed, null_mut(), &raw mut queue);
            let queue = Owned(queue);
            check("queue", r)?;
            if queue.0.is_null() {
                return Err("OBS Virtual Camera: queue".into());
            }
            let dictionary = |keys: &[Ref], values: &[Ref]| {
                Owned(CFDictionaryCreate(
                    null_mut(),
                    keys.as_ptr(),
                    values.as_ptr(),
                    keys.len() as isize,
                    &raw const kCFTypeDictionaryKeyCallBacks,
                    &raw const kCFTypeDictionaryValueCallBacks,
                ))
            };
            // Only pictures in an IOSurface can be passed to another process
            let empty = dictionary(&[], &[]);
            let attributes = dictionary(&[kCVPixelBufferIOSurfacePropertiesKey], &[empty.0]);
            check("start", CMIODeviceStartStream(device, stream))?;
            Ok(Self {
                device,
                stream,
                queue,
                attributes,
                size,
            })
        }
    }

    pub fn push(&mut self, im: &Rgb) -> Result<(), String> {
        let (w, h) = self.size;
        if (im.w, im.h) != (w, h) {
            return Ok(());
        }
        const NV12: u32 = u32::from_be_bytes(*b"420v");
        // SAFETY: all pointers are valid during the calls, results are checked. The planes
        // are only used while the buffer is locked.
        unsafe {
            let mut image = null_mut();
            let attributes = self.attributes.0;
            let r = CVPixelBufferCreate(null_mut(), w, h, NV12, attributes, &raw mut image);
            let image = Owned(image);
            check("picture", r)?;
            check("lock", CVPixelBufferLockBaseAddress(image.0, 0))?;
            let plane = |i: usize, lines: usize| {
                let stride = CVPixelBufferGetBytesPerRowOfPlane(image.0, i);
                let start = CVPixelBufferGetBaseAddressOfPlane(image.0, i);
                Plane {
                    data: std::slice::from_raw_parts_mut(start, stride * lines),
                    stride,
                }
            };
            nv12(im, plane(0, h), plane(1, h / 2));
            CVPixelBufferUnlockBaseAddress(image.0, 0);

            let mut description = null_mut();
            let r = CMVideoFormatDescriptionCreateForImageBuffer(
                null_mut(),
                image.0,
                &raw mut description,
            );
            let description = Owned(description);
            check("format", r)?;
            let timing = Timing {
                duration: NO_TIME,
                presentation: CMClockGetTime(CMClockGetHostTimeClock()),
                decode: NO_TIME,
            };
            let mut sample = null_mut();
            let r = CMSampleBufferCreateForImageBuffer(
                null_mut(),
                image.0,
                1,
                null(),
                null_mut(),
                description.0,
                &raw const timing,
                &raw mut sample,
            );
            let sample = Owned(sample);
            check("sample", r)?;
            // The receiver releases the sample. If the queue is full, nobody
            // is watching right now and the picture is dropped
            if CMSimpleQueueEnqueue(self.queue.0, sample.0) == 0 {
                std::mem::forget(sample);
            }
        }
        Ok(())
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        // SAFETY: the stream was started in open
        unsafe {
            CMIODeviceStopStream(self.device, self.stream);
        }
    }
}
