# Pixora README film

22.5-second silent-story launch film for Pixora, built to sit at the top of the repository README. Copy is English to match the README.

| Deliverable | Path | Spec |
| --- | --- | --- |
| Film with sound | [`assets/pixora-film.mp4`](../assets/pixora-film.mp4) | 1920×1080, 60 fps, 22.5 s, H.264 High / yuv420p / Rec.709 (tagged), AAC 48 kHz stereo 256 kb/s, 7.6 MB |
| Inline preview (README embed) | [`assets/pixora-film.webp`](../assets/pixora-film.webp) | animated WebP, 960×540, 24 fps, 22.5 s, loop, 2.2 MB |
| Poster | [`assets/pixora-film-poster.jpg`](../assets/pixora-film-poster.jpg) | 1920×1080, frame at 21.5 s (final logo-only lockup) |

## What happens

One visual rule: **an orange frame selects a photo and carries it to the next state.** The same `Alpine sunrise.jpg` is opened in the gallery, zoomed and panned in the viewer, picked and rated in culling, answered by the video scene, then every demo photo returns as a larger 3D carousel around the closing mark. The ending carries **no tagline, wordmark or visible orbit ring**: the 3D carousel of photos spirals into the mark and the film rests on the Pixora logo alone.

| Time | On-screen words | Picture |
| --- | --- | --- |
| 0.00–4.38 | “Open a folder. It's already there.” | App mark bursts 12 photos into the real gallery capture; the cursor selects Alpine sunrise and the full-resolution photo lifts out of the grid into the viewer. |
| 4.38–8.75 | “Zoom in. Check the details.” | Real viewer capture with the Info panel: 100% → 200% zoom, pan across the ridge, live zoom box, back to 100%. |
| 8.75–13.13 | “Keep the keepers. Drop the rest.” | Staged culling board in Pixora card styling: P/X keycaps, 5- and 4-star ratings, “2 rejected photos moved to _rejected”, grid reflows from 8 cards to 6 larger cards. |
| 13.13–17.50 | “Play video. Then just watch.” | Real video player capture (seek, trim, audio, 200% zoom on screen) retracts its toolbar and bottom controls; the video takes the full frame. |
| 17.50–22.50 | *(no copy)* | **Logo-only 3D orbital ending:** the mark eases in at 210 px with a soft orange halo; the 12 photos fly out from behind the mark onto a 430 px orbit and revolve **360°** as a perspective carousel (0.66–1.34 depth scale, tangent width foreshortening, depth dimming + depth-of-field blur on the back, contact shadows and occlusion behind the mark). The orbit accelerates and decelerates smoothly (smoothstep, zero velocity at both ends); all photos then spiral inward, shrink and fade into the mark while its halo pulses and the mark settles. No ring line, comet or text is drawn. The last ~1.3 s holds a clean Pixora logo alone on the dark stage. |

**Motion continuity:** gallery → viewer is a match cut (the full-resolution photo stays put while the viewer's toolbar, info panel and bottom bar slide/fade in around it); viewer → culling overlaps a receding viewer with the panel fade-up and staggered card rise/scale; culling → video lets the board clear while the video window slides in, so the stage is never empty; video → logo dissolves the full-bleed frame into the dark stage as the mark eases in; orbit photos emerge from behind the mark and later spiral back into it. The video→logo fade is a single continuous dissolve (no brightness dip at the 17.5 s handoff). Every entrance eases in from a visible origin rather than popping on, and every exit overlaps the next state.

## What is real and what is staged

- **Real captures** (`film/captures/*.png`, 1568×890): taken from the built Pixora 0.13.0 `target/release/pixora.exe` on Windows with the app driven through its own UI. `gallery_media.png` is the “Pixora Demo” folder (12 demo photos + `Ocean trip.mp4`); `viewer_info.png` is `Alpine sunrise.jpg` in the viewer with the Info panel open; `video_controls.png` / `video_hidden.png` are `Ocean trip.mp4` with controls visible and after the 3-second auto-hide, when the video grows to fill the viewer.
- **Staged reconstruction:** the culling scene is a motion-graphics reconstruction of Pixora's card grid, pick/reject/rating flow and rejected-card move using the same demo JPGs and styling measured from the capture. It is not a screen recording; selecting, rating and the move-to-`_rejected` toast are choreographed together for the 4.4-second beat.
- **Demo photos** (`src/make_demo_photos.py`): 12 original procedural landscapes (Python/NumPy/Pillow); no third-party imagery. `Ocean trip.mp4` is a 9.6 s ffmpeg Ken Burns clip of three of them plus a sine tone, created only for the capture source folder.
- **Score and sound design** (`src/score.py`): original synthesis (96 BPM, 48 kHz stereo), including culling clicks, click/lift riser and whooshes. No third-party music, samples or stock effects. Fonts are Windows' Segoe UI rendered to frames; no font files are redistributed.

## Measured on the exported MP4

- Containers/streams: 1920×1080, 60/1 fps, 1350 frames, 22.500 s; H.264 High, yuv420p, SAR 1:1, DAR 16:9, limited range, Rec.709 primaries/transfer/matrix; stereo AAC 48 kHz, both streams start at 0.000 s.
- Audio after AAC decode: −15.2 LUFS integrated, −2.4 dBTP true peak, LRA 2.3 LU; final 50 ms fades to −57.6 dBFS. Event clicks land within ~10 ms of their picture cue; culling sound cues are at 9.0625 / 9.375 / 9.6875 / 10.0 / 10.3125 s; logo landing whoosh starts at 17.56 s and the settle chime/impact lands at 20.42 s.
- `review.py --web` reports no errors. `tempo.py` flags deliberate rest/read holds (opening cursor travel and headline read, culling result hold, video headline read) rather than accidental waits; the orbit ending is not a quiet passage. The orbit is a 2D projection of a 3D carousel (perspective scale + tangent width + depth dimming + logo occlusion), not a WebGL/3D render.
- Limits: audio was checked by measurement (loudness, true peak, envelope/onset alignment), not by human listening; demo photos are synthetic; the Info panel has no EXIF because the demo JPGs carry none; the film's copy is English; audio was not auditioned by ear.

## Rebuild

Requirements: Windows, Python 3 with Pillow + NumPy, FFmpeg/ffprobe (with libx264, AAC, libwebp_anim), Segoe UI fonts in `C:\Windows\Fonts`. Capture files in `film/captures/` are checked in, so the film can be rebuilt without re-running the app.

```powershell
# 1. Demo photos (work/ is disposable)
python film/src/make_demo_photos.py film/work/photos

# 2. Original score -> master (~ -15 LUFS, drive 1.7 trims peaks softly)
python film/src/score.py film/work/audio/score_master_raw.wav 1.7
copy film/work/audio/score_master_raw.wav film/work/audio/score_master.wav

# 3. Picture (1350 frames at 60 fps; ~80 s on this machine)
python film/src/render_film.py --video film/work/pixora-film-silent.mp4

# 4. Mux + enforce Rec.709/SAR/primaries tags in the H.264 VUI and fast-start the MP4
ffmpeg -y -i film/work/pixora-film-silent.mp4 -i film/work/audio/score_master.wav -map 0:v:0 -map 1:a:0 -c:v copy -bsf:v h264_metadata=sample_aspect_ratio=1/1:colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1 -c:a aac -b:a 256k -ar 48000 -shortest -movflags +faststart film/work/pixora-film.mp4

# 5. README preview + poster
ffmpeg -y -i film/work/pixora-film.mp4 -vf "fps=24,scale=960:540:flags=lanczos" -c:v libwebp_anim -loop 0 -lossless 0 -q:v 82 -compression_level 5 -an film/work/pixora-film.webp
ffmpeg -y -ss 21.20 -i film/work/pixora-film.mp4 -frames:v 1 -q:v 2 film/work/pixora-film-poster.jpg
```

`render_film.py` supports `--stills 1.6,6.2,12.4,17.95,18.9,20.45,21.5 --sheet sheet.png` for reviewing frames without encoding, and `--start/--end` for partial renders. To review the export: `python "<cinetic-studio>/scripts/review.py" film/work/pixora-film.mp4 --web --out film/work/review`.

### Re-capturing the UI (optional)

Launch `target\release\pixora.exe` on the demo folder and capture the 1568×890 window with `cua-driver`: gallery (`gallery_media.png`), `Alpine sunrise.jpg` viewer with `I` info panel open (`viewer_info.png`), `Ocean trip.mp4` with controls visible (`video_controls.png`) and after ~4 s idle with controls hidden (`video_hidden.png`). The renderer expects that exact 1568×890 geometry.

## Timeline / copy

All words on screen are listed in the table above; nothing is narrated. Entrances use a 0.24 s ease-out with an 18 px rise; scene cuts land at 4.375, 8.75, 13.125 and 17.5 s on the 0.625 s beat grid. Orbit timing: photos fly out from behind the mark from 17.70 s (0.028 s stagger, 0.60 s smoothstep flight), rotation 17.98–20.24 s (360° with smoothstep ease-in-out), inward spiral/dissolve 19.68–20.40 s, logo pulse/chime at 20.42 s; final static logo lockup from ~21.2 s. Sweep/transition sound cues: 8.54 s, 12.94 s, 17.56 s, 20.42 s.
