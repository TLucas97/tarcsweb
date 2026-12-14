use super::{Pcm, Picture, Result};
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::{
            COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize, StructuredStorage::PROPVARIANT,
        },
    },
    core::{GUID, HSTRING},
};

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

struct Runtime;

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: All reader references are dropped before this worker's runtime.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

pub(super) struct Decoder {
    reader: IMFSourceReader,
    pub(super) duration: u64,
    pub(super) has_audio: bool,
    visible: (u32, u32),
    _runtime: Runtime,
}

impl Decoder {
    pub(super) fn open(uri: &str, audio: bool) -> Result<Self> {
        // SAFETY: The reader, COM apartment and MF session stay on the decoder thread.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
            if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
                CoUninitialize();
                return Err(error.into());
            }
            let runtime = Runtime;
            let mut options = None;
            MFCreateAttributes(&mut options, 1)?;
            let options = options.ok_or("missing source reader attributes")?;
            options.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
            let reader = MFCreateSourceReaderFromURL(&HSTRING::from(uri), &options)?;
            let native = reader.GetNativeMediaType(VIDEO, 0)?;
            let dims = native.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let visible = ((dims >> 32) as u32, dims as u32);
            let video = MFCreateMediaType()?;
            video.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            video.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
            reader.SetCurrentMediaType(VIDEO, None, &video)?;
            let has_audio = audio && reader.GetNativeMediaType(AUDIO, 0).is_ok();
            if has_audio {
                let pcm = MFCreateMediaType()?;
                pcm.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
                pcm.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
                pcm.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
                reader.SetCurrentMediaType(AUDIO, None, &pcm)?;
            } else {
                let _ = reader.SetStreamSelection(AUDIO, false);
            }
            let duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)?;
            Ok(Self {
                reader,
                duration: u64::try_from(&duration)?.saturating_mul(100),
                has_audio,
                visible,
                _runtime: runtime,
            })
        }
    }

    pub(super) fn seek(&mut self, target: u64) -> Result<()> {
        let value = PROPVARIANT::from((target / 100) as i64);
        // SAFETY: GUID_NULL selects 100 ns units. The reader borrows both arguments.
        unsafe { self.reader.SetCurrentPosition(&GUID::zeroed(), &value)? };
        Ok(())
    }

    fn read(&self, stream: u32) -> Result<Option<IMFSample>> {
        loop {
            let mut sample = None;
            let mut flags = 0;
            // SAFETY: The synchronous reader fills the output slots during this call.
            unsafe {
                self.reader.ReadSample(
                    stream,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )?
            };
            if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                return Err("media reader failed".into());
            }
            if sample.is_some() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return Ok(sample);
            }
        }
    }

    fn with_bytes<T>(sample: &IMFSample, copy: impl FnOnce(&[u8]) -> Result<T>) -> Result<T> {
        let mut data = std::ptr::null_mut();
        let mut size = 0;
        // SAFETY: Lock presents contiguous data until Unlock. The callback cannot borrow it afterward.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            buffer.Lock(&mut data, None, Some(&mut size))?;
            let result = copy(std::slice::from_raw_parts(data, size as usize));
            buffer.Unlock()?;
            result
        }
    }

    pub(super) fn video(&mut self) -> Result<Option<Picture>> {
        let Some(sample) = self.read(VIDEO)? else {
            return Ok(None);
        };
        let (width, height) = self.visible;
        // SAFETY: The output type and timing belong to the active reader and sample.
        let (pts, duration, stride, lines) = unsafe {
            let kind = self.reader.GetCurrentMediaType(VIDEO)?;
            let dims = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
            let stride = match kind.GetUINT32(&MF_MT_DEFAULT_STRIDE) {
                Ok(stride) => stride as i32,
                Err(_) => {
                    MFGetStrideForBitmapInfoHeader(MFVideoFormat_RGB32.data1, (dims >> 32) as u32)?
                }
            };
            (
                sample.GetSampleTime()?.max(0) as u64 * 100,
                sample.GetSampleDuration()?.max(1) as u64 * 100,
                stride,
                dims as u32,
            )
        };
        let pixels = Self::with_bytes(&sample, |bytes| {
            let pitch = stride.unsigned_abs() as usize;
            let row = width as usize * 4;
            if row == 0 || height == 0 || pitch < row || bytes.len() < row {
                return Err("invalid RGB32 dimensions".into());
            }
            let lines = (lines as usize).min(1 + (bytes.len() - row) / pitch);
            if lines < height as usize {
                return Err("short RGB32 buffer".into());
            }
            let mut pixels = image::RgbaImage::new(width, height);
            for (y, dest) in pixels.chunks_exact_mut(row).enumerate() {
                let offset = if stride < 0 { lines - y - 1 } else { y } * pitch;
                dest.copy_from_slice(&bytes[offset..offset + row]);
                // RGB32 leaves the high byte undefined. GPUI expects opaque BGRA.
                for alpha in dest[3..].iter_mut().step_by(4) {
                    *alpha = 255;
                }
            }
            Ok(pixels)
        })?;
        Ok(Some(Picture {
            pixels,
            pts,
            duration,
        }))
    }

    pub(super) fn audio(&mut self) -> Result<Option<Pcm>> {
        let Some(sample) = self.read(AUDIO)? else {
            return Ok(None);
        };
        // SAFETY: The reader was configured for interleaved signed 16-bit PCM.
        let (pts, channels, rate) = unsafe {
            let kind = self.reader.GetCurrentMediaType(AUDIO)?;
            (
                sample.GetSampleTime()?.max(0) as u64 * 100,
                u16::try_from(kind.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?)?,
                kind.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
            )
        };
        let samples = Self::with_bytes(&sample, |bytes| {
            Ok(bytes
                .chunks_exact(2)
                .map(|s| i16::from_le_bytes([s[0], s[1]]) as f32 / 32768.)
                .collect())
        })?;
        Ok(Some(Pcm {
            pts,
            channels,
            rate,
            samples,
        }))
    }
}
