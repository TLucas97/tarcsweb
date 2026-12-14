// Each side uses only its half of the shared ABI.
#![allow(dead_code)]

// Both crates compile this file. Hash signatures as well as layouts before exchanging pointers.
pub const ABI: u64 = {
    let bytes = include_bytes!("api.rs");
    let mut hash = 0xcbf29ce484222325_u64;
    let mut i = 0;
    while i < bytes.len() {
        hash = (hash ^ bytes[i] as u64).wrapping_mul(0x100000001b3);
        i += 1;
    }
    hash
};

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub enum Seek {
    #[default]
    Start,
    Preview(u64),
    Exact(u64),
    Next(u64),
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Request {
    pub size: [i32; 2],
    pub muted: bool,
    pub playing: bool,
    pub looping: bool,
    pub generation: u64,
    pub seek: Seek,
}

use std::ffi::{c_char, c_void};

// All pointers are borrowed only for the duration of the synchronous call.
#[repr(C)]
pub struct Video {
    pub context: *mut c_void,
    pub poll: extern "C" fn(*mut c_void, Poll, *mut Request) -> bool,
    pub emit: extern "C" fn(*mut c_void, *const Sample, u64) -> bool,
}

#[repr(C)]
pub enum Poll {
    Wait,
    Try,
    Closed,
    Empty,
}

#[repr(C)]
pub struct Sample {
    pub data: *const u8,
    pub stride: usize,
    pub width: u32,
    pub height: u32,
    pub aspect: f32,
    pub pts: u64,
    pub stream: i32,
    pub duration: u64,
    pub clock: u64,
    pub decoded: u64,
}

pub type Play = unsafe extern "C" fn(*const c_char, &Video, bool, u64) -> bool;
