//! OBS reads the pictures from shared memory, laid out as in `shared-memory-queue.c` of OBS Studio.
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
    PAGE_READWRITE, UnmapViewOfFile,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CLASSES_ROOT, KEY_READ, RegCloseKey, RegOpenKeyExW,
};
use windows_sys::w;

use super::{Plane, nv12};
use crate::convert::Rgb;

const STARTING: u32 = 1;
const READY: u32 = 2;
const STOPPING: u32 = 3;
/// In front of every picture, begins with its time
const FRAME_HEADER: usize = 32;

#[repr(C)]
struct Header {
    write: AtomicU32,
    read: AtomicU32,
    state: AtomicU32,
    offsets: [u32; 3],
    kind: u32,
    width: u32,
    height: u32,
    /// Time between two pictures in units of 100 ns
    interval: u64,
    reserved: [u32; 8],
}

pub fn exists() -> bool {
    let mut key = null_mut();
    let path = w!("CLSID\\{A3FCE0F5-3493-419F-958A-ABA1250EC20B}");
    // SAFETY: the path ends with a zero, the key is closed once if it was opened
    unsafe {
        let r = RegOpenKeyExW(HKEY_CLASSES_ROOT, path, 0, KEY_READ, &raw mut key);
        if r == ERROR_SUCCESS {
            RegCloseKey(key);
        }
        r == ERROR_SUCCESS
    }
}

pub struct Feed {
    mapping: HANDLE,
    memory: *mut u8,
    offsets: [usize; 3],
    size: (usize, usize),
    start: Instant,
}

// SAFETY: the memory belongs to the process, not to a thread, and only one thread has the Feed
unsafe impl Send for Feed {}

impl Feed {
    pub fn open(size: (usize, usize)) -> Result<Self, String> {
        // A program that has just been watching may need a moment to let go
        for _ in 0..10 {
            if let Some(f) = Self::create(size)? {
                return Ok(f);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        Err("OBS Virtual Camera is already in use. Please stop it in OBS Studio.".into())
    }

    /// None = the shared memory already exists
    fn create((w, h): (usize, usize)) -> Result<Option<Self>, String> {
        let mut end = size_of::<Header>().next_multiple_of(32);
        let offsets = [0; 3].map(|_| {
            let at = end;
            end = (end + FRAME_HEADER + w * h * 3 / 2).next_multiple_of(32);
            at
        });
        // SAFETY: the name ends with a zero, handle and view are checked before use and freed in Drop.
        // The view is as large as requested because the mapping is new.
        unsafe {
            let name = w!("OBSVirtualCamVideo");
            let mapping = CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                null(),
                PAGE_READWRITE,
                0,
                end as u32,
                name,
            );
            let code = GetLastError();
            if mapping.is_null() {
                return Err(format!("OBS Virtual Camera: error {code}"));
            }
            if code == ERROR_ALREADY_EXISTS {
                CloseHandle(mapping);
                return Ok(None);
            }
            let memory = MapViewOfFile(mapping, FILE_MAP_ALL_ACCESS, 0, 0, end).Value;
            if memory.is_null() {
                let code = GetLastError();
                CloseHandle(mapping);
                return Err(format!("OBS Virtual Camera: error {code}"));
            }
            memory.cast::<Header>().write(Header {
                write: 0.into(),
                read: 0.into(),
                state: STARTING.into(),
                offsets: offsets.map(|o| o as u32),
                kind: 0,
                width: w as u32,
                height: h as u32,
                interval: 333_333,
                reserved: [0; 8],
            });
            Ok(Some(Self {
                mapping,
                memory: memory.cast(),
                offsets,
                size: (w, h),
                start: Instant::now(),
            }))
        }
    }

    fn header(&self) -> &Header {
        // SAFETY: written in create, and only the atomic fields change
        unsafe { &*self.memory.cast() }
    }

    pub fn push(&mut self, im: &Rgb) -> Result<(), String> {
        let (w, h) = self.size;
        if (im.w, im.h) != (w, h) {
            return Ok(());
        }
        let next = self.header().write.load(SeqCst).wrapping_add(1);
        self.header().write.store(next, SeqCst);
        let at = self.offsets[next as usize % 3];
        // SAFETY: create has reserved this much behind every offset, and readers
        // use the picture written last, not this one
        let data = unsafe {
            let time = self.start.elapsed().as_nanos() as u64;
            self.memory.add(at).cast::<u64>().write(time);
            std::slice::from_raw_parts_mut(self.memory.add(at + FRAME_HEADER), w * h * 3 / 2)
        };
        let (y, uv) = data.split_at_mut(w * h);
        nv12(
            im,
            Plane { data: y, stride: w },
            Plane {
                data: uv,
                stride: w,
            },
        );
        self.header().read.store(next, SeqCst);
        self.header().state.store(READY, SeqCst);
        Ok(())
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        self.header().state.store(STOPPING, SeqCst);
        // SAFETY: both are valid and freed exactly once
        unsafe {
            UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS {
                Value: self.memory.cast(),
            });
            CloseHandle(self.mapping);
        }
    }
}
