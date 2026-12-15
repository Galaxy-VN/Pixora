//! Frame-exact clip export: decode the range, re-encode to H.264 + AAC in an MP4.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use anyhow::{Result, anyhow, bail};
use windows::Win32::Media::MediaFoundation::{
    IMFAttributes, IMFByteStream, IMFMediaType, IMFSourceReader, MF_E_INVALIDMEDIATYPE,
    MF_E_TOPO_CODEC_NOT_FOUND, MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_AVG_BITRATE, MF_MT_FRAME_RATE,
    MF_MT_FRAME_SIZE, MF_MT_INTERLACE_MODE, MF_MT_MAJOR_TYPE, MF_MT_PIXEL_ASPECT_RATIO,
    MF_MT_SUBTYPE, MF_MT_VIDEO_ROTATION, MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
    MF_SINK_WRITER_DISABLE_THROTTLING, MF_SOURCE_READER_ALL_STREAMS, MF_SOURCE_READER_ANY_STREAM,
    MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, MF_SOURCE_READERF_ENDOFSTREAM,
    MF_SOURCE_READERF_STREAMTICK, MFAudioFormat_AAC, MFAudioFormat_PCM, MFCreateMediaType,
    MFCreateSinkWriterFromURL, MFMediaType_Audio, MFMediaType_Video, MFVideoFormat_H264,
    MFVideoFormat_NV12, MFVideoInterlace_Progressive,
};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::core::GUID;

use crate::video::{
    VIDEO_STREAM, attributes, codec_error, mf_init, mf_url, open_reader, pack, probe, streams,
    unpack,
};

const ANY_STREAM: u32 = MF_SOURCE_READER_ANY_STREAM.0 as u32;
const HNS: f64 = 1e7;

pub struct TrimOutput {
    pub path: PathBuf,
    /// An audio track used a format that could not be re-encoded, so the clip left it out.
    pub audio_dropped: bool,
}

/// Writes `start..end` (seconds) of `source` to `output`; `progress` counts permille done.
pub fn export(
    source: &Path,
    output: &Path,
    start: f64,
    end: f64,
    remove_audio: bool,
    progress: &AtomicU32,
) -> Result<TrimOutput> {
    let _mf = mf_init()?;
    if end - start < 0.1 {
        bail!("Clip is empty");
    }
    let result = encode(source, output, start, end, remove_audio, progress);
    if result.is_err() {
        // The writer is dropped by now, so the half-written file is no longer open.
        let _ = fs::remove_file(output);
    }
    result
}

fn media_type(major: GUID, subtype: GUID) -> Result<IMFMediaType> {
    // SAFETY: plain attribute writes on a fresh media type.
    unsafe {
        let media = MFCreateMediaType()?;
        media.SetGUID(&MF_MT_MAJOR_TYPE, &major)?;
        media.SetGUID(&MF_MT_SUBTYPE, &subtype)?;
        Ok(media)
    }
}

/// Asks the reader for 16-bit PCM at 44.1/48 kHz mono or stereo, which the AAC encoder accepts.
fn request_pcm(reader: &IMFSourceReader, stream: u32) -> Option<IMFMediaType> {
    // SAFETY: calls on the live reader and fresh media types.
    unsafe {
        let wanted = media_type(MFMediaType_Audio, MFAudioFormat_PCM).ok()?;
        wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
        let exact = wanted
            .SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, 48_000)
            .is_ok()
            && wanted.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2).is_ok()
            && reader.SetCurrentMediaType(stream, None, &wanted).is_ok();
        if !exact {
            let loose = media_type(MFMediaType_Audio, MFAudioFormat_PCM).ok()?;
            loose.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).ok()?;
            reader.SetCurrentMediaType(stream, None, &loose).ok()?;
        }
        let current = reader.GetCurrentMediaType(stream).ok()?;
        let rate = current.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).ok()?;
        let channels = current.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).ok()?;
        (matches!(rate, 44_100 | 48_000) && matches!(channels, 1 | 2)).then_some(current)
    }
}

fn encode(
    source: &Path,
    output: &Path,
    start: f64,
    end: f64,
    remove_audio: bool,
    progress: &AtomicU32,
) -> Result<TrimOutput> {
    let (start_hns, end_hns) = ((start * HNS) as i64, (end * HNS) as i64);
    let reader_attributes = attributes(2)?;
    let writer_attributes = attributes(2)?;
    // SAFETY: every call is on a COM object owned by this function; the reader and writer are
    // dropped (writer last) before `export` deletes a failed output.
    unsafe {
        reader_attributes.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        reader_attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        let reader = open_reader(source, Some(&reader_attributes))?;
        reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        reader.SetStreamSelection(VIDEO_STREAM, true)?;

        let native_rotation = reader
            .GetNativeMediaType(VIDEO_STREAM, 0)
            .ok()
            .and_then(|native| native.GetUINT32(&MF_MT_VIDEO_ROTATION).ok());
        reader
            .SetCurrentMediaType(
                VIDEO_STREAM,
                None,
                &media_type(MFMediaType_Video, MFVideoFormat_NV12)?,
            )
            .map_err(|error| {
                let unsupported = error.code() == MF_E_TOPO_CODEC_NOT_FOUND
                    || error.code() == MF_E_INVALIDMEDIATYPE;
                match probe(source) {
                    Ok(found) if unsupported => anyhow!(codec_error(found.video_codec)),
                    _ => error.into(),
                }
            })?;
        let video_in = reader.GetCurrentMediaType(VIDEO_STREAM)?;
        let frame_size = video_in.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (width, height) = unpack(frame_size);
        if width % 2 != 0 || height % 2 != 0 {
            bail!("H.264 export needs an even width and height");
        }
        let frame_rate = video_in.GetUINT64(&MF_MT_FRAME_RATE).unwrap_or(pack(30, 1));
        let (numerator, denominator) = unpack(frame_rate);
        let fps = if denominator == 0 {
            30.0
        } else {
            f64::from(numerator) / f64::from(denominator)
        };
        let aspect = video_in
            .GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO)
            .unwrap_or(pack(1, 1));

        let video_index = streams(&reader, MFMediaType_Video)
            .first()
            .copied()
            .ok_or_else(|| anyhow!("No video track"))?;
        let mut audio_in: Vec<(u32, IMFMediaType)> = Vec::new();
        let mut audio_dropped = false;
        if !remove_audio {
            for stream in streams(&reader, MFMediaType_Audio) {
                reader.SetStreamSelection(stream, true)?;
                if let Some(media) = request_pcm(&reader, stream) {
                    audio_in.push((stream, media));
                } else {
                    reader.SetStreamSelection(stream, false)?;
                    audio_dropped = true;
                }
            }
        }

        writer_attributes.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
        writer_attributes.SetUINT32(&MF_SINK_WRITER_DISABLE_THROTTLING, 1)?;
        let writer =
            MFCreateSinkWriterFromURL(&mf_url(output), None::<&IMFByteStream>, &writer_attributes)?;

        let video_out = media_type(MFMediaType_Video, MFVideoFormat_H264)?;
        let bitrate = (f64::from(width) * f64::from(height) * fps * 0.1).clamp(2e6, 5e7);
        video_out.SetUINT32(&MF_MT_AVG_BITRATE, bitrate as u32)?;
        video_out.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
        video_out.SetUINT64(&MF_MT_FRAME_SIZE, frame_size)?;
        video_out.SetUINT64(&MF_MT_FRAME_RATE, frame_rate)?;
        video_out.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, aspect)?;
        if let Some(rotation) = native_rotation {
            video_out.SetUINT32(&MF_MT_VIDEO_ROTATION, rotation)?;
        }
        let video_stream = writer.AddStream(&video_out)?;
        writer.SetInputMediaType(video_stream, &video_in, None::<&IMFAttributes>)?;

        // One entry per elementary stream: where the reader delivers it and where the writer takes it.
        struct Track {
            reader: u32,
            writer: u32,
            done: bool,
        }
        let mut tracks = vec![Track {
            reader: video_index,
            writer: video_stream,
            done: false,
        }];
        for (stream, media) in &audio_in {
            let audio_out = media_type(MFMediaType_Audio, MFAudioFormat_AAC)?;
            audio_out.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            audio_out.SetUINT32(
                &MF_MT_AUDIO_SAMPLES_PER_SECOND,
                media.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
            )?;
            audio_out.SetUINT32(
                &MF_MT_AUDIO_NUM_CHANNELS,
                media.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
            )?;
            audio_out.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
            let writer_stream = writer.AddStream(&audio_out)?;
            writer.SetInputMediaType(writer_stream, media, None::<&IMFAttributes>)?;
            tracks.push(Track {
                reader: *stream,
                writer: writer_stream,
                done: false,
            });
        }
        writer.BeginWriting()?;

        reader.SetCurrentPosition(&GUID::zeroed(), &PROPVARIANT::from(start_hns))?;

        while tracks.iter().any(|t| !t.done) {
            let (mut index, mut flags, mut stamp) = (0u32, 0u32, 0i64);
            let mut sample = None;
            reader.ReadSample(
                ANY_STREAM,
                0,
                Some(&mut index),
                Some(&mut flags),
                Some(&mut stamp),
                Some(&mut sample),
            )?;
            let Some(track) = tracks.iter_mut().find(|t| t.reader == index && !t.done) else {
                continue;
            };
            let out = track.writer;

            if flags & MF_SOURCE_READERF_STREAMTICK.0 as u32 != 0 && stamp >= start_hns {
                let _ = writer.SendStreamTick(out, stamp - start_hns);
            }
            if let Some(sample) = sample
                && stamp >= start_hns
            {
                if stamp >= end_hns {
                    track.done = true;
                } else {
                    sample.SetSampleTime(stamp - start_hns)?;
                    writer.WriteSample(out, &sample)?;
                    let permille = ((stamp - start_hns) as f64 / (end_hns - start_hns) as f64
                        * 1000.0)
                        .clamp(0.0, 1000.0);
                    progress.store(permille as u32, Ordering::Relaxed);
                }
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                track.done = true;
            }
        }
        writer.Finalize()?;
        Ok(TrimOutput {
            path: output.to_path_buf(),
            audio_dropped,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny.mp4")
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pixora-trim-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        dir.join(name)
    }

    #[test]
    fn trims_a_range_with_audio() {
        let out = scratch("with-audio.mp4");
        let progress = AtomicU32::new(0);
        let result = export(&source(), &out, 0.2, 0.7, false, &progress).unwrap();
        assert!(!result.audio_dropped);
        let clip = probe(&out).unwrap();
        assert!((clip.duration - 0.5).abs() < 0.15, "{}", clip.duration);
        assert_eq!(clip.video_codec, "H.264");
        assert_eq!(clip.audio_codec, Some("AAC"));
        fs::remove_file(out).unwrap();
    }

    #[test]
    fn removes_audio_on_request() {
        let out = scratch("no-audio.mp4");
        export(&source(), &out, 0.2, 0.7, true, &AtomicU32::new(0)).unwrap();
        assert_eq!(probe(&out).unwrap().audio_codec, None);
        fs::remove_file(out).unwrap();
    }

    /// Streams that finish at different times used to make the reader fail near the end when one
    /// of them was deselected early, about half the time with two audio tracks.
    #[test]
    fn exports_to_the_end_with_two_tracks() {
        let two = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny-2audio.mp4");
        for attempt in 0..10 {
            let out = scratch(&format!("to-the-end-{attempt}.mp4"));
            export(&two, &out, 0.0, 1.0, false, &AtomicU32::new(0)).unwrap();
            fs::remove_file(out).unwrap();
        }
    }

    #[test]
    fn keeps_every_audio_track() {
        let two = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tiny-2audio.mp4");
        let out = scratch("two-tracks.mp4");
        let result = export(&two, &out, 0.2, 0.7, false, &AtomicU32::new(0)).unwrap();
        assert!(!result.audio_dropped);
        {
            let _mf = mf_init().unwrap();
            let reader = open_reader(&out, None).unwrap();
            assert_eq!(streams(&reader, MFMediaType_Audio).len(), 2);
        }
        assert_eq!(probe(&out).unwrap().audio_codec, Some("AAC"));
        fs::remove_file(out).unwrap();
    }

    #[test]
    fn refuses_a_tiny_range_without_leaving_a_file() {
        let out = scratch("empty.mp4");
        assert!(export(&source(), &out, 0.5, 0.55, false, &AtomicU32::new(0)).is_err());
        assert!(!out.exists());
    }
}
