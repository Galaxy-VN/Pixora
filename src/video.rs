//! Video through Windows Media Foundation: probing, thumbnails and a player whose frames are
//! cropped and scaled on the GPU, so only the visible, window-sized picture ever reaches RAM.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow, bail};
use image::{DynamicImage, RgbaImage};
use windows::Win32::Foundation::{HMODULE, RECT, RPC_E_CHANGED_MODE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION,
    D3D11_TEXTURE2D_DESC, D3D11_USAGE, D3D11_USAGE_DEFAULT, D3D11_USAGE_STAGING, D3D11CreateDevice,
    ID3D11Device, ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};
use windows::Win32::Media::MediaFoundation::{
    CLSID_MFMediaEngineClassFactory, IMF2DBuffer, IMFAttributes, IMFMediaEngine,
    IMFMediaEngineClassFactory, IMFMediaEngineEx, IMFMediaEngineNotify, IMFMediaEngineNotify_Impl,
    IMFSourceReader, MF_E_INVALIDMEDIATYPE, MF_E_INVALIDSTREAMNUMBER, MF_E_TOPO_CODEC_NOT_FOUND,
    MF_MEDIA_ENGINE_AUDIOONLY, MF_MEDIA_ENGINE_CALLBACK, MF_MEDIA_ENGINE_DXGI_MANAGER,
    MF_MEDIA_ENGINE_ERR_DECODE, MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED,
    MF_MEDIA_ENGINE_EVENT_CANPLAY, MF_MEDIA_ENGINE_EVENT_ERROR,
    MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA, MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
    MF_MT_DEFAULT_STRIDE, MF_MT_FRAME_RATE, MF_MT_FRAME_SIZE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_MT_VIDEO_ROTATION, MF_PD_DURATION, MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READER_FIRST_AUDIO_STREAM,
    MF_SOURCE_READER_FIRST_VIDEO_STREAM, MF_SOURCE_READER_MEDIASOURCE,
    MF_SOURCE_READERF_ENDOFSTREAM, MF_VERSION, MFARGB, MFAudioFormat_AAC, MFAudioFormat_MP3,
    MFAudioFormat_Opus, MFCreateAttributes, MFCreateDXGIDeviceManager, MFCreateMediaType,
    MFCreateSourceReaderFromURL, MFMediaType_Audio, MFMediaType_Video, MFSTARTUP_FULL, MFShutdown,
    MFStartup, MFVideoFormat_AV1, MFVideoFormat_H264, MFVideoFormat_HEVC, MFVideoFormat_RGB32,
    MFVideoFormat_VP80, MFVideoFormat_VP90, MFVideoNormalizedRect,
};
use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{BSTR, GUID, HSTRING, Interface, implement};

pub(crate) const VIDEO_STREAM: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
pub(crate) const AUDIO_STREAM: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;

/// Keeps COM and Media Foundation started for the current thread.
pub(crate) struct MfGuard {
    uninit: bool,
}

pub(crate) fn mf_init() -> Result<MfGuard> {
    // SAFETY: plain COM/MF initialisation; every success is paired with the guard's Drop.
    unsafe {
        let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
        let uninit = if hr == RPC_E_CHANGED_MODE {
            false
        } else {
            hr.ok()?;
            true
        };
        if let Err(error) = MFStartup(MF_VERSION, MFSTARTUP_FULL) {
            if uninit {
                CoUninitialize();
            }
            return Err(error.into());
        }
        Ok(MfGuard { uninit })
    }
}

impl Drop for MfGuard {
    fn drop(&mut self) {
        // SAFETY: balances the calls made in `mf_init`.
        unsafe {
            let _ = MFShutdown();
            if self.uninit {
                CoUninitialize();
            }
        }
    }
}

pub(crate) fn attributes(capacity: u32) -> Result<IMFAttributes> {
    let mut attributes = None;
    // SAFETY: out-pointer to a local.
    unsafe { MFCreateAttributes(&mut attributes, capacity)? };
    attributes.ok_or_else(|| anyhow!("Media Foundation returned no attributes"))
}

pub(crate) fn unpack(value: u64) -> (u32, u32) {
    ((value >> 32) as u32, value as u32)
}

pub(crate) fn pack(high: u32, low: u32) -> u64 {
    (u64::from(high) << 32) | u64::from(low)
}

fn codec_name(subtype: GUID) -> &'static str {
    if subtype == MFVideoFormat_H264 {
        "H.264"
    } else if subtype == MFVideoFormat_HEVC {
        "HEVC"
    } else if subtype == MFVideoFormat_VP90 {
        "VP9"
    } else if subtype == MFVideoFormat_VP80 {
        "VP8"
    } else if subtype == MFVideoFormat_AV1 {
        "AV1"
    } else if subtype == MFAudioFormat_AAC {
        "AAC"
    } else if subtype == MFAudioFormat_Opus {
        "Opus"
    } else if subtype == MFAudioFormat_MP3 {
        "MP3"
    } else {
        "Other"
    }
}

/// What to tell the user when Windows cannot decode a codec.
pub fn codec_error(codec: &str) -> String {
    let package = match codec {
        "HEVC" => Some(("HEVC (H.265)", "HEVC Video Extensions")),
        "VP9" => Some(("VP9", "VP9 Video Extensions")),
        "AV1" => Some(("AV1", "AV1 Video Extension")),
        _ => None,
    };
    match package {
        Some((name, store)) => format!(
            "This video uses {name}. Install \"{store}\" from the Microsoft Store to play it."
        ),
        None => format!("Windows has no decoder for this video's format ({codec})."),
    }
}

pub fn format_time(seconds: f64) -> String {
    if !seconds.is_finite() || seconds < 0.0 {
        return "00:00".into();
    }
    let total = seconds as u64;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes:02}:{seconds:02}")
    }
}

#[derive(Debug)]
pub struct Probe {
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub video_codec: &'static str,
    pub frame_rate: Option<f64>,
    pub audio_codec: Option<&'static str>,
    /// Clockwise degrees the picture must be turned to display upright.
    pub rotation: u32,
}

impl Probe {
    /// Size as displayed, after rotation.
    pub fn display_size(&self) -> (u32, u32) {
        if matches!(self.rotation, 90 | 270) {
            (self.height, self.width)
        } else {
            (self.width, self.height)
        }
    }
}

/// Media Foundation reads a `\\?\` prefix as a network path, so hand it the plain form.
pub(crate) fn mf_url(path: &Path) -> HSTRING {
    HSTRING::from(crate::app::display_path(path))
}

pub(crate) fn open_reader(
    path: &Path,
    attributes: Option<&IMFAttributes>,
) -> Result<IMFSourceReader> {
    // SAFETY: the HSTRING outlives the call.
    Ok(unsafe { MFCreateSourceReaderFromURL(&mf_url(path), attributes)? })
}

/// Stream indices of every track of one kind (`MFMediaType_Audio`, …), in file order. Source
/// Reader indices are positions in the presentation descriptor, the same indices
/// `IMFMediaEngineEx` stream selection uses.
pub(crate) fn streams(reader: &IMFSourceReader, kind: GUID) -> Vec<u32> {
    let mut found = Vec::new();
    // SAFETY: read-only queries on the live reader.
    unsafe {
        for index in 0..64 {
            match reader.GetNativeMediaType(index, 0) {
                Ok(media) => {
                    if media
                        .GetGUID(&MF_MT_MAJOR_TYPE)
                        .is_ok_and(|major| major == kind)
                    {
                        found.push(index);
                    }
                }
                Err(error) if error.code() == MF_E_INVALIDSTREAMNUMBER => break,
                Err(_) => {}
            }
        }
    }
    found
}

pub fn probe(path: &Path) -> Result<Probe> {
    let _mf = mf_init()?;
    let reader = open_reader(path, None)?;
    // SAFETY: all calls are on live COM objects owned by this function.
    unsafe {
        let video = reader
            .GetNativeMediaType(VIDEO_STREAM, 0)
            .map_err(|_| anyhow!("No video track"))?;
        let (width, height) = unpack(video.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let frame_rate = video
            .GetUINT64(&MF_MT_FRAME_RATE)
            .ok()
            .map(unpack)
            .and_then(|(numerator, denominator)| {
                (numerator != 0 && denominator != 0)
                    .then(|| f64::from(numerator) / f64::from(denominator))
            });
        let audio_codec = reader
            .GetNativeMediaType(AUDIO_STREAM, 0)
            .ok()
            .and_then(|audio| audio.GetGUID(&MF_MT_SUBTYPE).ok())
            .map(codec_name);
        let duration = reader
            .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
            .ok()
            .and_then(|value| u64::try_from(&value).ok())
            .map_or(0.0, |hns| hns as f64 / 1e7);
        Ok(Probe {
            width,
            height,
            duration,
            video_codec: codec_name(video.GetGUID(&MF_MT_SUBTYPE)?),
            frame_rate,
            audio_codec,
            rotation: video.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0),
        })
    }
}

pub fn dimensions(path: &Path) -> Result<(u32, u32)> {
    Ok(probe(path)?.display_size())
}

fn even(value: f64) -> u32 {
    (((value / 2.0).round() as u32) * 2).max(2)
}

/// Decodes one RGB32 frame near `seek` seconds; `size` asks the reader to scale on the way out.
fn read_frame(path: &Path, size: Option<(u32, u32)>, seek: f64) -> Result<RgbaImage> {
    let attributes = attributes(1)?;
    // SAFETY: all calls are on live COM objects owned by this function; the buffer is locked while
    // its rows are copied and unlocked before it is released.
    unsafe {
        let key = if size.is_some() {
            &MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING
        } else {
            &MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING
        };
        attributes.SetUINT32(key, 1)?;
        let reader = open_reader(path, Some(&attributes))?;
        reader.SetStreamSelection(
            windows::Win32::Media::MediaFoundation::MF_SOURCE_READER_ALL_STREAMS.0 as u32,
            false,
        )?;
        reader.SetStreamSelection(VIDEO_STREAM, true)?;

        let wanted = MFCreateMediaType()?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        if let Some((width, height)) = size {
            wanted.SetUINT64(&MF_MT_FRAME_SIZE, pack(width, height))?;
        }
        reader.SetCurrentMediaType(VIDEO_STREAM, None, &wanted)?;
        let current = reader.GetCurrentMediaType(VIDEO_STREAM)?;
        let (width, height) = unpack(current.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let stride = current
            .GetUINT32(&MF_MT_DEFAULT_STRIDE)
            .map_or(width as i32 * 4, |stride| stride as i32);

        if seek > 0.0 {
            reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from((seek * 1e7) as i64))?;
        }
        let mut sample = None;
        for _ in 0..240 {
            let mut flags = 0u32;
            reader.ReadSample(
                VIDEO_STREAM,
                0,
                None,
                Some(&mut flags),
                None,
                Some(&mut sample),
            )?;
            if sample.is_some() || flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        let sample = sample.ok_or_else(|| anyhow!("No frames"))?;
        let buffer = sample.ConvertToContiguousBuffer()?;

        let mut rows = Vec::with_capacity(width as usize * height as usize * 4);
        let mut push_row = |row: &[u8]| {
            for pixel in row.as_chunks::<4>().0 {
                rows.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 255]);
            }
        };
        let row_len = width as usize * 4;
        if let Ok(flat) = buffer.cast::<IMF2DBuffer>() {
            let mut first = std::ptr::null_mut();
            let mut pitch = 0i32;
            flat.Lock2D(&mut first, &mut pitch)?;
            for y in 0..height as isize {
                push_row(std::slice::from_raw_parts(
                    first.offset(y * pitch as isize),
                    row_len,
                ));
            }
            flat.Unlock2D()?;
        } else {
            let mut data = std::ptr::null_mut();
            buffer.Lock(&mut data, None, None)?;
            let pitch = stride.unsigned_abs() as isize;
            for y in 0..height as isize {
                let line = if stride < 0 {
                    height as isize - 1 - y
                } else {
                    y
                };
                push_row(std::slice::from_raw_parts(
                    data.offset(line * pitch),
                    row_len,
                ));
            }
            buffer.Unlock()?;
        }
        let image = RgbaImage::from_raw(width, height, rows).ok_or_else(|| anyhow!("Bad frame"))?;
        Ok(image)
    }
}

pub fn thumbnail(path: &Path, max_side: u32) -> Result<DynamicImage> {
    let _mf = mf_init()?;
    let probe = probe(path)?;
    let seek = if probe.duration > 0.0 {
        (probe.duration * 0.1).min(3.0)
    } else {
        0.0
    };
    // With a requested size the reader's video processor also applies the rotation, so the size
    // is asked for as displayed; the unscaled fallback returns the coded orientation.
    let (display_width, display_height) = probe.display_size();
    let scale = (f64::from(max_side) / f64::from(display_width.max(display_height))).min(1.0);
    let scaled = (
        even(f64::from(display_width) * scale),
        even(f64::from(display_height) * scale),
    );

    let unsupported = |error: &anyhow::Error| {
        error
            .downcast_ref::<windows::core::Error>()
            .is_some_and(|error| {
                error.code() == MF_E_TOPO_CODEC_NOT_FOUND || error.code() == MF_E_INVALIDMEDIATYPE
            })
    };
    if let Ok(image) = read_frame(path, Some(scaled), seek) {
        return Ok(DynamicImage::ImageRgba8(image));
    }
    let image = match read_frame(path, None, seek) {
        Ok(image) => DynamicImage::ImageRgba8(image),
        Err(error) if unsupported(&error) => bail!(codec_error(probe.video_codec)),
        Err(error) => return Err(error),
    };
    Ok(match probe.rotation {
        90 => image.rotate90(),
        180 => image.rotate180(),
        270 => image.rotate270(),
        _ => image,
    }
    .thumbnail(max_side, max_side))
}

// ---- Player ----

/// The part of the picture to render: `src` is left, top, right, bottom in 0..=1 of the video, and
/// `width` × `height` the pixels to produce.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct VideoView {
    pub src: [f32; 4],
    pub width: u32,
    pub height: u32,
}

/// A BGRA frame, already cropped and scaled to the view that was requested.
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Default, PartialEq)]
pub struct PlayerStatus {
    pub loaded: bool,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub position: f64,
    pub paused: bool,
    pub ended: bool,
    pub has_audio: bool,
    /// Audio tracks that play: the main one plus every extra engine; 0 without audio.
    pub audio_tracks: usize,
    pub error: Option<String>,
}

#[derive(Clone)]
pub struct PlayerSettings {
    pub autoplay: bool,
    pub volume: f64,
    pub muted: bool,
    pub looping: bool,
    /// Gain of audio track k, 0..=1, with the track's mute already applied; missing means 1.
    pub track_gains: Vec<f64>,
}

impl PlayerSettings {
    fn gain(&self, track: usize) -> f64 {
        self.track_gains.get(track).copied().unwrap_or(1.0)
    }
}

enum Command {
    Play,
    Pause,
    Seek(f64),
    Step(bool),
    Volume(f64),
    TrackVolume(usize, f64),
    Muted(bool),
    Looping(bool),
    View(VideoView),
    Grab(PathBuf),
    Shutdown,
}

type Events = Arc<Mutex<Vec<(u32, usize)>>>;

#[derive(Default)]
struct Shared {
    status: Mutex<PlayerStatus>,
    frame: Mutex<Option<VideoFrame>>,
    grab: Mutex<Option<Result<PathBuf, String>>>,
    events: Events,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Notes playback trouble in `video.log` beside the settings, so a freeze on another machine can be
/// explained afterwards. Never pass file names or paths.
pub(crate) fn log_line(text: &str) {
    // Tests must not write into the user's data folder.
    #[cfg(test)]
    eprintln!("video.log: {text}");
    #[cfg(not(test))]
    {
        use std::io::Write;
        let path = crate::marks::store_path().with_file_name("video.log");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let full = std::fs::metadata(&path).is_ok_and(|file| file.len() > 256 * 1024);
        let file = std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(!full)
            .truncate(full)
            .open(&path);
        if let Ok(mut file) = file {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default();
            // Logging must never affect playback.
            let _ = writeln!(file, "{:.3} {text}", now.as_secs_f64());
        }
    }
}

fn adapter_name(device: &ID3D11Device) -> String {
    // SAFETY: read-only queries on the live device and its adapter.
    let desc = unsafe {
        device
            .cast::<IDXGIDevice>()
            .and_then(|dxgi| dxgi.GetAdapter())
            .and_then(|adapter| adapter.GetDesc())
    };
    desc.map_or_else(
        |_| "unknown adapter".into(),
        |desc| {
            String::from_utf16_lossy(&desc.Description)
                .trim_end_matches('\0')
                .to_owned()
        },
    )
}

pub struct Player {
    commands: mpsc::Sender<Command>,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    pub fn open(path: PathBuf, settings: PlayerSettings) -> Player {
        let (commands, receiver) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let worker_shared = shared.clone();
        let thread = std::thread::Builder::new()
            .name("pixora-video".into())
            .spawn(move || {
                if let Err(error) = work(&path, &settings, &receiver, &worker_shared) {
                    let error = format!("{error:#}");
                    log_line(&format!("stopped: {error}"));
                    lock(&worker_shared.status).error = Some(error);
                }
            })
            .ok();
        if thread.is_none() {
            lock(&shared.status).error = Some("Could not start the video player".into());
        }
        Player {
            commands,
            shared,
            thread,
        }
    }

    // A send fails only after the worker stopped on an error, which the status already reports.
    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    pub fn play(&self) {
        self.send(Command::Play);
    }

    pub fn pause(&self) {
        self.send(Command::Pause);
    }

    pub fn seek(&self, seconds: f64) {
        self.send(Command::Seek(seconds));
    }

    pub fn step(&self, forward: bool) {
        self.send(Command::Step(forward));
    }

    pub fn set_volume(&self, volume: f64) {
        self.send(Command::Volume(volume));
    }

    pub fn set_track_volume(&self, track: usize, gain: f64) {
        self.send(Command::TrackVolume(track, gain));
    }

    pub fn set_muted(&self, muted: bool) {
        self.send(Command::Muted(muted));
    }

    pub fn set_looping(&self, looping: bool) {
        self.send(Command::Looping(looping));
    }

    pub fn set_view(&self, view: VideoView) {
        self.send(Command::View(view));
    }

    pub fn grab(&self, output: PathBuf) {
        self.send(Command::Grab(output));
    }

    pub fn status(&self) -> PlayerStatus {
        lock(&self.shared.status).clone()
    }

    pub fn take_frame(&self) -> Option<VideoFrame> {
        lock(&self.shared.frame).take()
    }

    pub fn take_grab(&self) -> Option<Result<PathBuf, String>> {
        lock(&self.shared.grab).take()
    }
}

impl Player {
    /// Stops the player and waits for its thread, so the file is closed on return (needed before
    /// the file is recycled; shutting the engine down takes a few hundred ms).
    pub fn close(mut self) {
        self.send(Command::Shutdown);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Player {
    /// Lets the worker finish shutting down in the background, so switching videos does not stall.
    fn drop(&mut self) {
        self.send(Command::Shutdown);
    }
}

#[implement(IMFMediaEngineNotify)]
struct Notify {
    events: Events,
}

impl IMFMediaEngineNotify_Impl for Notify_Impl {
    fn EventNotify(&self, event: u32, param1: usize, _param2: u32) -> windows::core::Result<()> {
        lock(&self.events).push((event, param1));
        Ok(())
    }
}

/// An audio-only Media Engine that plays one more audio track of the same file.
struct Extra {
    engine: IMFMediaEngine,
    extended: IMFMediaEngineEx,
    stream: u32,
    events: Events,
    ready: bool,
    selected: bool,
    failed: bool,
    last_resync: Instant,
}

fn open_extra(
    factory: &IMFMediaEngineClassFactory,
    source: &BSTR,
    stream: u32,
    volume: f64,
    settings: &PlayerSettings,
) -> Result<Extra> {
    let events = Events::default();
    let notify: IMFMediaEngineNotify = Notify {
        events: events.clone(),
    }
    .into();
    let attributes = attributes(1)?;
    // SAFETY: calls on fresh COM objects owned here; `work` shuts the engine down.
    unsafe {
        attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
        let engine = factory.CreateInstance(MF_MEDIA_ENGINE_AUDIOONLY.0 as u32, &attributes)?;
        engine.SetVolume(volume)?;
        engine.SetMuted(settings.muted)?;
        engine.SetLoop(settings.looping)?;
        engine.SetSource(source)?;
        Ok(Extra {
            extended: engine.cast()?,
            engine,
            stream,
            events,
            ready: false,
            selected: false,
            failed: false,
            last_resync: Instant::now(),
        })
    }
}

/// The audio track indices and the engines that play all but the first of them.
struct Tracks {
    audio: Vec<u32>,
    extras: Vec<Extra>,
}

impl Tracks {
    fn playing(&self) -> impl Iterator<Item = &Extra> {
        self.extras.iter().filter(|e| e.ready && !e.failed)
    }

    fn settled(&self) -> bool {
        self.extras.iter().all(|e| e.ready || e.failed)
    }

    /// Engine 0 is `main`, engine k >= 1 is the k-th extra.
    fn engine<'a>(&'a self, main: &'a IMFMediaEngine, track: usize) -> Option<&'a IMFMediaEngine> {
        match track {
            0 => Some(main),
            k => self.extras.get(k - 1).map(|extra| &extra.engine),
        }
    }

    fn play(&self, main: &IMFMediaEngine) {
        // SAFETY: calls on live engines; a failed start is reported through the engine's events.
        unsafe {
            let _ = main.Play();
            for extra in self.playing() {
                let _ = extra.engine.Play();
            }
        }
    }
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext)> {
    let levels = [
        D3D_FEATURE_LEVEL_11_1,
        D3D_FEATURE_LEVEL_11_0,
        D3D_FEATURE_LEVEL_10_1,
        D3D_FEATURE_LEVEL_10_0,
    ];
    let mut device = None;
    let mut context = None;
    // SAFETY: out-pointers to locals; the slice outlives the calls.
    unsafe {
        let hardware = D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        );
        if hardware.is_err() {
            D3D11CreateDevice(
                None::<&IDXGIAdapter>,
                D3D_DRIVER_TYPE_WARP,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )?;
        }
        let protect = device
            .as_ref()
            .ok_or_else(|| anyhow!("No graphics device"))?
            .cast::<ID3D11Multithread>()?;
        let _ = protect.SetMultithreadProtected(true);
    }
    Ok((
        device.ok_or_else(|| anyhow!("No graphics device"))?,
        context.ok_or_else(|| anyhow!("No graphics context"))?,
    ))
}

/// A GPU render target and the CPU-readable copy of it, sized to the requested view.
struct Target {
    width: u32,
    height: u32,
    render: ID3D11Texture2D,
    staging: ID3D11Texture2D,
}

impl Target {
    fn new(device: &ID3D11Device, width: u32, height: u32) -> Result<Target> {
        let texture = |usage: D3D11_USAGE, bind: u32, cpu: u32| -> Result<ID3D11Texture2D> {
            let desc = D3D11_TEXTURE2D_DESC {
                Width: width,
                Height: height,
                MipLevels: 1,
                ArraySize: 1,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                Usage: usage,
                BindFlags: bind,
                CPUAccessFlags: cpu,
                MiscFlags: 0,
            };
            let mut texture = None;
            // SAFETY: `desc` and the out-pointer are locals.
            unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture))? };
            texture.ok_or_else(|| anyhow!("No texture"))
        };
        Ok(Target {
            width,
            height,
            render: texture(D3D11_USAGE_DEFAULT, D3D11_BIND_RENDER_TARGET.0 as u32, 0)?,
            staging: texture(D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32)?,
        })
    }
}

/// Picks the frame size to render. When the wanted size keeps failing, tries others, because a
/// slightly softer picture beats a frozen one.
struct SizePicker {
    wanted: (u32, u32),
    sizes: Vec<(u32, u32)>,
    step: usize,
    tries: u32,
    good: Option<(u32, u32)>,
    failing_since: Option<Instant>,
}

impl SizePicker {
    fn new() -> SizePicker {
        SizePicker {
            wanted: (0, 0),
            sizes: Vec::new(),
            step: 0,
            tries: 0,
            good: None,
            failing_since: None,
        }
    }

    fn request(&mut self, wanted: (u32, u32)) {
        if wanted == self.wanted && !self.sizes.is_empty() {
            return;
        }
        self.wanted = wanted;
        self.step = 0;
        self.tries = 0;
        let down = |side: u32| (side & !1).max(2);
        let (width, height) = wanted;
        let candidates = [
            Some((width.max(2), height.max(2))),
            Some((down(width), down(height))),
            self.good,
            Some((down(width / 2), down(height / 2))),
        ];
        self.sizes.clear();
        for size in candidates.into_iter().flatten() {
            if !self.sizes.contains(&size) {
                self.sizes.push(size);
            }
        }
    }

    /// Call `request` first.
    fn size(&self) -> (u32, u32) {
        self.sizes[self.step]
    }

    fn succeeded(&mut self) {
        self.good = Some(self.size());
        self.tries = 0;
        self.failing_since = None;
    }

    /// Moves to the next size after three failures; true once nothing has worked for 5 s.
    fn failed(&mut self, now: Instant) -> bool {
        let since = *self.failing_since.get_or_insert(now);
        self.tries += 1;
        if self.tries >= 3 {
            self.tries = 0;
            self.step = (self.step + 1) % self.sizes.len();
        }
        now.duration_since(since) >= Duration::from_secs(5)
    }
}

/// Renders `src` of the current video frame into `target` on the GPU and reads it back as BGRA.
fn capture(
    engine: &IMFMediaEngine,
    context: &ID3D11DeviceContext,
    target: &Target,
    src: [f32; 4],
) -> Result<Vec<u8>> {
    let source = MFVideoNormalizedRect {
        left: src[0],
        top: src[1],
        right: src[2],
        bottom: src[3],
    };
    let destination = RECT {
        left: 0,
        top: 0,
        right: target.width as i32,
        bottom: target.height as i32,
    };
    let border = MFARGB {
        rgbBlue: 0,
        rgbGreen: 0,
        rgbRed: 0,
        rgbAlpha: 255,
    };
    let row_len = target.width as usize * 4;
    // SAFETY: the mapped texture holds `height` rows of `RowPitch` bytes, each at least `row_len`
    // long, and stays mapped until `Unmap`.
    unsafe {
        engine.TransferVideoFrame(&target.render, Some(&source), &destination, Some(&border))?;
        context.CopyResource(&target.staging, &target.render);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        context.Map(&target.staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
        let mut bgra = Vec::with_capacity(row_len * target.height as usize);
        for y in 0..target.height as usize {
            let row = std::slice::from_raw_parts(
                (mapped.pData as *const u8).add(y * mapped.RowPitch as usize),
                row_len,
            );
            bgra.extend_from_slice(row);
        }
        context.Unmap(&target.staging, 0);
        for alpha in bgra.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        Ok(bgra)
    }
}

/// 1 ms timer resolution while a player runs, so the loop's short waits stay short.
struct TimerPrecision;

impl TimerPrecision {
    fn new() -> TimerPrecision {
        // SAFETY: no pointers; balanced by `Drop`.
        unsafe { timeBeginPeriod(1) };
        TimerPrecision
    }
}

impl Drop for TimerPrecision {
    fn drop(&mut self) {
        // SAFETY: balances the call in `new`.
        unsafe { timeEndPeriod(1) };
    }
}

fn work(
    path: &Path,
    settings: &PlayerSettings,
    commands: &mpsc::Receiver<Command>,
    shared: &Arc<Shared>,
) -> Result<()> {
    let _timer = TimerPrecision::new();
    let _mf = mf_init()?;
    let audio = open_reader(path, None)
        .map(|reader| streams(&reader, MFMediaType_Audio))
        .unwrap_or_default();
    let source = BSTR::from(crate::app::display_path(path));
    let (device, context) = create_device()?;

    let mut token = 0u32;
    let mut manager = None;
    let attributes = attributes(3)?;
    let notify: IMFMediaEngineNotify = Notify {
        events: shared.events.clone(),
    }
    .into();
    // SAFETY: all calls are on live COM objects owned by this function; the engines are shut down
    // before they are released.
    let (factory, engine) = unsafe {
        MFCreateDXGIDeviceManager(&mut token, &mut manager)?;
        let manager = manager.ok_or_else(|| anyhow!("No DXGI device manager"))?;
        manager.ResetDevice(&device, token)?;
        attributes.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
        attributes.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &notify)?;
        attributes.SetUINT32(
            &MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT,
            DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32,
        )?;
        let factory: IMFMediaEngineClassFactory =
            CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER)?;
        let engine: IMFMediaEngine = factory.CreateInstance(0, &attributes)?;
        (factory, engine)
    };
    // SAFETY: calls on the live engine.
    let started = unsafe {
        engine
            .SetVolume(settings.volume * settings.gain(0))
            .and_then(|()| engine.SetMuted(settings.muted))
            .and_then(|()| engine.SetLoop(settings.looping))
            .and_then(|()| engine.SetSource(&source))
    };
    // An extra that cannot open only costs its own track.
    let extras = if started.is_ok() {
        audio
            .iter()
            .enumerate()
            .skip(1)
            .filter_map(|(k, &stream)| {
                open_extra(
                    &factory,
                    &source,
                    stream,
                    settings.volume * settings.gain(k),
                    settings,
                )
                .ok()
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut tracks = Tracks { audio, extras };
    let result = started.map_err(anyhow::Error::from).and_then(|()| {
        play(
            &engine,
            &mut tracks,
            &(device, context),
            path,
            settings,
            commands,
            shared,
        )
    });
    // SAFETY: stops the engines' worker threads before the device is dropped.
    unsafe {
        for extra in &tracks.extras {
            let _ = extra.engine.Shutdown();
        }
        let _ = engine.Shutdown();
    }
    result
}

fn play(
    engine: &IMFMediaEngine,
    tracks: &mut Tracks,
    (device, context): &(ID3D11Device, ID3D11DeviceContext),
    path: &Path,
    settings: &PlayerSettings,
    commands: &mpsc::Receiver<Command>,
    shared: &Arc<Shared>,
) -> Result<()> {
    let extended: IMFMediaEngineEx = engine.cast()?;
    let mut gains: Vec<f64> = (0..=tracks.extras.len())
        .map(|k| settings.gain(k))
        .collect();
    let mut master = settings.volume;
    let mut pending_play: Option<Instant> = None;

    let mut view: Option<VideoView> = None;
    let mut view_dirty = false;
    let mut last_pts = -1i64;
    let mut target: Option<Target> = None;
    let mut paused = true;
    // The newest requested position, and when the oldest still-unapplied request arrived.
    let mut seek: Option<(f64, Instant)> = None;
    let mut picker = SizePicker::new();
    let mut retry_at: Option<Instant> = None;
    let mut seen = false;
    // The decoder's last new frame, to note stalls in the log.
    let mut decoded_pts = -1i64;
    let mut decoded_at = Instant::now();
    let mut stalled = false;
    loop {
        let wait = Duration::from_millis(if paused { 5 } else { 2 });
        let first = match commands.recv_timeout(wait) {
            Ok(command) => Some(command),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => return Ok(()),
        };
        // Everything queued is handled before the next readback, so requests never pile up.
        for command in first.into_iter().chain(commands.try_iter()) {
            // SAFETY: calls on the live engines; failures (e.g. before load) are harmless.
            unsafe {
                match command {
                    Command::Play => {
                        pending_play = None;
                        tracks.play(engine);
                    }
                    Command::Pause => {
                        pending_play = None;
                        let _ = engine.Pause();
                        for extra in tracks.playing() {
                            let _ = extra.engine.Pause();
                        }
                    }
                    Command::Seek(seconds) => {
                        let since = seek.map_or_else(Instant::now, |(_, since)| since);
                        seek = Some((seconds, since));
                    }
                    Command::Step(forward) => {
                        let _ = engine.Pause();
                        for extra in tracks.playing() {
                            let _ = extra.engine.Pause();
                        }
                        let _ = extended.FrameStep(forward);
                    }
                    Command::Volume(volume) => {
                        master = volume;
                        for (k, gain) in gains.iter().enumerate() {
                            if let Some(track) = tracks.engine(engine, k) {
                                let _ = track.SetVolume(master * gain);
                            }
                        }
                    }
                    Command::TrackVolume(k, gain) => {
                        if let Some(slot) = gains.get_mut(k) {
                            *slot = gain;
                            if let Some(track) = tracks.engine(engine, k) {
                                let _ = track.SetVolume(master * gain);
                            }
                        }
                    }
                    Command::Muted(muted) => {
                        let _ = engine.SetMuted(muted);
                        for extra in &tracks.extras {
                            let _ = extra.engine.SetMuted(muted);
                        }
                    }
                    Command::Looping(looping) => {
                        let _ = engine.SetLoop(looping);
                        for extra in &tracks.extras {
                            let _ = extra.engine.SetLoop(looping);
                        }
                    }
                    Command::View(next) => {
                        view = Some(next);
                        view_dirty = true;
                    }
                    Command::Grab(output) => {
                        let status = lock(&shared.status).clone();
                        let result = Target::new(device, status.width, status.height)
                            .and_then(|full| capture(engine, context, &full, [0.0, 0.0, 1.0, 1.0]));
                        match result {
                            Ok(bgra) => save_png(output, status.width, status.height, bgra, shared),
                            Err(error) => *lock(&shared.grab) = Some(Err(error.to_string())),
                        }
                        // The full-size textures are gone; free their GPU memory now.
                        context.Flush();
                    }
                    Command::Shutdown => return Ok(()),
                }
            }
        }

        // A seek started while another is running stalls the picture, so wait for it (but not
        // forever).
        // SAFETY: calls on the live engines; a failed seek is harmless.
        unsafe {
            if let Some((seconds, since)) = seek
                && (!engine.IsSeeking().as_bool() || since.elapsed() >= Duration::from_millis(500))
            {
                let _ = engine.SetCurrentTime(seconds);
                for extra in tracks.playing() {
                    let _ = extra.engine.SetCurrentTime(seconds);
                }
                seek = None;
            }
        }

        let events = std::mem::take(&mut *lock(&shared.events));
        // SAFETY: calls on the live engines.
        unsafe {
            for (event, code) in events {
                if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32 {
                    let (mut width, mut height) = (0u32, 0u32);
                    let _ = engine.GetNativeVideoSize(Some(&mut width), Some(&mut height));
                    let duration = engine.GetDuration();
                    if tracks.audio.len() >= 2 {
                        // Pin the main engine to the first track; the extras play the others.
                        for &i in &tracks.audio {
                            let _ = extended.SetStreamSelection(i, i == tracks.audio[0]);
                        }
                        let _ = extended.ApplyStreamSelections();
                    }
                    // Engine calls stay outside the lock, which the UI thread also takes.
                    let has_video = engine.HasVideo().as_bool();
                    let has_audio = engine.HasAudio().as_bool();
                    let mut status = lock(&shared.status);
                    if !has_video {
                        status.error = Some("No video track".into());
                    }
                    status.width = width;
                    status.height = height;
                    status.duration = if duration.is_finite() { duration } else { 0.0 };
                    status.has_audio = has_audio;
                    status.audio_tracks = if status.has_audio {
                        1 + tracks.extras.len()
                    } else {
                        0
                    };
                    status.loaded = true;
                    let audio_tracks = status.audio_tracks;
                    drop(status);
                    log_line(&format!(
                        "open: Pixora {}, {}, {width}x{height}, {audio_tracks} audio tracks",
                        env!("CARGO_PKG_VERSION"),
                        adapter_name(device),
                    ));
                    if settings.autoplay {
                        if tracks.settled() {
                            tracks.play(engine);
                        } else {
                            pending_play = Some(Instant::now());
                        }
                    }
                } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
                    let message = if code == MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED.0 as usize
                        || code == MF_MEDIA_ENGINE_ERR_DECODE.0 as usize
                    {
                        probe(path)
                            .map_or_else(|error| error.to_string(), |p| codec_error(p.video_codec))
                    } else {
                        format!("Cannot play this video (error {code})")
                    };
                    log_line(&format!("stopped: {message}"));
                    lock(&shared.status).error = Some(message);
                }
            }

            for extra in &mut tracks.extras {
                for (event, _) in std::mem::take(&mut *lock(&extra.events)) {
                    if event == MF_MEDIA_ENGINE_EVENT_LOADEDMETADATA.0 as u32 {
                        let streams = extra.extended.GetNumberOfStreams().unwrap_or(0);
                        for i in 0..streams {
                            let _ = extra.extended.SetStreamSelection(i, i == extra.stream);
                        }
                        let _ = extra.extended.ApplyStreamSelections();
                        extra.selected = true;
                    } else if event == MF_MEDIA_ENGINE_EVENT_CANPLAY.0 as u32
                        && extra.selected
                        && !extra.ready
                    {
                        // Seeking before the engine can play blocks it for good.
                        let at = engine.GetCurrentTime();
                        if at > 0.0 {
                            let _ = extra.engine.SetCurrentTime(at);
                        }
                        extra.ready = true;
                    } else if event == MF_MEDIA_ENGINE_EVENT_ERROR.0 as u32 {
                        extra.failed = true;
                    }
                }
            }
            if pending_play.is_some_and(|since| tracks.settled() || since.elapsed().as_secs() >= 2)
            {
                pending_play = None;
                tracks.play(engine);
            }

            let position = seek.map_or_else(|| engine.GetCurrentTime(), |(target, _)| target);
            paused = engine.IsPaused().as_bool();
            let ended = engine.IsEnded().as_bool();
            let mut status = lock(&shared.status);
            status.position = position;
            status.paused = paused;
            status.ended = ended;
            let ready = status.loaded && status.error.is_none();
            drop(status);

            if ready && !engine.IsSeeking().as_bool() {
                mirror(engine, &mut tracks.extras);
            }

            let Some(current) = view.filter(|_| ready) else {
                continue;
            };
            picker.request((current.width, current.height));
            if retry_at.is_some_and(|at| Instant::now() < at) {
                continue;
            }
            // S_OK means a new frame is ready; S_FALSE leaves `pts` untouched.
            let mut pts = 0i64;
            let tick =
                (Interface::vtable(engine).OnVideoStreamTick)(Interface::as_raw(engine), &mut pts);
            seen |= tick.0 == 0;
            if tick.0 == 0 && pts != decoded_pts {
                decoded_pts = pts;
                if stalled {
                    let after = decoded_at.elapsed().as_millis();
                    log_line(&format!("decoder resumed after {after} ms"));
                }
                stalled = false;
                decoded_at = Instant::now();
            } else if paused || ended || engine.IsSeeking().as_bool() {
                stalled = false;
                decoded_at = Instant::now();
            } else if seen && !stalled && decoded_at.elapsed() >= Duration::from_millis(500) {
                stalled = true;
                log_line(&format!(
                    "decoder gave no frame for 500 ms at {position:.1} s"
                ));
            }
            let fresh = tick.0 == 0 && pts != last_pts;
            if !(fresh || view_dirty) {
                continue;
            }
            let (width, height) = picker.size();
            let surface = match &target {
                Some(surface) if (surface.width, surface.height) == (width, height) => Ok(surface),
                _ => {
                    target = None;
                    // Direct3D frees textures lazily; without this, replaced ones pile up.
                    context.Flush();
                    Target::new(device, width, height).map(|new| &*target.insert(new))
                }
            };
            match surface.and_then(|surface| capture(engine, context, surface, current.src)) {
                Ok(bgra) => {
                    *lock(&shared.frame) = Some(VideoFrame {
                        width,
                        height,
                        bgra,
                    });
                    if let Some(since) = picker.failing_since {
                        let after = since.elapsed().as_millis();
                        log_line(&format!(
                            "picture back at {width}x{height} after {after} ms"
                        ));
                    }
                    picker.succeeded();
                    retry_at = None;
                    if fresh {
                        last_pts = pts;
                    }
                    view_dirty = false;
                }
                Err(error) => {
                    // Keep the textures: rebuilding them on every retry can exhaust GPU memory.
                    view_dirty = true;
                    let now = Instant::now();
                    retry_at = Some(now + Duration::from_millis(15));
                    // Failures before the first frame or during a seek are normal.
                    if seen && !engine.IsSeeking().as_bool() {
                        if picker.failing_since.is_none() {
                            log_line(&format!(
                                "capture failed at {width}x{height}, src {:?}: {error:#}",
                                current.src
                            ));
                        }
                        let give_up = picker.failed(now);
                        let next = picker.size();
                        if next != (width, height) {
                            log_line(&format!("trying {}x{}", next.0, next.1));
                        }
                        if give_up {
                            return Err(error.context("Cannot show the picture"));
                        }
                    }
                }
            }
        }
    }
}

/// Keeps the extra audio engines playing, paused and positioned like the main engine.
fn mirror(main: &IMFMediaEngine, extras: &mut [Extra]) {
    let running = |engine: &IMFMediaEngine| {
        // SAFETY: plain state reads on a live engine.
        unsafe { !engine.IsPaused().as_bool() && !engine.IsEnded().as_bool() }
    };
    // SAFETY: calls on live engines; a failed seek or start is retried on the next pass.
    unsafe {
        let main_running = running(main);
        let main_at = main.GetCurrentTime();
        for extra in extras.iter_mut().filter(|e| e.ready && !e.failed) {
            if extra.engine.IsSeeking().as_bool() {
                continue;
            }
            let drift = (extra.engine.GetCurrentTime() - main_at).abs();
            let extra_running = running(&extra.engine);
            if main_running && !extra_running {
                let length = extra.engine.GetDuration();
                // A shorter track has finished; leave it silent.
                if !(length.is_finite() && main_at >= length - 0.05) {
                    let _ = extra.engine.SetCurrentTime(main_at);
                    let _ = extra.engine.Play();
                }
            } else if !main_running && extra_running {
                let _ = extra.engine.Pause();
            } else if !main_running && drift > 0.1 {
                // Audio frames are ~20 ms, so a tighter bound would re-seek forever.
                let _ = extra.engine.SetCurrentTime(main_at);
            } else if main_running
                && drift > 0.2
                && extra.last_resync.elapsed() >= Duration::from_secs(1)
            {
                // shortcut: engines share the audio device clock, so only real stalls drift; resyncing smaller offsets would stutter. Tighten if users report echo.
                let _ = extra.engine.SetCurrentTime(main_at);
                extra.last_resync = Instant::now();
            }
        }
    }
}

/// Encoding a 4K PNG takes a while; do it off the player thread so playback stays smooth.
fn save_png(output: PathBuf, width: u32, height: u32, mut bgra: Vec<u8>, shared: &Arc<Shared>) {
    let shared = shared.clone();
    std::thread::spawn(move || {
        for pixel in bgra.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let saved = image::save_buffer(
            &output,
            &bgra,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        );
        *lock(&shared.grab) = Some(match saved {
            Ok(()) => Ok(output),
            Err(error) => {
                let _ = std::fs::remove_file(&output);
                Err(error.to_string())
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    #[test]
    fn picker_falls_back_and_recovers() {
        let mut picker = SizePicker::new();
        picker.request((1573, 885));
        picker.succeeded();
        picker.request((1794, 1009));
        assert_eq!(
            picker.sizes,
            [(1794, 1009), (1794, 1008), (1573, 885), (896, 504)]
        );
        let now = Instant::now();
        for expected in [(1794, 1008), (1573, 885)] {
            for _ in 0..3 {
                picker.failed(now);
            }
            assert_eq!(picker.size(), expected);
        }
        picker.succeeded();
        picker.request((1794, 1009));
        assert_eq!(picker.size(), (1573, 885));
        picker.request((1573, 885));
        assert_eq!(picker.size(), (1573, 885));
    }

    #[test]
    fn picker_gives_up_after_five_seconds() {
        let mut picker = SizePicker::new();
        picker.request((640, 360));
        let start = Instant::now();
        let at = |millis| start + Duration::from_millis(millis);
        assert!(!picker.failed(at(0)));
        assert!(!picker.failed(at(4900)));
        assert!(picker.failed(at(5000)));
        picker.succeeded();
        assert!(!picker.failed(at(6000)));
        assert!(!picker.failed(at(10_900)));
        assert!(picker.failed(at(11_000)));
    }

    #[test]
    fn formats_times() {
        assert_eq!(format_time(83.4), "01:23");
        assert_eq!(format_time(3723.0), "1:02:03");
        assert_eq!(format_time(f64::NAN), "00:00");
        assert_eq!(format_time(-1.0), "00:00");
    }

    #[test]
    fn probes_h264_with_aac() {
        let p = probe(&fixture("tiny.mp4")).unwrap();
        assert_eq!((p.width, p.height), (160, 90));
        assert!((p.duration - 1.0).abs() < 0.1, "{}", p.duration);
        assert_eq!(p.video_codec, "H.264");
        assert_eq!(p.audio_codec, Some("AAC"));
    }

    #[test]
    fn probes_vp9_without_audio() {
        let p = probe(&fixture("tiny.webm")).unwrap();
        assert_eq!(p.video_codec, "VP9");
        assert_eq!(p.audio_codec, None);
    }

    #[test]
    fn thumbnail_fits_the_requested_side() {
        let image = thumbnail(&fixture("tiny.mp4"), 64).unwrap();
        assert!(image.width().max(image.height()) <= 64);
        assert!(image.width() > 1 && image.height() > 1);
    }

    #[test]
    fn rotated_video_is_portrait_everywhere() {
        let path = fixture("tiny-rotated.mp4");
        assert_eq!(dimensions(&path).unwrap(), (90, 160));
        let image = thumbnail(&path, 64).unwrap();
        assert!(
            image.height() > image.width(),
            "{}x{}",
            image.width(),
            image.height()
        );
        // The processor must have rotated it rather than letterboxed a landscape frame.
        let rgb = image.to_rgb8();
        let black = rgb.pixels().filter(|p| p.0.iter().all(|c| *c < 8)).count();
        assert!(black * 4 < rgb.pixels().len(), "mostly black: {black}");
    }

    #[test]
    fn counts_every_audio_track() {
        let _mf = mf_init().unwrap();
        let count = |name: &str| {
            streams(
                &open_reader(&fixture(name), None).unwrap(),
                MFMediaType_Audio,
            )
            .len()
        };
        assert_eq!(count("tiny-2audio.mp4"), 2);
        assert_eq!(count("tiny.mp4"), 1);
        assert_eq!(count("tiny.webm"), 0);
    }

    #[test]
    fn player_reports_every_audio_track() {
        let player = Player::open(
            fixture("tiny-2audio.mp4"),
            PlayerSettings {
                autoplay: false,
                volume: 1.0,
                muted: true,
                looping: false,
                track_gains: Vec::new(),
            },
        );
        let mut status = player.status();
        for _ in 0..250 {
            if status.loaded || status.error.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
            status = player.status();
        }
        player.close();
        assert_eq!(status.error, None);
        assert_eq!(status.audio_tracks, 2);
    }

    #[test]
    fn explains_missing_codecs() {
        assert!(codec_error("HEVC").contains("HEVC Video Extensions"));
        assert!(codec_error("Other").contains("no decoder"));
    }
}
