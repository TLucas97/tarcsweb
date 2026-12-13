use super::{Pcm, Picture, Result};
use std::ffi::{CString, c_char, c_void};
use std::ptr::{NonNull, null_mut};

type Id = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Time {
    value: i64,
    scale: i32,
    flags: u32,
    epoch: i64,
}

impl Time {
    fn nanos(self) -> u64 {
        if self.scale <= 0 {
            return 0;
        }
        (self.value.max(0) as u128 * 1_000_000_000 / self.scale as u128) as u64
    }
}

#[repr(C)]
struct Range {
    start: Time,
    duration: Time,
}

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_getClass(name: *const c_char) -> Id;
    fn sel_registerName(name: *const c_char) -> Id;
    fn objc_msgSend();
    fn objc_retain(object: Id) -> Id;
    fn objc_release(object: Id);
}

#[link(name = "AVFoundation", kind = "framework")]
unsafe extern "C" {
    static AVMediaTypeVideo: Id;
    static AVMediaTypeAudio: Id;
    static AVFormatIDKey: Id;
    static AVLinearPCMBitDepthKey: Id;
    static AVLinearPCMIsFloatKey: Id;
    static AVNumberOfChannelsKey: Id;
    static AVSampleRateKey: Id;
}

#[link(name = "CoreMedia", kind = "framework")]
unsafe extern "C" {
    static kCMTimePositiveInfinity: Time;
    fn CMSampleBufferGetPresentationTimeStamp(sample: Id) -> Time;
    fn CMSampleBufferGetDuration(sample: Id) -> Time;
    fn CMSampleBufferGetImageBuffer(sample: Id) -> Id;
    fn CMSampleBufferGetDataBuffer(sample: Id) -> Id;
    fn CMBlockBufferGetDataLength(buffer: Id) -> usize;
    fn CMBlockBufferCopyDataBytes(buffer: Id, offset: usize, size: usize, dest: Id) -> i32;
}

#[link(name = "CoreVideo", kind = "framework")]
unsafe extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: Id;
    fn CVPixelBufferLockBaseAddress(buffer: Id, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: Id, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(buffer: Id) -> *const u8;
    fn CVPixelBufferGetBytesPerRow(buffer: Id) -> usize;
    fn CVPixelBufferGetWidth(buffer: Id) -> usize;
    fn CVPixelBufferGetHeight(buffer: Id) -> usize;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: Id);
}

// objc_msgSend uses each selector's exact argument and return ABI, including structures.
macro_rules! send {
    ($object:expr, $selector:expr $(, $ty:ty => $arg:expr)* ; $ret:ty) => {{
        let call = std::mem::transmute::<unsafe extern "C" fn(), unsafe extern "C" fn(Id, Id $(, $ty)*) -> $ret>(objc_msgSend);
        call($object, sel_registerName($selector.as_ptr()) $(, $arg)*)
    }};
}

struct Pool(Id);
impl Pool {
    fn new() -> Self {
        // SAFETY: Each decoder call drains its pool on the same worker thread.
        unsafe { Self(send!(objc_getClass(c"NSAutoreleasePool".as_ptr()), c"new"; Id)) }
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        // SAFETY: This pool was created by new and has not been drained.
        unsafe { send!(self.0, c"drain"; ()) }
    }
}

struct Owned(Id);
impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: Each Owned holds one retain on a Foundation object.
        unsafe { objc_release(self.0) }
    }
}

struct Buffer(NonNull<c_void>);
impl Drop for Buffer {
    fn drop(&mut self) {
        // SAFETY: copyNextSampleBuffer transfers one reference.
        unsafe { CFRelease(self.0.as_ptr()) }
    }
}

pub(super) struct Decoder {
    asset: Owned,
    reader: Owned,
    images: Id,
    sound: Id,
    pub(super) duration: u64,
    pub(super) has_audio: bool,
}

impl Decoder {
    pub(super) fn open(uri: &str, audio: bool) -> Result<Self> {
        let _pool = Pool::new();
        let uri = CString::new(uri)?;
        // SAFETY: URL and asset creation use autoreleased objects. The decoder retains the asset.
        unsafe {
            let string = objc_getClass(c"NSString".as_ptr());
            let text = send!(string, c"stringWithUTF8String:", *const c_char => uri.as_ptr(); Id);
            let url = send!(objc_getClass(c"NSURL".as_ptr()), c"URLWithString:", Id => text; Id);
            if url.is_null() {
                return Err("invalid video URL".into());
            }
            let asset = send!(objc_getClass(c"AVURLAsset".as_ptr()), c"URLAssetWithURL:options:", Id => url, Id => null_mut(); Id);
            if asset.is_null() {
                return Err("cannot open asset".into());
            }
            // NSValue avoids architecture-specific struct return conventions for CMTime.
            let key =
                send!(string, c"stringWithUTF8String:", *const c_char => c"duration".as_ptr(); Id);
            let value = send!(asset, c"valueForKey:", Id => key; Id);
            let mut duration = Time::default();
            send!(value, c"getValue:size:", *mut Time => &mut duration, usize => size_of::<Time>(); ());
            let mut decoder = Self {
                asset: Owned(objc_retain(asset)),
                reader: Owned(null_mut()),
                images: null_mut(),
                sound: null_mut(),
                duration: duration.nanos(),
                has_audio: audio,
            };
            decoder.seek(0)?;
            Ok(decoder)
        }
    }

    pub(super) fn seek(&mut self, target: u64) -> Result<()> {
        let _pool = Pool::new();
        // SAFETY: The reader retains added outputs and owns their lifetime through the next seek.
        unsafe {
            send!(self.reader.0, c"cancelReading"; ());
            let reader = send!(objc_getClass(c"AVAssetReader".as_ptr()), c"assetReaderWithAsset:error:",
                Id => self.asset.0, *mut Id => null_mut(); Id);
            if reader.is_null() {
                return Err("cannot create asset reader".into());
            }
            self.reader = Owned(objc_retain(reader));
            let range = Range {
                start: Time {
                    value: target.saturating_sub(500_000_000) as i64,
                    scale: 1_000_000_000,
                    flags: 1,
                    epoch: 0,
                },
                duration: kCMTimePositiveInfinity,
            };
            send!(reader, c"setTimeRange:", Range => range; ());
            let number = |n: u32| send!(objc_getClass(c"NSNumber".as_ptr()), c"numberWithUnsignedInt:", u32 => n; Id);
            let output = |kind: Id, keys: &[Id], values: &[Id]| -> Result<Id> {
                let tracks = send!(self.asset.0, c"tracksWithMediaType:", Id => kind; Id);
                let track = send!(tracks, c"firstObject"; Id);
                if track.is_null() {
                    return Ok(null_mut());
                }
                let settings = send!(objc_getClass(c"NSDictionary".as_ptr()), c"dictionaryWithObjects:forKeys:count:",
                    *const Id => values.as_ptr(), *const Id => keys.as_ptr(), usize => keys.len(); Id);
                let out = send!(objc_getClass(c"AVAssetReaderTrackOutput".as_ptr()), c"assetReaderTrackOutputWithTrack:outputSettings:",
                    Id => track, Id => settings; Id);
                if out.is_null() || !send!(reader, c"canAddOutput:", Id => out; bool) {
                    return Err("unsupported asset output".into());
                }
                send!(reader, c"addOutput:", Id => out; ());
                Ok(out)
            };
            self.images = output(
                AVMediaTypeVideo,
                &[kCVPixelBufferPixelFormatTypeKey],
                &[number(u32::from_be_bytes(*b"BGRA"))],
            )?;
            if self.images.is_null() {
                return Err("missing video track".into());
            }
            if self.has_audio {
                self.sound = output(
                    AVMediaTypeAudio,
                    &[
                        AVFormatIDKey,
                        AVLinearPCMBitDepthKey,
                        AVLinearPCMIsFloatKey,
                        AVNumberOfChannelsKey,
                        AVSampleRateKey,
                    ],
                    &[
                        number(u32::from_be_bytes(*b"lpcm")),
                        number(32),
                        number(1),
                        number(2),
                        number(48000),
                    ],
                )?;
                self.has_audio = !self.sound.is_null();
            }
            if !send!(reader, c"startReading"; bool) {
                return Err("cannot start asset reader".into());
            }
        }
        Ok(())
    }

    fn sample(&self, output: Id) -> Result<Option<Buffer>> {
        // SAFETY: The caller uses only outputs retained by the currently active reader.
        unsafe {
            let sample = send!(output, c"copyNextSampleBuffer"; Id);
            if sample.is_null() && send!(self.reader.0, c"status"; isize) == 3 {
                return Err("asset reader failed".into());
            }
            Ok(NonNull::new(sample).map(Buffer))
        }
    }

    pub(super) fn video(&mut self) -> Result<Option<Picture>> {
        let _pool = Pool::new();
        let Some(sample) = self.sample(self.images)? else {
            return Ok(None);
        };
        // SAFETY: The BGRA image is borrowed from the sample and copied while locked read-only.
        unsafe {
            let raw = sample.0.as_ptr();
            let buffer = CMSampleBufferGetImageBuffer(raw);
            if buffer.is_null() || CVPixelBufferLockBaseAddress(buffer, 1) != 0 {
                return Err("cannot lock video frame".into());
            }
            let width = CVPixelBufferGetWidth(buffer);
            let height = CVPixelBufferGetHeight(buffer);
            let stride = CVPixelBufferGetBytesPerRow(buffer);
            let data = CVPixelBufferGetBaseAddress(buffer);
            let mut pixels = image::RgbaImage::new(width as u32, height as u32);
            for (y, row) in pixels.chunks_exact_mut(width * 4).enumerate() {
                row.copy_from_slice(std::slice::from_raw_parts(data.add(y * stride), width * 4));
            }
            CVPixelBufferUnlockBaseAddress(buffer, 1);
            Ok(Some(Picture {
                pixels,
                pts: CMSampleBufferGetPresentationTimeStamp(raw).nanos(),
                duration: CMSampleBufferGetDuration(raw).nanos().max(1),
            }))
        }
    }

    pub(super) fn audio(&mut self) -> Result<Option<Pcm>> {
        let _pool = Pool::new();
        let Some(sample) = self.sample(self.sound)? else {
            return Ok(None);
        };
        // SAFETY: AVAssetReader provides packed Float32 stereo, copied into a sized allocation.
        unsafe {
            let raw = sample.0.as_ptr();
            let data = CMSampleBufferGetDataBuffer(raw);
            if data.is_null() {
                return Err("missing audio buffer".into());
            }
            let size = CMBlockBufferGetDataLength(data);
            let mut samples = vec![0f32; size / 4];
            if !size.is_multiple_of(8)
                || CMBlockBufferCopyDataBytes(data, 0, size, samples.as_mut_ptr().cast()) != 0
            {
                return Err("invalid audio buffer".into());
            }
            Ok(Some(Pcm {
                pts: CMSampleBufferGetPresentationTimeStamp(raw).nanos(),
                channels: 2,
                rate: 48000,
                samples,
            }))
        }
    }
}
