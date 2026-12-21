# Holy Crop User Manual

Holy Crop turns any wide video — a camera, a phone, a capture card, a video file, an online
video or a live stream — into a smooth **vertical 9:16 video** (or a horizontal, square or free-form one) that follows
your speaker or performer like a camera operator would. Send it live to OBS Studio, or export vertical clips one
at a time or overnight in a batch.

---

## 1. Quick start (2 minutes)

1. **Pick a source.** In the left panel choose **Camera**, **Online Link** or **Local File**, then
   select your device, paste a link or drop a file. For cameras and live streams, press
   **Start Preview**.
2. **Draw the Red Zone.** Drag the red rectangle on the big picture so it covers the stage —
   leave out the audience and banners. Use **Full Frame**, **Stage Crop** or **Close-Up** for a
   quick start.
3. **Choose a preset** that matches your event: *Stage Speaker*, *Live Band*, *Desk / Podcast*,
   *Fast Action* or *Edited Video*.
4. **Click who to follow** (optional). Holy Crop follows the main person automatically. While
   the preview runs, hover over anyone in the picture (or in the vertical output): their box
   lights up, and a click makes the frame glide to them like a gimbal and stay with them, even
   if they are briefly hidden. Click empty space inside the Red Zone, press **Esc** or click
   **Auto** to go back to automatic. **Several people?** Shift-click each of them to build a
   *cast* (up to 6). Numbered chips appear under the picture: press **1**–**6** or click a chip
   to switch the shot to that person, double-click a chip to name it ("Pastor", "Drums"), drag
   chips to change their order, and × removes someone. The switch next to the chips picks how
   the shot moves between them:
   * **Manual**: only your number keys and clicks switch.
   * **Priority**: member 1 whenever they are on stage; when they step away, the next one.
   * **Auto**: member 1 (your frontman or main speaker) unless someone else is clearly more
     active — a drum or guitar solo, a speaker gesturing, the person the spotlight is on, someone
     stepping forward — for a moment; back to member 1 when it calms down. A small meter on each
     chip shows the activity Holy Crop sees. Pressing a number key always wins and pauses Auto
     for a few seconds.

   Switching to someone across the stage cuts instead of panning, and two members standing
   close together share the shot. The cast's names and order are saved with the profile, so next
   week you only Shift-click each person again (they fill the saved names in order). In
   **Settings → Cast keys work in other apps**, Control-Option-1…6 (Ctrl+Alt on Windows/Linux)
   switch the cast even while OBS is in front. Everything works from the picture alone; no
   microphone is needed. For
   long events, **Outfit** (Pick Outfit Color) follows a
   clothing colour instead, and **Center** (Reset to Center) glides back to the middle.
5. **Go.** For live sources click **Start Live Output (OBS)**; for files and online videos click
   **Export Video** or **+ Add to Queue**.

The green rectangle shows exactly what your vertical video contains; the panel on the right shows
the final picture.

---

## 2. How the Red Zone and the Green Frame work

| Layer | What it is |
|---|---|
| **Wide picture** | Everything your camera or video shows. |
| **Red Zone** | The area where Holy Crop looks for people and may move the vertical frame. Nobody outside it is ever tracked. |
| **Green Frame** | The vertical 9:16 window. It is as tall as the Red Zone and glides left and right inside it to keep your subject centred. |

* **Zoom with the Red Zone height.** A taller Red Zone gives a wider vertical shot; a shorter
  one zooms in.
* **Width sets the travel.** The Green Frame never leaves the Red Zone, so a narrow Red Zone
  keeps the shot close to the centre of the stage.
* **Profiles remember everything** — Red Zone, preset, colour lock, output settings — and work
  on any resolution (720p, 1080p, 4K), because positions are stored as fractions of the picture.

### Output shapes and sizes

The aspect buttons above the stage pick the shape of the Green Frame:

* **Vertical and square:** **9:16** (TikTok, Reels, Shorts), **4:5**, **3:4**, **1:1**.
* **Horizontal:** **16:9** (YouTube, TV, streaming), **4:3** and **21:9**. From a wide camera
  with a full Red Zone, 16:9 shows the whole picture; draw a smaller Red Zone to get a tighter,
  tracking horizontal shot that follows your subject.
* **Free:** the output *is* the Red Zone, whatever shape you draw it. Use it for a fixed custom
  crop of the main picture (a banner, a wide strip, an odd-sized screen). Shape it with the red
  corner and edge handles, drag inside to move it, or **Alt-drag** to draw a new one (a plain
  drag also draws a new one when the zone fills the whole picture).

The output size comes from **Pro → Encoding → Resolution**:

* **Auto 720p / 1080p / 1440p / 4K** sets the short side and follows the shape: 1080p is
  1080×1920 at 9:16, 1920×1080 at 16:9, and in Free mode follows your Red Zone.
* **A fixed resolution** (1920×1080, 1280×720, 3840×2160, 1080×1920, 1080×1350, 1080×1080 and
  more) always outputs exactly that size; the Green Frame takes its shape, and a "Fixed" badge
  appears next to the aspect buttons. Click any aspect button to go back to Auto sizing.

**Camera detail.** With **Capture format → Auto (best match)**, Holy Crop opens your camera in
the smallest mode that gives the output full detail — a 4K camera at 4K for a 1080×1920 vertical
crop, at 1080p for a 1080p horizontal output — and steps down by itself if the camera or cable
cannot keep up. While the preview runs, the line under the menu shows the mode Auto chose. When
the picture has to be enlarged to fill the output, an amber **Upscaled N×** badge appears next to
the output size: pick a higher camera mode, a taller Red Zone or a smaller output resolution.

---

## 3. Connecting your camera

Holy Crop lists every camera the computer sees under **Camera**. Click the refresh button
after plugging something in.

**Capture format.** Below the list, *Capture format* shows the resolutions and frame rates the
selected camera actually offers (for example *1920×1080 · 60 fps* for an iPhone through Webcam
Plus). *Auto (best match)* picks the mode closest to 1080p30 that the camera supports; choose a
specific mode when you want a particular resolution or a higher frame rate. Changes apply the
next time you start the preview.

### Canon EOS M50 (and other Canon, Sony, Nikon cameras) over USB
1. Install the manufacturer's webcam utility (Canon **EOS Webcam Utility**, Sony **Imaging Edge
   Webcam**, Nikon **Webcam Utility**).
2. Connect the camera by USB, set it to movie mode and switch it on.
3. Select **EOS Webcam Utility** (or similar) in Holy Crop.

The first seconds can show a blank or "camera not detected" image while macOS negotiates access
with the camera; Holy Crop waits for real video and reconnects automatically. If it never
appears, quit Canon/Sony/Nikon desktop apps that may hold the camera, and on macOS close
**Image Capture** and **Photos** too.

**Best quality:** use the camera's *clean HDMI* output with a capture card (see below).

### iPhone
* **Continuity Camera (macOS 13+):** put the iPhone near the Mac on the same Apple ID with Wi-Fi
  and Bluetooth on. It appears as *“iPhone Camera”*. A stand in landscape works best.
* **Camo, EpocCam, Iriun, Webcam Plus:** install the phone app and its Mac/PC companion; choose
  its virtual camera in Holy Crop. Many of these apps also offer an RTSP or SRT address — paste
  it under **Online Link** for lower latency over Wi-Fi.

### Android
* **Android 14+ USB webcam mode:** connect by USB, choose *Webcam* in the USB notification and
  select the phone in Holy Crop — no app needed.
* **DroidCam, IP Webcam, Iriun, Larix Broadcaster:** use their virtual camera, or paste the
  RTSP / SRT / MJPEG address the app shows (for example `rtsp://192.168.1.20:8554/live`).

### HDMI capture cards
Elgato Cam Link, ATEM Mini and generic USB HDMI dongles show up as cameras. Set the camera or
switcher output to 1080p30/60 for the best results.

---

## 4. Online videos and live streams

Under **Online Link**, paste a YouTube, Twitch, Vimeo, Facebook, Kick or X link — or a direct
`.mp4`, `.m3u8` (HLS), `.mpd` (DASH), `rtsp://`, `srt://` or `rtmp://` address — and press
**Load**. Holy Crop shows the title, thumbnail and a **LIVE** badge for live streams.

The first time, Holy Crop offers **Install Online Link Resolver** (yt-dlp). Click it once;
**Update Resolver** (Pro mode → Online & network) keeps it working when sites change.

* **Videos (VOD):** set **In** and **Out** on the timeline to keep only the part you want — for
  example a 60-second highlight of a two-hour service. Only that part is downloaded. Then
  **Export Video** or **Add Clip to Batch Queue** (add several clips from the same
  video one after another).
* **Live streams:** click **Start Preview**, then **Start Live Output (OBS)** to reframe the
  broadcast live into OBS — for example to restream a horizontal YouTube Live as a vertical
  TikTok or Instagram Live. If the stream's address expires, Holy Crop fetches a fresh one
  automatically.
* **Private or unlisted streams you own:** in Pro mode, choose a browser to borrow sign-in
  cookies from for this session. They are never saved to profiles, queues or logs.

Only reframe content you have the right to use.

---

## 5. Overnight and multi-clip batch queue

1. Open the **Batch** tab (the queue drawer at the bottom opens with it).
2. Drop several video files, or paste a list of links — one per line, optionally with times:

   ```
   https://www.youtube.com/watch?v=abc 00:10:00-00:11:00
   https://www.youtube.com/watch?v=abc 00:45:00 00:46:30
   https://vimeo.com/123456
   ```

3. Pick the **output folder** and the **profile** to apply (your current studio settings are
   used if you don't pick one).
4. Leave **Keep computer awake** on and click **Start Queue**.

Each item shows its own progress. One video is processed at a time by default, while the next
online video downloads in the background. Failed downloads are retried automatically, broken
items are skipped, and nothing ever overwrites an existing file (`clip.mp4`, `clip_1.mp4`, …).
When the queue finishes you get a notification and a `batch-report.json` in the output folder.

If the computer restarts mid-queue, Holy Crop offers to **resume** the unfinished items.

---

## 6. Connecting to OBS Studio

Click **Connect to OBS (1-Click Setup)**. Holy Crop connects to OBS's built-in WebSocket server
(OBS → *Tools → WebSocket Server Settings*: enable it; enter the password in Holy Crop if one is
set) and adds a **Holy Crop Live** source to your current scene, scaled to fit the canvas.

| Your computer | Recommended output | In OBS |
|---|---|---|
| macOS | **Syphon** (zero copy, no delay) | *Syphon Client* source → **Holy Crop Live** |
| Windows | **Spout2** (zero copy) | *Spout2 Capture* (install the free Spout2 plugin) |
| Linux | **v4l2loopback** | *Video Capture Device (V4L2)* → **Holy Crop Camera** |
| Any | **Local SRT** (no plugins) | *Media Source* → untick *Local File* → `srt://127.0.0.1:9710?mode=caller&latency=20000` |

**Tip:** for TikTok/Reels/Shorts streaming, set the OBS canvas to 1080×1920
(*Settings → Video*).

On Linux, create the virtual camera once:
`sudo modprobe v4l2loopback devices=1 video_nr=10 card_label="Holy Crop Camera" exclusive_caps=1`.

---

## 7. Pro tuning guide

Switch to **Pro Mode** in the top bar to see every setting.

* **AI tracking model:** Holy Crop needs a detection model to follow people. On first run the
  sidebar shows an **AI tracking** card: click **Download** to fetch YOLOX-Nano (3.7 MB, by
  Megvii, Apache-2.0 licence). It is checked against a fixed SHA-256 fingerprint and selected
  automatically. Pro mode → AI Engine also offers the larger, more accurate YOLOX-Tiny (20 MB) and
  lets you import your own `.onnx` file. Without a model the Green Frame stays centred in the Red
  Zone (fixed framing).
* **AI Engine:** model, hardware (*Auto* picks CoreML on Apple Silicon, DirectML or CUDA on
  Windows), input size (320 is fastest; 640 finds small, distant people), analysis rate and
  confidence. Raise *confidence* if empty chairs or posters get tracked.
* **Gimbal physics:**
  * *Auto* — the gimbal tunes itself: calm while the subject stands still, quicker as they walk
    or run, and quick when they are about to leave the frame. While it is on, the dead zone,
    Kp, feed-forward, speed and acceleration sliders are greyed out.
  * *Reset to defaults* — puts every gimbal and scene-cut setting back to how it shipped.
  * *Dead zone* — how far the subject may move before the frame follows (bigger = calmer).
  * *Smoothing / Kp* — how quickly the frame catches up (smaller = smoother, more lag).
  * *Feed-forward* — anticipates walking subjects so they don't drift off-centre.
  * *Max pan speed* and *acceleration* — cap whip pans after a false detection.
  * *Scene-cut sensitivity* — for edited videos and multi-camera switchers: the frame jumps to
    the subject after a cut instead of panning across it.
* **Subject lock & fallback:** HSV ranges for the outfit lock, minimum colour coverage, how long
  to hold the shot when the subject disappears, and what to do next (stay, return to centre,
  switch to the next person, or go to your **home anchor** — set it by clicking the podium).
* **Encoding & output:** resolution (Auto 720p–4K or a fixed standard size), frame-rate cap, hardware
  encoder (VideoToolbox, NVENC, VA-API, x264), bitrate, audio passthrough and audio delay.
* **Telemetry HUD:** capture FPS, AI time, render time, output FPS and dropped frames. If the AI
  time is high, lower the input size or analysis rate; if render time is high, lower the output
  resolution.
* **Profiles:** **Export Profile** saves everything as a `.holycrop.json` file (for example
  `Sunday_Main_Camera.holycrop.json`); **Import Profile** restores it on any computer.

---

## 8. Permissions and troubleshooting

**macOS**
* *"Apple could not verify Holy Crop" on first launch:* builds made without an Apple Developer
  ID are signed locally but not notarized. Open System Settings → Privacy & Security, scroll
  down to the Holy Crop message and click **Open Anyway** (on macOS 13 and 14 you can also
  Control-click the app → **Open**). macOS remembers the choice for that copy of the app.
* *Camera is black or missing:* System Settings → Privacy & Security → **Camera** → enable
  Holy Crop. Then quit and reopen Holy Crop.
* *"Source lost — reconnecting…" with a message:* the message says why. *Not supported by the
  device* means the chosen capture format doesn't fit that camera: pick *Auto* or one of the
  formats listed. If the camera is busy in another app (Zoom, FaceTime, the phone app's own
  preview), close it there.
* *iPhone doesn't appear:* same Apple ID, Wi-Fi and Bluetooth on, iPhone locked and in landscape
  near the Mac; or connect it with a cable.
* *Phone apps on Wi-Fi don't connect:* allow **Local Network** access for Holy Crop in Privacy
  & Security.
* *OBS shows a blank Syphon source:* update OBS to 32 or newer and Holy Crop to the latest
  version; or use the Local SRT output.

**Windows**
* *Camera in use:* close other apps using the camera (Teams, Zoom, the Camera app).
* *Camera blocked:* Settings → Privacy & security → **Camera** → allow desktop apps.
* *OBS has no Spout2 source:* install the Spout2 OBS plugin, or use Local SRT.

**Everywhere**
* *Online link fails:* click **Update Resolver** (sites change often), check the link in a
  browser, then try again. Live streams that just ended can't be reframed live.
* *Export is slow:* exports use the hardware encoder automatically; close other heavy apps and
  keep the batch to one item at a time. Without a hardware encoder Holy Crop falls back to the
  OpenH264 software encoder of its bundled FFmpeg.
* *Need a newer or different FFmpeg?* Holy Crop ships its own FFmpeg and each update brings the
  newest version. To use one you installed yourself (for example with x264), turn on
  **Settings → Use the FFmpeg installed on this computer**.
* *Where are my files?* Click **Show** in the notification after an export, or the folder
  icon next to a finished batch item.

---

## 9. Uninstalling Holy Crop

Open **Settings** (the sliders icon in the top bar) → **Uninstall Holy Crop…**, or choose
**Uninstall Holy Crop…** in the menu-bar / tray menu.

Holy Crop shows exactly what it will delete, then removes:

* your settings, profiles, imported models, the online link resolver and the batch queue;
* caches, temporary downloads and logs;
* the app's web view storage, saved window state and preferences;
* on macOS, the camera and microphone permissions you granted;
* the app itself (on Windows through its uninstaller; for the Linux package you are asked for
  your administrator password);
* anything left over from **VertiStage**, Holy Crop's earlier name, including an old
  `VertiStage.app` in Applications.

Coming from VertiStage? The first launch of Holy Crop moves your settings, profiles and
downloaded models over automatically, so you can simply delete the old app.

Two choices are yours:

* **Also delete my exported videos and recordings** removes the `Holy Crop` folder in your
  Videos folder. It is off by default — videos you saved anywhere else are never touched.
* **Remove the Holy Crop source from OBS** deletes the source Holy Crop added to your OBS
  scenes, if OBS is open.

Live output, exports and the batch queue are stopped first. When everything is removed,
Holy Crop shows a summary (listing anything it could not delete) and quits.
