// Window capture with the Windows Graphics Capture API (Windows 10 1803+).
// Capturing the window, and not the screen, means the overlay cannot capture
// itself, and the picture stays correct when the game window is covered.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use windows::core::{factory, Interface};
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Win32::Graphics::Direct3D11::{
    ID3D11Device, ID3D11DeviceContext, ID3D11Resource, ID3D11ShaderResourceView,
    ID3D11Texture2D,
};
use windows::Win32::System::WinRT::Direct3D11::{
    CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess,
};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;

/// One second of capture timestamps, in 100 ns ticks.
const RATE_TICKS: i64 = 10_000_000;
/// After this long without a frame, the game is not drawing: the rate is 0.
const QUIET: Duration = Duration::from_millis(400);

pub struct WindowCapture {
    pool: Direct3D11CaptureFramePool,
    _session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    texture: Option<ID3D11Texture2D>,
    srv: Option<ID3D11ShaderResourceView>,
    size: (u32, u32),
    last_ts: Option<i64>,
    interval: Option<f32>,
    /// Timestamps of the frames the game gave us, over the last second.
    stamps: VecDeque<i64>,
    last_at: Option<Instant>,
}

impl WindowCapture {
    pub fn new(device: &ID3D11Device, hwnd: windows::Win32::Foundation::HWND) -> Result<Self> {
        let item = create_item(hwnd)?;
        let dxgi: windows::Win32::Graphics::Dxgi::IDXGIDevice = device
            .cast()
            .map_err(|e| anyhow!("IDXGIDevice indisponible : {e}"))?;
        let inspectable = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .map_err(|e| anyhow!("appareil WinRT impossible : {e}"))?;
        let rt_device: IDirect3DDevice = inspectable
            .cast()
            .map_err(|e| anyhow!("appareil Direct3D WinRT impossible : {e}"))?;

        let size = item.Size().map_err(|e| anyhow!("taille de la fenetre : {e}"))?;
        if size.Width <= 0 || size.Height <= 0 {
            return Err(anyhow!("la fenetre cible est vide"));
        }

        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(
            &rt_device,
            DirectXPixelFormat::B8G8R8A8UIntNormalized,
            2,
            size,
        )
        .map_err(|e| anyhow!("creation du pool de capture impossible : {e}"))?;
        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| anyhow!("session de capture impossible : {e}"))?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        session
            .StartCapture()
            .map_err(|e| anyhow!("demarrage de la capture impossible : {e}"))?;

        Ok(Self {
            pool,
            _session: session,
            _item: item,
            texture: None,
            srv: None,
            size: (size.Width as u32, size.Height as u32),
            last_ts: None,
            interval: None,
            stamps: VecDeque::new(),
            last_at: None,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn srv(&self) -> Option<&ID3D11ShaderResourceView> {
        self.srv.as_ref()
    }

    pub fn texture(&self) -> Option<&ID3D11Texture2D> {
        self.texture.as_ref()
    }

    /// Smoothed delay between two captured frames, in seconds. It comes from
    /// the capture timestamps, so our own pacing does not distort it.
    pub fn frame_interval(&self) -> Option<f32> {
        self.interval
    }

    /// Frame rate of the game, from the timestamps of its own frames. It does
    /// not depend on how fast our overlay draws, so a slow filter pass or the
    /// vertical sync cannot change the figure.
    pub fn fps(&self) -> f32 {
        if self.stamps.len() < 2 {
            return 0.0;
        }
        if self.last_at.map(|at| at.elapsed() > QUIET).unwrap_or(true) {
            return 0.0;
        }
        let first = *self.stamps.front().expect("premier horodatage");
        let last = *self.stamps.back().expect("dernier horodatage");
        let span = (last - first) as f32 / RATE_TICKS as f32;
        if span <= 0.0 {
            return 0.0;
        }
        ((self.stamps.len() - 1) as f32 / span).min(1000.0)
    }

    /// Take every frame the pool holds, keep the newest. The old frames only
    /// feed the timestamps: dropping them would hide the game's real rate.
    fn drain(&mut self) -> Option<Direct3D11CaptureFrame> {
        let mut newest: Option<Direct3D11CaptureFrame> = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            if let Ok(stamp) = frame.SystemRelativeTime() {
                self.note(stamp.Duration);
            }
            if let Some(older) = newest.replace(frame) {
                let _ = older.Close();
            }
        }
        newest
    }

    /// Keep one second of frame timestamps, and the smoothed delay.
    fn note(&mut self, ticks: i64) {
        if let Some(previous) = self.last_ts {
            let delta = (ticks - previous) as f32 / 10_000_000.0;
            if delta > 0.0 && delta < 10.0 {
                self.interval = Some(match self.interval {
                    Some(old) => old * 0.85 + delta * 0.15,
                    None => delta,
                });
            }
        }
        self.last_ts = Some(ticks);
        self.stamps.push_back(ticks);
        while self.stamps.len() > 480 {
            self.stamps.pop_front();
        }
        if let Some(newest) = self.stamps.back().copied() {
            while let Some(oldest) = self.stamps.front() {
                if newest - *oldest > RATE_TICKS {
                    self.stamps.pop_front();
                } else {
                    break;
                }
            }
        }
        self.last_at = Some(Instant::now());
    }

    /// Copy the newest frame into our own texture. Returns false when no new
    /// frame is ready yet.
    pub fn update(&mut self, device: &ID3D11Device, ctx: &ID3D11DeviceContext) -> Result<bool> {
        let frame = match self.drain() {
            Some(frame) => frame,
            None => return Ok(false),
        };

        let content = frame.ContentSize()?;
        let width = content.Width.max(1) as u32;
        let height = content.Height.max(1) as u32;

        let result = (|| -> Result<()> {
            if self.texture.is_none() || self.size != (width, height) {
                self.create_target(device, width, height)?;
            }
            let surface = frame.Surface()?;
            let access: IDirect3DDxgiInterfaceAccess = surface
                .cast()
                .map_err(|e| anyhow!("surface DXGI indisponible : {e}"))?;
            let source: ID3D11Texture2D = unsafe { access.GetInterface() }
                .map_err(|e| anyhow!("texture de capture indisponible : {e}"))?;
            let target = self.texture.clone().expect("texture de destination");
            let target_res: ID3D11Resource = target.cast()?;
            let source_res: ID3D11Resource = source.cast()?;
            unsafe { ctx.CopyResource(&target_res, &source_res) };
            Ok(())
        })();

        let _ = frame.Close();
        result?;
        Ok(true)
    }

    fn create_target(&mut self, device: &ID3D11Device, width: u32, height: u32) -> Result<()> {
        let desc = windows::Win32::Graphics::Direct3D11::D3D11_TEXTURE2D_DESC {
            Width: width,
            Height: height,
            MipLevels: 1,
            ArraySize: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: windows::Win32::Graphics::Direct3D11::D3D11_USAGE_DEFAULT,
            BindFlags: windows::Win32::Graphics::Direct3D11::D3D11_BIND_SHADER_RESOURCE.0 as u32,
            ..Default::default()
        };
        let mut texture: Option<ID3D11Texture2D> = None;
        unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
        let texture = texture.ok_or_else(|| anyhow!("texture de capture non creee"))?;
        let resource: ID3D11Resource = texture.cast()?;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        unsafe { device.CreateShaderResourceView(&resource, None, Some(&mut srv)) }?;
        self.texture = Some(texture);
        self.srv = srv;
        self.size = (width, height);
        Ok(())
    }
}

fn create_item(hwnd: windows::Win32::Foundation::HWND) -> Result<GraphicsCaptureItem> {
    let interop: IGraphicsCaptureItemInterop =
        factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| anyhow!("API de capture indisponible (Windows 10 1803 est requis) : {e}"))?;
    unsafe { interop.CreateForWindow(hwnd) }
        .map_err(|e| anyhow!("capture de la fenetre refusee : {e}"))
}
