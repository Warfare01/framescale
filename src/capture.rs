// Window capture with the Windows Graphics Capture API (Windows 10 1803+).
// Capturing the window, and not the screen, means the overlay cannot capture
// itself, and the picture stays correct when the game window is covered.

use std::collections::VecDeque;
use std::ffi::c_void;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use windows::core::{factory, IInspectable, Interface};
use windows::Foundation::TypedEventHandler;
use windows::Graphics::Capture::{
    Direct3D11CaptureFrame, Direct3D11CaptureFramePool, GraphicsCaptureItem,
    GraphicsCaptureSession,
};
use windows::Graphics::SizeInt32;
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

/// 100 ns ticks in one second.
const TICKS_PER_SEC: i64 = 10_000_000;
/// Half a second of capture timestamps, in the same ticks. Short enough to
/// show a dip, long enough not to flicker.
const RATE_TICKS: i64 = TICKS_PER_SEC / 2;
/// After this long without a frame, the game is not drawing: the rate is 0.
const QUIET: Duration = Duration::from_millis(400);

/// Wakes the capture thread as soon as Windows delivers a frame. A short
/// sleep would wait for the system clock tick (about 15.6 ms on Windows by
/// default), which caps a fast game near 60 frames a second.
#[derive(Default)]
pub struct FrameSignal {
    ready: Mutex<bool>,
    wake: Condvar,
}

impl FrameSignal {
    pub fn notify(&self) {
        if let Ok(mut ready) = self.ready.lock() {
            *ready = true;
            self.wake.notify_all();
        }
    }

    /// Wait for the next frame or for the timeout, whichever comes first.
    /// True when woken by a frame.
    pub fn wait(&self, timeout: Duration) -> bool {
        let Ok(guard) = self.ready.lock() else {
            return false;
        };
        let deadline = Instant::now() + timeout;
        let mut ready = guard;
        loop {
            if *ready {
                *ready = false;
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            match self.wake.wait_timeout(ready, left) {
                Ok((guard, result)) => {
                    ready = guard;
                    if result.timed_out() && !*ready {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    }
}

pub struct WindowCapture {
    pool: Direct3D11CaptureFramePool,
    rt_device: IDirect3DDevice,
    _session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    signal: Arc<FrameSignal>,
    texture: Option<ID3D11Texture2D>,
    srv: Option<ID3D11ShaderResourceView>,
    size: (u32, u32),
    last_ts: Option<i64>,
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
        // Windows tells us when a frame is ready, so the capture thread waits
        // on this signal instead of polling with a 1 ms sleep. A sleep waits
        // for the system clock tick, about 15.6 ms, and a fast game would be
        // held near 60 frames a second.
        let signal = Arc::new(FrameSignal::default());
        let handler_signal = signal.clone();
        let _arrived = pool
            .FrameArrived(&TypedEventHandler::<
                Direct3D11CaptureFramePool,
                IInspectable,
            >::new(move |_, _| {
                handler_signal.notify();
                Ok(())
            }))
            .map_err(|e| anyhow!("surveillance des images impossible : {e}"))?;
        let session = pool
            .CreateCaptureSession(&item)
            .map_err(|e| anyhow!("session de capture impossible : {e}"))?;
        let _ = session.SetIsCursorCaptureEnabled(false);
        let _ = session.SetIsBorderRequired(false);
        // Without this call Windows 11 24H2 gives about 60 frames a second.
        let unthrottled = ask_every_frame(&session);
        crate::settings::log(&format!(
            "capture : intervalle mini {} ({unthrottled})",
            if unthrottled { "applique" } else { "non disponible" }
        ));
        session.StartCapture().map_err(|e| {
            anyhow!(
                "demarrage de la capture impossible : {e}. Si le jeu est en plein ecran exclusif, mets-le en mode fenetre ou plein ecran fenetre, ou utilise le bouton Mettre le jeu en fenetre"
            )
        })?;

        Ok(Self {
            pool,
            rt_device,
            _session: session,
            _item: item,
            signal,
            texture: None,
            srv: None,
            size: (size.Width as u32, size.Height as u32),
            last_ts: None,
            stamps: VecDeque::new(),
            last_at: None,
        })
    }

    /// Handle that wakes a waiting thread when Windows delivers a frame.
    pub fn signal(&self) -> Arc<FrameSignal> {
        self.signal.clone()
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
        let span = (last - first) as f32 / TICKS_PER_SEC as f32;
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

    /// Keep one second of frame timestamps.
    fn note(&mut self, ticks: i64) {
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
        if content.Width <= 0 || content.Height <= 0 {
            let _ = frame.Close();
            return Ok(false);
        }
        let width = content.Width as u32;
        let height = content.Height as u32;
        if self.size != (width, height) {
            // The window changed size (borderless switch, game resolution, user
            // resize). The pool keeps its creation size until it is recreated;
            // without this the capture stays clipped to the old size and the
            // picture loses pixels.
            let _ = frame.Close();
            let size = SizeInt32 {
                Width: width as i32,
                Height: height as i32,
            };
            self.pool
                .Recreate(
                    &self.rt_device,
                    DirectXPixelFormat::B8G8R8A8UIntNormalized,
                    2,
                    size,
                )
                .map_err(|e| anyhow!("redimensionnement de la capture impossible : {e}"))?;
            self.size = (width, height);
            self.texture = None;
            self.srv = None;
            crate::settings::log(&format!(
                "capture : fenetre redimensionnee, capture en {width}x{height}"
            ));
            return Ok(false);
        }

        let result = (|| -> Result<()> {
            if self.texture.is_none() {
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

/// Windows 11 24H2 (build 26100) lets the desktop composer hold a capture
/// session to about 60 frames a second, unless the session asks for a shorter
/// interval. The property sits on IGraphicsCaptureSession5, which this version
/// of the Windows crate does not know, so the call is written by hand. It
/// fails quietly on older Windows.
fn ask_every_frame(session: &GraphicsCaptureSession) -> bool {
    use windows::core::GUID;

    const IID_SESSION5: GUID = GUID::from_u128(0x67c0_ea62_1f85_5061_925a_239b_e0ac_09cb);
    // IInspectable fills slots 0 to 5: the getter is 6, the setter is 7.
    const SLOT_RELEASE: usize = 2;
    const SLOT_SET_MIN_UPDATE: usize = 7;

    type Query = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
    type SetInterval = unsafe extern "system" fn(*mut c_void, i64) -> i32;
    type Release = unsafe extern "system" fn(*mut c_void) -> u32;

    unsafe {
        let source = windows::core::Interface::as_raw(session);
        if source.is_null() {
            return false;
        }
        let source_vtbl = *(source as *mut *const usize);
        if source_vtbl.is_null() {
            return false;
        }
        let query: Query = std::mem::transmute(*source_vtbl);
        let mut raw: *mut c_void = std::ptr::null_mut();
        if query(source, &IID_SESSION5, &mut raw) < 0 || raw.is_null() {
            return false;
        }
        let vtable = *(raw as *mut *const usize);
        if vtable.is_null() {
            return false;
        }
        let set: SetInterval = std::mem::transmute(*vtable.add(SLOT_SET_MIN_UPDATE));
        // TimeSpan counts 100 ns ticks: ask for a frame every 100 microseconds
        // at most, so only the screen limits the delivery.
        let applied = set(raw, 1_000) >= 0;
        let release: Release = std::mem::transmute(*vtable.add(SLOT_RELEASE));
        let _ = release(raw);
        applied
    }
}

fn create_item(hwnd: windows::Win32::Foundation::HWND) -> Result<GraphicsCaptureItem> {
    let interop: IGraphicsCaptureItemInterop =
        factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()
            .map_err(|e| anyhow!("API de capture indisponible (Windows 10 1803 est requis) : {e}"))?;
    unsafe { interop.CreateForWindow(hwnd) }.map_err(|e| {
        anyhow!(
            "capture de la fenetre refusee : {e}. Si le jeu est en plein ecran exclusif, mets-le en mode fenetre ou utilise le bouton Mettre le jeu en fenetre. Si le jeu tourne en administrateur, lance FrameScale en administrateur"
        )
    })
}
