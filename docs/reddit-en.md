# Reddit post: FrameScale (English)

Image to upload: `assets/promo.png`

---

**Title**

FrameScale 2.0 - free, open-source tool that upscales windowed games to borderless fullscreen (8 filters, FPS panel, frame gen)

**Body**

FrameScale is a free Windows app I built in Rust. It takes a game running in windowed mode, upscales the game window with the filter you choose, and shows it borderless fullscreen. It only captures the game window with Windows Graphics Capture: there is no injection, no mod, no file touched in the game.

![FrameScale in one picture](https://raw.githubusercontent.com/Warfare01/framescale/main/assets/promo.png)

**What it does**

- **8 scaling filters**: FSR 1 (AMD), CAS (AMD), NIS (NVSharpen), Lanczos2, Integer, Sharp bilinear, Bicubic + CAS, and xBR for 2D and pixel art.
- **Borderless fullscreen** on the game window. The game keeps the mouse and the keyboard.
- **In-game FPS panel** (`Ctrl+Alt+O`): game FPS, generated FPS, total FPS, frame time, screen refresh rate, 10-second low, and a live graph.
- **10 ready presets**, your own presets, and one profile saved per game.
- **Frame generation (experimental)**: adds one blended frame between two captured frames when the game runs well below your screen rate. It has no motion model yet: it is a simple blend, with a guard against double images.
- **Global hotkeys**: start/stop, borderless, next filter, next preset, panel.
- **Notification area**: closing the window hides FrameScale. The game stays scaled.
- **4 languages**: English, French, Spanish, German.
- **Light**: about 100 MB of RAM, a 1.9 MB installer, nothing to install next to the graphics driver.

**How to use it**

1. Put the game in windowed mode.
2. Install FrameScale, choose the game window in the list, choose a preset, press Start.
3. Press `Ctrl+Alt+O` for the FPS panel.

No game to test it? Run `framescale.exe --demo`: a test window scrolls and gets upscaled fullscreen. `Esc` closes it.

**Good to know**

- Needs Windows 10 1803 or newer and a Direct3D 11 GPU (any brand). GPU load, temperature and clocks come from ADLX when an AMD driver is present.
- Exclusive fullscreen games cannot be captured. Use windowed or borderless windowed mode.
- It is not DLSS, FSR 3, FSR 4 or FSR frame generation. Those need engine data (depth, motion vectors) and injection into the game. FrameScale only sees the window picture.
- Frame generation is not Lossless Scaling's LSFG model. It is an experimental blend for now.
- No code, shader or name is taken from Lossless Scaling. FSR 1 and CAS use AMD's MIT headers, NIS follows NVIDIA's MIT NVSharpen algorithm, and xBR is a port of Hyllian's MIT xBR-lv2 shader.
- Free software under GPL-3.0.

**Download:** https://github.com/Warfare01/framescale/releases/latest

The code is on GitHub: https://github.com/Warfare01/framescale

Feedback is welcome. Tell me which filter you use and on what kind of game.
