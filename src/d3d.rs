// D3D11 device, runtime shader compilation, the upscaling pass and the
// swap chain used by the overlay window.

use std::ffi::CString;

use anyhow::{anyhow, Result};
use windows::core::{Interface, PCSTR};
use windows::Win32::Foundation::{HMODULE, HWND};
use windows::Win32::Graphics::Direct3D::Fxc::D3DCompile;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_UNKNOWN, D3D_FEATURE_LEVEL_10_0,
    D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST,
    ID3DBlob, ID3DInclude,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_ALPHA_MODE_IGNORE, DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::*;

use crate::settings::{Profile, ScaleMode};

const PRELUDE: &str = include_str!("shaders/prelude.hlsl");
const FFX_A: &str = include_str!("../third_party/raw/ffx_a.h");
const FSR1: &str = include_str!("../third_party/raw/ffx_fsr1.h");
const CAS: &str = include_str!("../third_party/raw/ffx_cas.h");
const ENTRY: &str = include_str!("shaders/entrypoints.hlsl");

/// Full HLSL source: prelude, the AMD headers (constants and filters), the
/// texture callbacks the CAS header needs, then our entry points.
fn shader_source() -> String {
    format!(
        "{PRELUDE}\n#define A_GPU 1\n#define A_HLSL 1\n{FFX_A}\n#define FSR_EASU_F 1\n#define FSR_RCAS_F 1\n{FSR1}\n"
    ) + "AF3 CasLoad(ASU2 p) { return srcTex.SampleLevel(linSamp, (float2(p) + 0.5) / texSize, 0).rgb; }\n\
void CasInput(inout AF1 r, inout AF1 g, inout AF1 b) { }\n"
        + &format!("{CAS}\n{ENTRY}")
}

fn compile(src: &str, entry: &str, target: &str) -> Result<Vec<u8>> {
    let entry = CString::new(entry)?;
    let target_name = target.to_string();
    let target = CString::new(target)?;
    let name = CString::new("framescale.hlsl")?;
    let mut blob: Option<ID3DBlob> = None;
    let mut errors: Option<ID3DBlob> = None;
    let result = unsafe {
        D3DCompile(
            src.as_ptr() as *const _,
            src.len(),
            PCSTR(name.as_ptr() as *const u8),
            None,
            None::<&ID3DInclude>,
            PCSTR(entry.as_ptr() as *const u8),
            PCSTR(target.as_ptr() as *const u8),
            0,
            0,
            &mut blob,
            Some(&mut errors),
        )
    };
    if result.is_err() {
        let text = errors
            .map(|b| unsafe {
                String::from_utf8_lossy(std::slice::from_raw_parts(
                    b.GetBufferPointer() as *const u8,
                    b.GetBufferSize(),
                ))
                .to_string()
            })
            .unwrap_or_else(|| "erreur inconnue".to_string());
        return Err(anyhow!(
            "compilation du shader {target_name} echouee : {text}"
        ));
    }
    let blob = blob.ok_or_else(|| anyhow!("shader {target_name} vide"))?;
    let bytes = unsafe {
        std::slice::from_raw_parts(blob.GetBufferPointer() as *const u8, blob.GetBufferSize())
    }
    .to_vec();
    Ok(bytes)
}

pub struct Device {
    pub device: ID3D11Device,
    pub ctx: ID3D11DeviceContext,
}

/// One draw request, to keep the argument list of `Scaler::draw` readable.
pub struct DrawRequest<'a> {
    pub src: &'a ID3D11ShaderResourceView,
    pub src_size: (u32, u32),
    pub target: &'a ID3D11RenderTargetView,
    pub dst: (u32, u32),
    pub profile: &'a Profile,
}

/// One GPU that D3D11 can use.
#[derive(Clone, Debug)]
pub struct AdapterInfo {
    pub index: i32,
    pub name: String,
    pub dedicated_mb: u64,
}

impl AdapterInfo {
    pub fn label(&self) -> String {
        if self.dedicated_mb > 0 {
            format!("{} ({} Mo)", self.name, self.dedicated_mb)
        } else {
            format!("{} (memoire partagee)", self.name)
        }
    }
}

pub fn list_adapters() -> Vec<AdapterInfo> {
    let mut list = Vec::new();
    let factory: IDXGIFactory1 = match unsafe { CreateDXGIFactory1() } {
        Ok(factory) => factory,
        Err(_) => return list,
    };
    let mut index = 0u32;
    loop {
        let adapter: IDXGIAdapter1 = match unsafe { factory.EnumAdapters1(index) } {
            Ok(adapter) => adapter,
            Err(_) => break,
        };
        if let Ok(desc) = unsafe { adapter.GetDesc1() } {
            let name = String::from_utf16_lossy(&desc.Description)
                .trim_end_matches('\0')
                .to_string();
            list.push(AdapterInfo {
                index: index as i32,
                name,
                dedicated_mb: (desc.DedicatedVideoMemory / (1024 * 1024)) as u64,
            });
        }
        index += 1;
    }
    list
}

impl Device {
    pub fn new() -> Result<Self> {
        Self::with_driver(D3D_DRIVER_TYPE_HARDWARE)
    }

    /// Device on one chosen GPU, or on the default GPU when index is negative.
    pub fn for_adapter(index: i32) -> Result<Self> {
        if index < 0 {
            return Self::new();
        }
        let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
        let adapter: IDXGIAdapter1 = unsafe { factory.EnumAdapters1(index as u32) }
            .map_err(|e| anyhow!("GPU {index} introuvable : {e}"))?;
        let adapter: IDXGIAdapter = adapter.cast()?;
        Self::create(Some(&adapter), D3D_DRIVER_TYPE_UNKNOWN)
    }

    pub fn with_driver(driver: D3D_DRIVER_TYPE) -> Result<Self> {
        Self::create(None, driver)
    }

    fn create(adapter: Option<&IDXGIAdapter>, driver: D3D_DRIVER_TYPE) -> Result<Self> {
        let levels = [
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_10_1,
            D3D_FEATURE_LEVEL_10_0,
        ];
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        unsafe {
            D3D11CreateDevice(
                adapter,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                Some(&levels),
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(|e| anyhow!("creation du peripherique GPU impossible : {e}"))?;
        let device = device.ok_or_else(|| anyhow!("GPU introuvable"))?;
        let ctx = context.ok_or_else(|| anyhow!("contexte GPU introuvable"))?;
        // The capture thread and the drawing thread share this device. Windows
        // then guards the calls itself instead of our own lock.
        if let Ok(multithread) = device.cast::<ID3D11Multithread>() {
            let _ = unsafe { multithread.SetMultithreadProtected(true) };
        }
        // A flip-model swap chain can queue up to three frames. One is enough
        // here: the picture reaches the screen one refresh sooner.
        if let Ok(dxgi) = device.cast::<IDXGIDevice1>() {
            let _ = unsafe { dxgi.SetMaximumFrameLatency(1) };
        }
        Ok(Self { device, ctx })
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Constants {
    src_origin: [f32; 2],
    src_size: [f32; 2],
    tex_size: [f32; 2],
    dst_size: [f32; 2],
    sharpness: f32,
    blend: f32,
    dst_origin: [f32; 2],
    fsr_con: [[u32; 4]; 4],
    fsr_rcas: [u32; 4],
    nis_con: [f32; 12],
    cas_con: [[u32; 4]; 2],
}

impl Default for Constants {
    fn default() -> Self {
        Self {
            src_origin: [0.0; 2],
            src_size: [1.0; 2],
            tex_size: [1.0; 2],
            dst_size: [1.0; 2],
            sharpness: 0.0,
            blend: 0.5,
            dst_origin: [0.0; 2],
            fsr_con: [[0; 4]; 4],
            fsr_rcas: [0; 4],
            nis_con: [0.0; 12],
            cas_con: [[0; 4]; 2],
        }
    }
}

/// Same maths as FsrEasuCon() from the AMD header, done on the CPU.
fn fsr_easu_con(in_w: f32, in_h: f32, out_w: f32, out_h: f32) -> [[u32; 4]; 4] {
    let f = |v: f32| v.to_bits();
    [
        [
            f(in_w / out_w),
            f(in_h / out_h),
            f(0.5 * in_w / out_w - 0.5),
            f(0.5 * in_h / out_h - 0.5),
        ],
        [f(1.0 / in_w), f(1.0 / in_h), f(1.0 / in_w), f(-1.0 / in_h)],
        [f(-1.0 / in_w), f(2.0 / in_h), f(1.0 / in_w), f(2.0 / in_h)],
        [f(0.0), f(4.0 / in_h), 0, 0],
    ]
}

/// The four blocks of constants that NVSharpen reads, built from the sharpness
/// slider the same way the NVIDIA SDK does it (SDR range).
fn nis_constants(sharpness: f32) -> [f32; 12] {
    let slider = sharpness.clamp(0.0, 1.0) - 0.5;
    let (max_scale, min_scale, limit_scale) = if slider >= 0.0 {
        (1.25, 1.25, 1.25)
    } else {
        (1.75, 1.0, 1.0)
    };
    let detect_ratio = 2.0 * 1127.0 / 1024.0;
    let detect_thres = 64.0 / 1024.0;
    let min_contrast = 2.0;
    let max_contrast = 10.0;
    let sharp_start_y = 0.45;
    let sharp_end_y = 0.9;
    let strength_min = (0.4 + slider * min_scale * 1.2).max(0.0);
    let strength_max = 1.6 + slider * max_scale * 1.8;
    let limit_min = (0.14 + slider * limit_scale * 0.32).max(0.1);
    let limit_max = 0.5 + slider * limit_scale * 0.6;
    [
        detect_ratio,
        detect_thres,
        min_contrast,
        1.0 / (max_contrast - min_contrast),
        1.0,
        1.0 / 255.0,
        sharp_start_y,
        1.0 / (sharp_end_y - sharp_start_y),
        strength_min,
        strength_max - strength_min,
        limit_min,
        limit_max - limit_min,
    ]
}

/// Same maths as CasSetup() from the AMD header, done on the CPU.
fn cas_constants(sharpness: f32) -> [[u32; 4]; 2] {
    let sharp = -1.0 / (8.0 + (5.0 - 8.0) * sharpness.clamp(0.0, 1.0));
    // CAS runs at 1:1 here: input and output pixels are the same size, so the
    // scaling terms are 1 and 0 (CasSetup: 0.5 * in / out - 0.5).
    [
        [1.0f32.to_bits(), 1.0f32.to_bits(), 0, 0],
        [sharp.to_bits(), (-sharp).to_bits(), 0, 0],
    ]
}

/// Same maths as FsrRcasCon(). `sharpness` is 0..1, 1 is the sharpest.
fn fsr_rcas_con(sharpness: f32) -> [u32; 4] {
    let stops = 1.0 - sharpness.clamp(0.0, 1.0);
    let linear = 2f32.powf(-stops);
    [linear.to_bits(), f32_to_half2(linear, linear), 0, 0]
}

fn f32_to_half_bits(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xFF) as i32 - 127 + 15;
    let mant = ((bits >> 13) & 0x3FF) as u16;
    if exp <= 0 {
        sign
    } else if exp >= 0x1F {
        sign | 0x7C00
    } else {
        sign | ((exp as u16) << 10) | mant
    }
}

fn f32_to_half2(a: f32, b: f32) -> u32 {
    (f32_to_half_bits(a) as u32) | ((f32_to_half_bits(b) as u32) << 16)
}

struct MidTarget {
    width: u32,
    height: u32,
    rtv: ID3D11RenderTargetView,
    srv: ID3D11ShaderResourceView,
}

pub struct Scaler {
    vs: ID3D11VertexShader,
    ps_integer: ID3D11PixelShader,
    ps_lanczos: ID3D11PixelShader,
    ps_easu: ID3D11PixelShader,
    ps_rcas: ID3D11PixelShader,
    ps_nvsharpen: ID3D11PixelShader,
    ps_cas: ID3D11PixelShader,
    ps_sharp: ID3D11PixelShader,
    ps_bicubic: ID3D11PixelShader,
    ps_xbr: ID3D11PixelShader,
    ps_blend: ID3D11PixelShader,
    sampler_lin: ID3D11SamplerState,
    sampler_point: ID3D11SamplerState,
    constants: ID3D11Buffer,
    mid: Option<MidTarget>,
}

fn create_texture(
    device: &ID3D11Device,
    width: u32,
    height: u32,
    bind: u32,
) -> Result<ID3D11Texture2D> {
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
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: bind,
        ..Default::default()
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    unsafe { device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
    texture.ok_or_else(|| anyhow!("texture GPU non creee"))
}

impl Scaler {
    pub fn new(device: &ID3D11Device) -> Result<Self> {
        let src = shader_source();
        let vs_blob = compile(&src, "VSMain", "vs_5_0")?;
        let ps_integer = compile(&src, "PSInteger", "ps_5_0")?;
        let ps_lanczos = compile(&src, "PSLanczos", "ps_5_0")?;
        let ps_easu = compile(&src, "PSEasu", "ps_5_0")?;
        let ps_rcas = compile(&src, "PSRcas", "ps_5_0")?;
        let ps_nvsharpen = compile(&src, "PSNvSharpen", "ps_5_0")?;
        let ps_cas = compile(&src, "PSCas", "ps_5_0")?;
        let ps_sharp = compile(&src, "PSSharpBilinear", "ps_5_0")?;
        let ps_bicubic = compile(&src, "PSBicubicCas", "ps_5_0")?;
        let ps_xbr = compile(&src, "PSXbr", "ps_5_0")?;
        let ps_blend = compile(&src, "PSBlend", "ps_5_0")?;

        let make_sampler = |filter: D3D11_FILTER| -> Result<ID3D11SamplerState> {
            let desc = D3D11_SAMPLER_DESC {
                Filter: filter,
                AddressU: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressV: D3D11_TEXTURE_ADDRESS_CLAMP,
                AddressW: D3D11_TEXTURE_ADDRESS_CLAMP,
                ComparisonFunc: D3D11_COMPARISON_NEVER,
                MinLOD: 0.0,
                MaxLOD: f32::MAX,
                ..Default::default()
            };
            let mut state: Option<ID3D11SamplerState> = None;
            unsafe { device.CreateSamplerState(&desc, Some(&mut state)) }
                .map_err(|e| anyhow!("creation du sampler impossible : {e}"))?;
            state.ok_or_else(|| anyhow!("sampler non cree"))
        };

        let cb_desc = D3D11_BUFFER_DESC {
            ByteWidth: std::mem::size_of::<Constants>() as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };

        unsafe {
            let mut vs: Option<ID3D11VertexShader> = None;
            device.CreateVertexShader(&vs_blob, None::<&ID3D11ClassLinkage>, Some(&mut vs))?;

            let make_ps = |bytes: &[u8]| -> Result<ID3D11PixelShader> {
                let mut ps: Option<ID3D11PixelShader> = None;
                device.CreatePixelShader(bytes, None::<&ID3D11ClassLinkage>, Some(&mut ps))?;
                ps.ok_or_else(|| anyhow!("pixel shader non cree"))
            };

            let mut constants: Option<ID3D11Buffer> = None;
            device.CreateBuffer(&cb_desc, None, Some(&mut constants))?;

            Ok(Self {
                vs: vs.ok_or_else(|| anyhow!("vertex shader non cree"))?,
                ps_integer: make_ps(&ps_integer)?,
                ps_lanczos: make_ps(&ps_lanczos)?,
                ps_easu: make_ps(&ps_easu)?,
                ps_rcas: make_ps(&ps_rcas)?,
                ps_nvsharpen: make_ps(&ps_nvsharpen)?,
                ps_cas: make_ps(&ps_cas)?,
                ps_sharp: make_ps(&ps_sharp)?,
                ps_bicubic: make_ps(&ps_bicubic)?,
                ps_xbr: make_ps(&ps_xbr)?,
                ps_blend: make_ps(&ps_blend)?,
                sampler_lin: make_sampler(D3D11_FILTER_MIN_MAG_MIP_LINEAR)?,
                sampler_point: make_sampler(D3D11_FILTER_MIN_MAG_MIP_POINT)?,
                constants: constants.ok_or_else(|| anyhow!("constant buffer non cree"))?,
                mid: None,
            })
        }
    }

    /// Draw `request.src` into `request.target` with the selected method.
    pub fn draw(
        &mut self,
        device: &ID3D11Device,
        ctx: &ID3D11DeviceContext,
        request: DrawRequest<'_>,
    ) -> Result<()> {
        let DrawRequest {
            src,
            src_size,
            target,
            dst,
            profile,
        } = request;
        if src_size.0 == 0 || src_size.1 == 0 || dst.0 == 0 || dst.1 == 0 {
            return Ok(());
        }
        let (view_w, view_h, view_x, view_y) = viewport(profile, src_size, dst);
        let sharpness = profile.sharpness.clamp(0.0, 1.0);

        let mut constants = Constants {
            src_origin: [0.0, 0.0],
            src_size: [src_size.0 as f32, src_size.1 as f32],
            tex_size: [src_size.0 as f32, src_size.1 as f32],
            dst_size: [view_w as f32, view_h as f32],
            // The first pass draws into the intermediate image at (0, 0).
            dst_origin: [0.0, 0.0],
            sharpness,
            ..Default::default()
        };
        constants.fsr_con = fsr_easu_con(
            src_size.0 as f32,
            src_size.1 as f32,
            view_w as f32,
            view_h as f32,
        );
        constants.fsr_rcas = fsr_rcas_con(sharpness);
        constants.nis_con = nis_constants(sharpness);
        constants.cas_con = cas_constants(sharpness);

        unsafe { ctx.ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0]) };

        if profile.mode.uses_two_passes() {
            self.ensure_mid(device, view_w, view_h)?;
            let (mid_rtv, mid_srv) = {
                let mid = self.mid.as_ref().expect("cible intermediaire");
                (mid.rtv.clone(), mid.srv.clone())
            };
            // FSR 1 does EASU then RCAS. NIS and CAS upscale with Lanczos, then
            // run their sharpening on the result.
            let (first_ps, second_ps) = match profile.mode {
                ScaleMode::Fsr1 => (&self.ps_easu, &self.ps_rcas),
                ScaleMode::Cas => (&self.ps_lanczos, &self.ps_cas),
                _ => (&self.ps_lanczos, &self.ps_nvsharpen),
            };
            self.render_pass(
                ctx,
                src,
                &mid_rtv,
                (0, 0, view_w, view_h),
                first_ps,
                &self.sampler_lin,
                &constants,
            )?;
            // Second pass reads the intermediate image, which has the size of
            // the viewport, so the region is the whole texture.
            let mut second = constants;
            let size = [view_w as f32, view_h as f32];
            second.src_origin = [0.0, 0.0];
            second.src_size = size;
            second.tex_size = size;
            second.dst_size = size;
            // The sharpening pass draws inside the picture area, which starts
            // below or right of the target corner when black bars are kept.
            // RCAS counts its pixel from there.
            second.dst_origin = [view_x as f32, view_y as f32];
            self.render_pass(
                ctx,
                &mid_srv,
                target,
                (view_x, view_y, view_w, view_h),
                second_ps,
                &self.sampler_lin,
                &second,
            )?;
        } else {
            let (ps, sampler) = match profile.mode {
                ScaleMode::Integer => (&self.ps_integer, &self.sampler_point),
                ScaleMode::Lanczos => (&self.ps_lanczos, &self.sampler_lin),
                ScaleMode::Nis => (&self.ps_nvsharpen, &self.sampler_lin),
                ScaleMode::Cas => (&self.ps_cas, &self.sampler_lin),
                ScaleMode::SharpBilinear => (&self.ps_sharp, &self.sampler_lin),
                ScaleMode::BicubicCas => (&self.ps_bicubic, &self.sampler_lin),
                ScaleMode::Xbr => (&self.ps_xbr, &self.sampler_point),
                ScaleMode::Fsr1 => (&self.ps_easu, &self.sampler_lin),
            };
            let mut direct = constants;
            direct.dst_origin = [view_x as f32, view_y as f32];
            self.render_pass(
                ctx,
                src,
                target,
                (view_x, view_y, view_w, view_h),
                ps,
                sampler,
                &direct,
            )?;
        }
        Ok(())
    }

    fn ensure_mid(&mut self, device: &ID3D11Device, width: u32, height: u32) -> Result<()> {
        if let Some(mid) = &self.mid {
            if mid.width == width && mid.height == height {
                return Ok(());
            }
        }
        let texture = create_texture(
            device,
            width,
            height,
            (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        )?;
        let resource: ID3D11Resource = texture.cast()?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        let mut srv: Option<ID3D11ShaderResourceView> = None;
        unsafe {
            device.CreateRenderTargetView(&resource, None, Some(&mut rtv))?;
            device.CreateShaderResourceView(&resource, None, Some(&mut srv))?;
        }
        self.mid = Some(MidTarget {
            width,
            height,
            rtv: rtv.ok_or_else(|| anyhow!("vue de rendu non creee"))?,
            srv: srv.ok_or_else(|| anyhow!("vue de ressource non creee"))?,
        });
        Ok(())
    }

    fn upload_constants(&self, ctx: &ID3D11DeviceContext, constants: &Constants) -> Result<()> {
        let buffer: ID3D11Resource = self.constants.cast()?;
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(
                &buffer,
                0,
                D3D11_MAP_WRITE_DISCARD,
                0,
                Some(&mut mapped),
            )?;
            std::ptr::copy_nonoverlapping(
                constants as *const Constants as *const u8,
                mapped.pData as *mut u8,
                std::mem::size_of::<Constants>(),
            );
            ctx.Unmap(&buffer, 0);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn render_pass(
        &self,
        ctx: &ID3D11DeviceContext,
        src: &ID3D11ShaderResourceView,
        target: &ID3D11RenderTargetView,
        viewport_rect: (i32, i32, u32, u32),
        ps: &ID3D11PixelShader,
        sampler: &ID3D11SamplerState,
        constants: &Constants,
    ) -> Result<()> {
        let (x, y, w, h) = viewport_rect;
        let vp = D3D11_VIEWPORT {
            TopLeftX: x as f32,
            TopLeftY: y as f32,
            Width: w as f32,
            Height: h as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        self.upload_constants(ctx, constants)?;
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None::<&ID3D11DepthStencilView>);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(ps, None);
            ctx.PSSetShaderResources(0, Some(&[Some(src.clone())]));
            // The shaders declare both s0 and s1, so bind the active sampler to both.
            ctx.PSSetSamplers(
                0,
                Some(&[Some(sampler.clone()), Some(sampler.clone())]),
            );
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            ctx.Draw(3, 0);
        }
        Ok(())
    }

    /// Crossfade `first` and `second` into `target` at capture resolution.
    /// Placeholder for frame generation until a model is plugged in.
    pub fn blend(
        &self,
        ctx: &ID3D11DeviceContext,
        first: &ID3D11ShaderResourceView,
        second: &ID3D11ShaderResourceView,
        target: &ID3D11RenderTargetView,
        size: (u32, u32),
        factor: f32,
    ) -> Result<()> {
        if size.0 == 0 || size.1 == 0 {
            return Ok(());
        }
        let constants = Constants {
            blend: factor,
            ..Default::default()
        };
        self.upload_constants(ctx, &constants)?;
        let vp = D3D11_VIEWPORT {
            TopLeftX: 0.0,
            TopLeftY: 0.0,
            Width: size.0 as f32,
            Height: size.1 as f32,
            MinDepth: 0.0,
            MaxDepth: 1.0,
        };
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None::<&ID3D11DepthStencilView>);
            ctx.RSSetViewports(Some(&[vp]));
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            ctx.VSSetShader(&self.vs, None);
            ctx.PSSetShader(&self.ps_blend, None);
            ctx.PSSetShaderResources(0, Some(&[Some(first.clone()), Some(second.clone())]));
            ctx.PSSetSamplers(
                0,
                Some(&[Some(self.sampler_lin.clone()), Some(self.sampler_lin.clone())]),
            );
            ctx.PSSetConstantBuffers(0, Some(&[Some(self.constants.clone())]));
            ctx.Draw(3, 0);
        }
        Ok(())
    }
}

/// Where the picture goes inside the overlay: full screen, aspect fit, or an
/// integer ratio with black bars.
pub(crate) fn viewport(profile: &Profile, src: (u32, u32), dst: (u32, u32)) -> (u32, u32, i32, i32) {
    // Whole blocks only with "Keep the ratio": the largest integer ratio that
    // fits, centred, with black bars. With "Fill the screen" the picture covers
    // the whole target: nearest-neighbour sampling keeps hard pixels, with some
    // uneven blocks when the ratio is not whole.
    if profile.mode == ScaleMode::Integer && profile.aspect == crate::settings::AspectMode::Aspect {
        let kx = dst.0 / src.0.max(1);
        let ky = dst.1 / src.1.max(1);
        let k = kx.min(ky);
        if k >= 1 {
            let w = src.0 * k;
            let h = src.1 * k;
            if w <= dst.0 && h <= dst.1 {
                return (w, h, ((dst.0 - w) / 2) as i32, ((dst.1 - h) / 2) as i32);
            }
        }
        // Source larger than the target: no whole ratio fits. Fall through to
        // keep the shape of the picture instead of stretching it.
    }
    if profile.aspect == crate::settings::AspectMode::Aspect {
        let scale = (dst.0 as f32 / src.0.max(1) as f32).min(dst.1 as f32 / src.1.max(1) as f32);
        let w = ((src.0 as f32 * scale).round() as u32).clamp(1, dst.0);
        let h = ((src.1 as f32 * scale).round() as u32).clamp(1, dst.1);
        return (w, h, ((dst.0 - w) / 2) as i32, ((dst.1 - h) / 2) as i32);
    }
    (dst.0, dst.1, 0, 0)
}

pub struct Presenter {
    swap: IDXGISwapChain1,
    pub rtv: ID3D11RenderTargetView,
    pub width: u32,
    pub height: u32,
    allow_tearing: bool,
}

impl Presenter {
    pub fn new(
        device: &ID3D11Device,
        hwnd: HWND,
        width: u32,
        height: u32,
        allow_tearing: bool,
    ) -> Result<Self> {
        let factory: IDXGIFactory2 = unsafe { CreateDXGIFactory1() }
            .map_err(|e| anyhow!("creation de la fabrique DXGI impossible : {e}"))?;
        unsafe {
            let _ = factory.MakeWindowAssociation(hwnd, DXGI_MWA_NO_ALT_ENTER);
        }
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: width,
            Height: height,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            Stereo: windows::Win32::Foundation::BOOL(0),
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            AlphaMode: DXGI_ALPHA_MODE_IGNORE,
            Flags: if allow_tearing {
                DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING.0 as u32
            } else {
                0
            },
        };
        let swap = unsafe {
            factory.CreateSwapChainForHwnd(device, hwnd, &desc, None, None::<&IDXGIOutput>)
        }
        .map_err(|e| anyhow!("creation du swap chain impossible : {e}"))?;
        let back: ID3D11Texture2D = unsafe { swap.GetBuffer(0) }?;
        let resource: ID3D11Resource = back.cast()?;
        let mut rtv: Option<ID3D11RenderTargetView> = None;
        unsafe { device.CreateRenderTargetView(&resource, None, Some(&mut rtv)) }?;
        Ok(Self {
            swap,
            rtv: rtv.ok_or_else(|| anyhow!("vue de rendu du swap chain non creee"))?,
            width,
            height,
            allow_tearing,
        })
    }

    /// Show the back buffer. With `vsync`, the call waits for the screen
    /// refresh: the loop is paced by the screen itself, with no dropped frame.
    /// Without it, the picture is shown at once, with tearing when allowed.
    pub fn present(&self, vsync: bool) -> Result<()> {
        let (interval, flags) = if vsync {
            (1, DXGI_PRESENT(0))
        } else if self.allow_tearing {
            (0, DXGI_PRESENT_ALLOW_TEARING)
        } else {
            (0, DXGI_PRESENT(0))
        };
        let hr = unsafe { self.swap.Present(interval, flags) };
        if hr.is_ok() {
            Ok(())
        } else {
            Err(anyhow!("Present a echoue : code {:#x}", hr.0))
        }
    }
}
