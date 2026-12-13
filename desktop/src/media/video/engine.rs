use super::api::{Play, Poll, Sample, Video};
pub(super) use super::api::{Request, Seek};
use async_channel::{Receiver, Sender};
use std::{
    collections::VecDeque,
    ffi::{CString, c_void},
    sync::{Arc, OnceLock},
    time::Instant,
};

#[derive(Clone)]
pub(super) struct Frame {
    pub pixels: image::RgbaImage,
    pub aspect: f32,
    pub pts: u64,
    pub stream_id: Option<u32>,
    pub duration: u64,
    pub clock: Option<(Instant, u64)>,
    pub decoded: u64,
    pub generation: u64,
}

pub(super) enum Output {
    Frame(Frame),
    End(u64),
    Failed,
}

struct Client<'a> {
    requests: Option<Receiver<Request>>,
    output: &'a Sender<Output>,
    cancel: &'a dyn Fn() -> bool,
}

extern "C" fn poll(context: *mut c_void, mode: Poll, dest: *mut Request) -> bool {
    // SAFETY: Client::run keeps this client alive for synchronous callbacks on this worker.
    let client = unsafe { &*context.cast::<Client>() };
    let Some(rx) = &client.requests else {
        return (client.cancel)();
    };
    let request = match mode {
        Poll::Closed => return rx.is_closed(),
        Poll::Empty => return rx.is_empty(),
        Poll::Try => rx.try_recv().ok(),
        Poll::Wait => rx.recv_blocking().ok(),
    };
    if let Some(request) = request {
        // SAFETY: Try and Wait receive a writable request slot from the plugin.
        unsafe { dest.write(request) };
        return true;
    }
    false
}

extern "C" fn emit(context: *mut c_void, sample: *const Sample, generation: u64) -> bool {
    // SAFETY: Client::run owns the callback context for the duration of the plugin call.
    let client = unsafe { &*context.cast::<Client>() };
    // SAFETY: The plugin passes a borrowed sample or null at end of stream.
    let Some(s) = (unsafe { sample.as_ref() }) else {
        return client.output.force_send(Output::End(generation)).is_ok();
    };
    let clock = (s.clock != u64::MAX).then(|| (Instant::now(), s.clock));
    // SAFETY: The plugin checks the mapped length and keeps the frame mapped through this callback.
    let bytes = unsafe { std::slice::from_raw_parts(s.data, s.stride * s.height as usize) };
    let mut pixels = image::RgbaImage::new(s.width, s.height);
    let row = s.width as usize * 4;
    for (src, dst) in bytes
        .chunks_exact(s.stride)
        .zip(pixels.chunks_exact_mut(row))
    {
        dst.copy_from_slice(&src[..row]);
    }
    client
        .output
        .force_send(Output::Frame(Frame {
            pixels,
            clock,
            pts: s.pts,
            stream_id: s.stream.try_into().ok(),
            duration: s.duration,
            decoded: s.decoded,
            aspect: s.aspect,
            generation,
        }))
        .is_ok()
}

impl Client<'_> {
    fn run(&self, uri: &str, pts: u64) -> bool {
        let Some(library) = super::library() else {
            return false;
        };
        let Ok(uri) = CString::new(uri) else {
            return false;
        };
        let video = Video {
            context: std::ptr::from_ref(self).cast_mut().cast(),
            poll,
            emit,
        };
        // SAFETY: The loader verified the shared ABI. The URI and callbacks live until play returns.
        unsafe {
            let Ok(play) = library.get::<Play>(b"tarcs_video_v1") else {
                return false;
            };
            play(uri.as_ptr(), &video, self.requests.is_none(), pts)
        }
    }
}

fn still(uri: &str, pts: u64, cancel: &dyn Fn() -> bool) -> Option<Frame> {
    let (output, rx) = async_channel::bounded(1);
    let client = Client {
        requests: None,
        output: &output,
        cancel,
    };
    if !client.run(uri, pts) {
        return None;
    }
    let Output::Frame(frame) = rx.try_recv().ok()? else {
        return None;
    };
    Some(frame)
}

pub(super) fn png(uri: &str, pts: u64) -> Option<Vec<u8>> {
    let mut frame = still(uri, pts, &|| false)?;
    for pixel in frame.pixels.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    frame
        .pixels
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some(png.into_inner())
}

pub(super) fn start(uri: String) -> (Sender<Request>, Receiver<Output>) {
    let (tx, rx) = async_channel::bounded(1);
    let (send, receive) = async_channel::bounded(1);
    std::thread::spawn(move || {
        let client = Client {
            requests: Some(rx),
            output: &send,
            cancel: &|| false,
        };
        if !client.run(&uri, 0) {
            let _ = send.force_send(Output::Failed);
        }
    });
    (tx, receive)
}

pub(super) async fn poster(uri: String) -> Option<Arc<Frame>> {
    type Job = (String, Sender<Option<Arc<Frame>>>);
    static POSTERS: OnceLock<Sender<Job>> = OnceLock::new();
    let queue = POSTERS.get_or_init(|| {
        let (tx, rx) = async_channel::bounded::<Job>(24);
        // A gallery shares one decoder worker and a small cache of CPU images.
        std::thread::spawn(move || {
            let mut cache: VecDeque<(String, Arc<Frame>)> = VecDeque::new();
            while let Ok((uri, send)) = rx.recv_blocking() {
                if send.is_closed() {
                    continue;
                }
                if let Some((_, frame)) = cache.iter().find(|(key, _)| key == &uri) {
                    let _ = send.try_send(Some(frame.clone()));
                    continue;
                }
                let frame = still(&uri, u64::MAX, &|| send.is_closed()).map(Arc::new);
                if let Some(frame) = &frame {
                    if cache.len() >= 24 {
                        cache.pop_front();
                    }
                    cache.push_back((uri, frame.clone()));
                }
                let _ = send.try_send(frame);
            }
        });
        tx
    });
    let (send, receive) = async_channel::bounded(1);
    queue.send((uri, send)).await.ok()?;
    receive.recv().await.ok().flatten()
}
