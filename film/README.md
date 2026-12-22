# Pixora README film

30-second launch film for Pixora, built to sit at the top of the repository README. Copy is English to match the README. This third cut keeps the tour, original score and 3D ending, and rebuilds the showcase around **Sakura Drift**: an original, actually animated cherry-blossom clip playing inside the captured video player. The saved frame becomes the front photo in the closing ring; the ring completes one full turn and then clears, leaving only the Pixora app mark.

| Deliverable | Path | Spec |
| --- | --- | --- |
| Film with sound | [`assets/pixora-film.mp4`](../assets/pixora-film.mp4) | 1920×1080, 60 fps, 30.0 s, H.264 High / yuv420p / Rec.709 (tagged), AAC 48 kHz stereo 256 kb/s, 23.0 MB |
| Inline preview (README embed) | [`assets/pixora-film.webp`](../assets/pixora-film.webp) | animated WebP, 960×540, 24 fps, 30.0 s, loop, 8.6 MB |
| Poster | [`assets/pixora-film-poster.jpg`](../assets/pixora-film-poster.jpg) | 1920×1080, frame at 29.60 s (app mark alone on its warm halo), 0.03 MB |
| Standalone demo clip | [`film/demo/sakura-drift.mp4`](demo/sakura-drift.mp4) | 1920×1080, 60 fps, 12.0 s, H.264 / yuv420p, AAC 48 kHz stereo; original synthesized breeze and chimes |

## What happens

The visual rule is **motion carries the content into its next form**. Photo cards travel through real depth; a frame in the player becomes a frozen print; the print becomes one card in an orbit. The product leads: the first half shows the gallery, viewer, culling and player surfaces, and the demo inside the player is moving artwork, not a still image with a camera move.

| Time | On-screen words | Picture |
| --- | --- | --- |
| 0.00–4.38 | “Open a folder. It's already there.” | The Pixora mark releases twelve demo photos into a **three-dimensional arrival**: a 3D gallery panel swings from −36° yaw / 15° pitch down to the real gallery capture while textured photo quads converge from an elliptical volume into their slots. The cursor selects Alpine sunrise; its orange frame lifts the photo out of the grid, banking it toward camera before it lands as the viewer. |
| 4.38–8.75 | “Zoom in. Check the details.” | Real viewer capture with the Info panel. 100% → 200% zoom, a pan across the ridge, the live zoom readout, then back to 100%. |
| 8.75–13.13 | “Keep the keepers. Drop the rest.” | Staged culling board in Pixora card styling: P/X keycaps, 5- and 4-star ratings, “2 rejected photos moved to _rejected”, the kept grid reflowing from 8 cards to 6 larger cards. |
| 13.13–20.00 | “Play video.” → “Then just watch.” | **Moving-player showcase, 6.9 s.** The captured player arrives from −30° yaw in 3D and lands at 13.67 s, with a gentle ±7.2° sway during playback. Its viewport now plays **Sakura Drift**: an original cherry tree at spring dusk, full of branches, backlit clusters of blossoms and several depths of petals falling on a shared, gusting wind. The filename in the title bar and breadcrumb, the progress fill, knob and elapsed timecode are repainted to match; the clip's motion is real frame-by-frame animation at 60 fps. At 15.80 s the top toolbar and bottom controls **physically peel off in depth** — the top strip tilts to 58°, the bottom to −52°, both pull toward camera and fade — while the moving picture expands from the player's viewport to full-bleed 16:9. From 16.36 to 20.00 s there is no chrome or headline: the blossoms, branches, low sun, swaying foreground petals and drifting hills play alone. The window chrome then flies back on over the still-moving clip and lands by 20.56 s. |
| 20.00–23.75 | “Or keep a frame.” | The cursor travels to the captured **save-frame** control and clicks at 21.40 s. An orange shutter ring and warm rim acknowledge the contact. The player and its picture freeze, warm down and recede; the exact clip frame showing at the click lifts out as the hero card. It pops toward camera through 21.96 s, takes a ±22° showroom turn through 22.95 s, then tilts and locks into the front slot of the ring forming behind it. A small Pixora brand sits quietly in the top-left corner of the dark stage after the click. |
| 23.75–30.00 | *(no headline; the closing lockup is the symbol alone)* | **True 3D orbital ending, then release.** The saved frame leads twelve demo photos on a complete ring of thirteen textured cards (radius 540 px, centre 1750 px from camera, 330×186 px cards, perspective projection). Neighboring prints fan out from behind the hero in 0.68 s. Fronts carry depth shading, warm highlights and soft drop shadows; the far half shows dim, mirrored paper backs. The ring turns one full 360° from 23.75 to 28.35 s, quick at the start and easing to rest. The app mark rises on the optical axis in front, settles elastically at 236 px, and holds while the orbit completes. Over 0.38 s from 28.35 to 28.73 s the finished ring, its card shadows and the wide photo pool fade away; the mark grows to 248 px and moves to true centre as the warm halo contracts. From 28.73 s to the end, the frame is still apart from the faint halo: **only the Pixora app icon remains**, centred, with no photo cards and no end wordmark. |

**Continuity:** opening → viewer is a match cut (the selected Alpine photo lands on the exact viewer picture rect as the first capture settles behind it); viewer → culling recedes and clears while the board rises; culling → player lets the board clear while the incoming player window rotates into place; player → full-bleed → player keeps the same moving sakura clip on screen as its frame grows and returns; player → saved card freezes and lifts that exact frame; the hero card becomes the front card of the final ring. Every entrance and exit overlaps the next state.

## What is real and what is staged

- **Real captures** (`film/captures/*.png`, 1568×890): taken from the built Pixora 0.13.0 `target/release/pixora.exe` on Windows with the app driven through its own UI. `gallery_media.png` is the “Pixora Demo” folder (12 demo photos + `Ocean trip.mp4`); `viewer_info.png` is `Alpine sunrise.jpg` in the viewer with the Info panel open; `video_controls.png` / `video_hidden.png` are the original demo clip with controls visible and after the 3-second auto-hide. No new app recording was made for this film.
- **Staged player, real animation inside it:** the captured player chrome is the visual source for the showcase, but the film is not a screen recording of Pixora opening Sakura Drift. `render_film.py` replaces the captured viewport with live frames from `make_demo_sakura.py`, repaints the title/breadcrumb to “Sakura Drift.mp4”, redraws the progress row and timecodes, and choreographs the cursor click. The 3D arrival, physical chrome peel, full-bleed expansion, freeze at save-frame, and hero-card lift are motion-graphics direction built from those captured pixels. The petals really move at 60 fps; the progress row is an animated re-drawing, not a recording of playback state.
- **Staged culling:** a motion-graphics reconstruction of Pixora's card grid, pick/reject/rating flow and rejected-card move using the demo JPGs and styling measured from the capture. Selecting, rating and the move-to-`_rejected` toast are choreographed together. The orange-frame lift in the opening is also a film treatment, not an interaction captured from the app.
- **Ending:** the 13-card orbit is true 3D geometry — textured cards on a circle, perspective projection, per-quad warping and depth sorting — rendered in Python/Pillow/NumPy. It is a film visualization made from the original procedural photos and the saved animated frame, not a feature claim that Pixora has an orbital gallery. Its complete spin, fade and return to the lone app mark are authored for this film.
- **Sakura Drift** (`src/make_demo_sakura.py`): 12.0 s, 1920×1080, 60 fps original procedural animation. Every frame is synthesized in Python with NumPy and Pillow: generated sky gradient, sun, hill silhouettes, trunk and branches, blossom clusters, and petal sprites animated through several depth planes with wind gusts, tumble and blur. No third-party footage, photographs, stock artwork or AI image generator is used. `film/demo/sakura-drift.mp4` is a standalone 12 s export with its own quiet synthesized breeze and sparse pentatonic chimes, generated by `--audio`; that demo audio is not the film soundtrack.
- **Demo photos** (`src/make_demo_photos.py`): 12 original procedural landscapes (Python/NumPy/Pillow); no third-party imagery. `Ocean trip.mp4`, captured in the original player screenshot, was a 9.6 s ffmpeg Ken Burns clip of three of them plus a sine tone, created only as capture source material.
- **Score and sound design** (`src/score_v2.py`): the original 30 s synthesis is unchanged for this cut: 96 BPM, 48 kHz stereo, D-major opening, B-minor viewer, G driving culling, A-major playback with a suspended passage through the blossom showcase, G-major build to the saved frame, and a D-major finale with bells, plucks and airy whooshes around the orbit. Its 28.75 s cadence answers the ring's release. All instruments and effects are synthesized from oscillators and noise; no third-party music, samples or stock effects. Fonts are Windows' Segoe UI rendered to frames; no font files are redistributed.

## Measured on the exported MP4

- Container/streams: 1920×1080, 60/1 fps, 1800 decoded frames, 30.000 s, progressive H.264 High yuv420p, SAR 1:1, Rec.709 primaries / transfer / matrix, limited range; stereo AAC 48 kHz, both streams start at 0.000 s. 22,971,685 bytes, 30 s fast-start MP4. Inline WebP: 8,621,978 bytes, 960×540, 642 stored animation frames (an encoder may merge exact checksum-identical frames), summed frame durations 29,999 ms, loop 0.
- Audio after AAC decode: −15.2 LUFS integrated, −2.4 dBTP true peak, LRA 1.8 LU; offset 0.0 ms. The v3 picture was re-rendered after fixing a half-frame sampling error in the windowed player (see below); the original score master was not changed.
- Picture cadence: `review.py --web` on the final export reports `errors: []` and `possible_doubled_frames: []`; it also passes with `--strict-cadence`. No irregular timestamps, near-solid runs or local flashes. Its low-motion windows are the intentional reading holds (opening mark, viewer details, culling result, pre-cut beat, headline rests) and the final rested mark; isolated change spikes land on the scene cuts, the player landing and the save click. V3's corrected windowed-player sequence advances on every display frame, and the full-bleed passage is animated at native 60 fps.
- Stills checked at full size: player landing and in-use title/progress (smoothly advancing blossoms and petals), chrome midway through its 3D peel, full-bleed sakura frame, cursor and saved-card lift, orbited cards at the completed turn, the 0.38 s release, and the final held mark. Poster is the decoded 29.60 s frame. The inline WebP was encoded from the final MP4 and decoded back for frame-count, summed-duration and RGB frame checks. Audio was checked by measurement and against the unchanged synthesized master, not by human listening.

## Rebuild

Requirements: Windows, Python 3 with Pillow + NumPy, FFmpeg/ffprobe (with libx264, AAC and libwebp_anim), Segoe UI fonts in `C:\Windows\Fonts`. No network access is needed. Captures in `film/captures/` are checked in, so the film rebuilds without re-running the app.

Sources: `render_film.py` is the v3 renderer; it imports `render_v1.py` for the unchanged opening/viewer/culling helpers and `make_demo_sakura.py` for the live animation. `score_v2.py` is the original 30 s score. `make_demo_photos.py` regenerates the 12 synthetic photos. `film/work/` is disposable. `film/demo/sakura-drift.mp4` is a companion export, not an input to the README film.

```powershell
# 1. Demo photos used by the culling board and closing ring (optional; matches captures)
python film/src/make_demo_photos.py film/work/photos

# 2. Original 30 s score, mastered (drive 1.7 trims peaks softly)
python film/src/score_v2.py film/work/audio/pixora-v2-master.wav 1.7

# 3. Picture: 1800 frames at 60 fps, H.264 yuv420p Rec.709 (several minutes on this machine)
python film/src/render_film.py --video film/work/pixora-v3-silent.mp4

# 4. Mux the score, enforce square pixels and Rec.709 VUI tags, fast-start
ffmpeg -y -i film/work/pixora-v3-silent.mp4 -i film/work/audio/pixora-v2-master.wav -map 0:v:0 -map 1:a:0 -c:v copy -bsf:v h264_metadata=sample_aspect_ratio=1/1:colour_primaries=1:transfer_characteristics=1:matrix_coefficients=1 -c:a aac -b:a 256k -ar 48000 -shortest -movflags +faststart film/work/pixora-film-v3.mp4

# 5. Inline animated preview and poster
ffmpeg -y -i film/work/pixora-film-v3.mp4 -an -vf "fps=24,scale=960:540:flags=lanczos" -c:v libwebp_anim -lossless 0 -quality 70 -compression_level 6 -preset picture -loop 0 film/work/pixora-film-v3.webp
ffmpeg -y -ss 29.60 -i film/work/pixora-film-v3.mp4 -frames:v 1 -q:v 2 film/work/pixora-film-v3-poster.jpg

# 6. Optional companion demo clip with its own synthesized ambience
python film/src/make_demo_sakura.py film/demo/sakura-drift.mp4 --audio
```

Copy `film/work/pixora-film-v3.mp4`, `film/work/pixora-film-v3.webp` and `film/work/pixora-film-v3-poster.jpg` over the three `assets/pixora-film*` deliverables after verifying them. `render_film.py` also supports `--stills 0.5,13.75,15.2,16.1,17.5,21.5,23.4,28.35,28.55,29.6 --outdir film/work/stills --sheet film/work/sheet.jpg` for reviewing frames without encoding, and `--start/--end` for partial renders (frame indices). To review a muxed export: `python "<cinetic-studio>/scripts/review.py" film/work/pixora-film-v3.mp4 --web --strict-cadence --out film/work/review`.

### Player timing note

The windowed picture samples the live sakura clock at 60 unique source frames per second. `_clip_time` starts at 0.85 s and freezes at 21.40 s for the save-frame click. During review of the first v3 export, `review.py` flagged a run of possible doubled frames around frames 825–839; the cause was bankers' rounding of the half-frame offset in `video_tex` alternating between skipping and repeating source frames. `video_tex` now rounds the 60 Hz sample half-up with a small floating-point tolerance. The full picture was re-rendered and this cadence check repeated on the final file.

### Re-capturing the UI (optional)

Launch `target\release\pixora.exe` on the demo folder and capture the 1568×890 window with `cua-driver`: gallery (`gallery_media.png`), `Alpine sunrise.jpg` viewer with `I` info panel open (`viewer_info.png`), `Ocean trip.mp4` with controls visible (`video_controls.png`) and after the controls auto-hide (`video_hidden.png`). The renderer expects that exact 1568×890 geometry. The film's sakura viewport is not an app capture; it is generated by `make_demo_sakura.py` and composited as described above.

## Timeline / copy

There is no narration. All headline copy is in the table above. Scene boundaries land at 4.375, 8.75, 13.125 and 23.75 s. Headline entrances use a 0.24 s ease-out with an 18 px rise; each line is held for at least a beat.

- **Player:** lands 13.125–13.665 s; “Play video.” words enter 13.30–13.38 s and clear 14.68–14.84 s; “Then just watch.” enters 14.98–15.12 s; top/bottom chrome peels 15.80–16.36 s; full-bleed moving sakura 16.36–20.00 s; chrome returns 20.00–20.56 s; “Or keep a frame.” enters 20.46–20.65 s; cursor travels 20.94–21.38 s; click and freeze 21.40 s; headline clears 21.29–21.44 s (it is already fading during the click approach); warm shutter ring 21.40–21.78 s.
- **Saved frame → finale:** pop 21.40–21.96 s; showroom turn 21.96–22.95 s; lock into front slot 22.95–23.75 s; card lifts and window recedes over the dark stage; small top-left brand enters 21.55–21.95 s. Orbit starts 23.75 s; twelve neighbors fan out through about 24.45 s; logo opens 23.75–24.21 s and settles elastically; speed is quickest just after the cut and tapers so the ring reaches exactly one full turn at 28.35 s. Release runs 28.35–28.73 s; logo 236→248 px and y 496→540 px; halo shrinks 2300→1500 px and dims. Final held composition 28.73–30.00 s (settling shimmer in the score at 29.14–29.50 s). Poster frame 29.60 s.
