// Headless check: compile the shaders, upscale a test pattern with every
// method, read the result back and check that it is plausible.
// Run with: framescale.exe --selftest

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use anyhow::{anyhow, Result};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateSolidBrush, DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetClientRect, GetWindowLongPtrW,
    GetWindowRect, HMENU, FindWindowW, IsWindowVisible, PeekMessageW, RegisterClassW, SetWindowPos,
    ShowWindow, TranslateMessage, UnregisterClassW, GWL_STYLE, HWND_TOP, MSG, PM_REMOVE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SW_HIDE, SW_SHOWNOACTIVATE, WM_DESTROY, WM_PAINT,
    WNDCLASSW, WS_CAPTION, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC,
};

use crate::d3d::{Device, Scaler};
use crate::settings::{AspectMode, Profile, ScaleMode};

const SRC_W: u32 = 320;
const SRC_H: u32 = 180;
const DST_W: u32 = 1280;
const DST_H: u32 = 720;

pub fn run() -> Result<String> {
    let (device, driver) = match Device::with_driver(D3D_DRIVER_TYPE_HARDWARE) {
        Ok(device) => (device, "GPU"),
        Err(_) => (Device::with_driver(D3D_DRIVER_TYPE_WARP)?, "WARP (logiciel)"),
    };
    let out_dir = std::env::temp_dir().join("framescale-selftest");
    std::fs::create_dir_all(&out_dir)?;

    let adapters = crate::d3d::list_adapters();
    let amd_line = match crate::win::amd_software() {
        Some(amd) => format!(
            "AMD Software : {} {} (pilote {})",
            amd.edition, amd.version, amd.driver
        ),
        None => "AMD Software : non detecte".to_string(),
    };

    let adlx_line = match crate::adlx::probe() {
        Ok(text) => format!("ADLX : {text}"),
        Err(err) => format!("ADLX : indisponible ({err}#)"),
    };

    let adapter_line = match adapters.first() {
        Some(first) => match Device::for_adapter(first.index) {
            Ok(_) => format!(
                "{} carte(s) : GPU 0 utilisable, {}",
                adapters.len(),
                first.label()
            ),
            Err(err) => format!("{} carte(s) : GPU 0 refusee ({err})", adapters.len()),
        },
        None => "aucune carte listee".to_string(),
    };

    let source = create_source(&device)?;
    let mut scaler = Scaler::new(&device.device)?;

    let target = create_target(&device, DST_W, DST_H)?;
    let staging = create_staging(&device, DST_W, DST_H)?;

    let mut hashes: Vec<(ScaleMode, u64)> = Vec::new();
    let mut lines: Vec<String> = Vec::new();

    for mode in ScaleMode::ALL {
        let profile = Profile {
            mode,
            sharpness: 0.4,
            ..Profile::default()
        };
        let params = crate::d3d::DrawRequest {
            src: &source.srv,
            src_size: (SRC_W, SRC_H),
            target: &target.rtv,
            dst: (DST_W, DST_H),
            profile: &profile,
        };
        scaler.draw(&device.device, &device.ctx, params)?;

        let pixels = read_back(&device, &target.texture, &staging, DST_W, DST_H)?;
        let hash = fnv(&pixels);
        let mean = pixels.iter().map(|v| *v as u64).sum::<u64>() as f64 / pixels.len() as f64;
        let bmp = out_dir.join(format!("{}.bmp", slug(mode)));
        write_bmp(&bmp, DST_W, DST_H, &pixels)?;
        lines.push(format!(
            "{:<12} moyenne {:6.1}  empreinte {hash:016x}  -> {}",
            mode.label(),
            mean,
            bmp.display()
        ));
        if mean < 1.0 {
            return Err(anyhow!("{} produit une image noire", mode.label()));
        }
        if mode == ScaleMode::Integer {
            check_integer_blocks(&pixels, 4)?;
            lines.push("             blocs 4x4 uniformes : ok".to_string());
        }
        hashes.push((mode, hash));
    }

    for i in 0..hashes.len() {
        for j in (i + 1)..hashes.len() {
            if hashes[i].1 == hashes[j].1 {
                return Err(anyhow!(
                    "{} et {} donnent la meme image",
                    hashes[i].0.label(),
                    hashes[j].0.label()
                ));
            }
        }
    }

    let nis_line = sharpen_smoke(&device, &mut scaler, &source, ScaleMode::Nis)?;
    let cas_line = sharpen_smoke(&device, &mut scaler, &source, ScaleMode::Cas)?;
    let aspect_line = aspect_offset_check(&device, &mut scaler, &source)?;
    let integer_fill_line = integer_fill_check(&device, &mut scaler, &source)?;
    let blend_line = blend_smoke(&device, &mut scaler, &source)?;
    let capture_line = capture_smoke(&device, &mut scaler)?;
    let stats_line = crate::overlay::stats_smoke()?;
    let stats_toggle_line = stats_toggle_smoke()?;
    let window_mode_line = window_modes_check()?;
    let pixels_line = pixels_check()?;
    let window_pick_line = window_pick_check()?;
    let hidden_line = hidden_window_check()?;
    let z_order_line = z_order_check()?;
    let rates_line = rates_check()?;
    let preset_line = presets_check()?;
    let hotkey_line = crate::hotkeys::check().map_err(|err| anyhow!(err))?;

    Ok(format!(
        "pilote : {driver}\n{amd_line}\n{adlx_line}\n{adapter_line}\nshaders compiles, {} methodes rendues\n{}\n{nis_line}\n{cas_line}\n{aspect_line}\n{integer_fill_line}\n{blend_line}\n{capture_line}\n{stats_line}\n{stats_toggle_line}\n{window_mode_line}\n{pixels_line}\n{window_pick_line}\n{hidden_line}\n{z_order_line}\n{rates_line}\n{preset_line}\n{hotkey_line}",
        ScaleMode::ALL.len(),
        lines.join("\n")
    ))
}

/// Every preset must keep the game and the hotkeys, stay in range, and differ
/// from the other presets.
fn presets_check() -> Result<String> {
    let mut seen: Vec<String> = Vec::new();
    for preset in crate::settings::Preset::ALL {
        let mut profile = Profile {
            exe: "game.exe".to_string(),
            ..Profile::default()
        };
        preset.apply(&mut profile);
        if profile.exe != "game.exe" {
            return Err(anyhow!(
                "le prereglage {} a change le jeu vise",
                preset.label()
            ));
        }
        if !(0.0..=1.0).contains(&profile.sharpness) {
            return Err(anyhow!(
                "le prereglage {} sort de la plage de nettete",
                preset.label()
            ));
        }
        if !profile.mode.needs_sharpness() && profile.sharpness != 0.0 {
            return Err(anyhow!(
                "le prereglage {} demande une nettete sur le mode entier",
                preset.label()
            ));
        }
        let key = format!(
            "{}|{:.2}|{}|{}|{}|{}|{}",
            profile.mode.label(),
            profile.sharpness,
            profile.vsync,
            profile.allow_tearing,
            profile.frame_gen,
            profile.aspect.label(),
            profile.show_stats
        );
        if seen.contains(&key) {
            return Err(anyhow!(
                "deux prereglages donnent le meme resultat ({})",
                preset.label()
            ));
        }
        seen.push(key);
    }

    // A saved preset must survive the file, keep the game and the hotkeys of
    // the profile it lands on, and come back with its own picture settings.
    let mut settings = crate::settings::Settings::default();
    let mut saved_source = Profile {
        exe: "game.exe".to_string(),
        mode: ScaleMode::Cas,
        sharpness: 0.72,
        vsync: false,
        ..Profile::default()
    };
    saved_source.cycle_preset.key = 0x51; // Q
    settings.upsert_preset("Mon reglage", &saved_source);
    let text = serde_json::to_string(&settings)?;
    let back: crate::settings::Settings = serde_json::from_str(&text)?;
    let choice = back
        .find_preset("Mon reglage")
        .ok_or_else(|| anyhow!("le preset enregistre n'est pas relu"))?;
    let mut target = Profile {
        exe: "autre.exe".to_string(),
        toggle_stats: crate::settings::Hotkey {
            key: 0x5A, // Z
            ..crate::settings::Hotkey::default()
        },
        ..Profile::default()
    };
    back.apply_preset(&choice, &mut target);
    if target.mode != ScaleMode::Cas || (target.sharpness - 0.72).abs() > 0.001 {
        return Err(anyhow!("le preset enregistre ne remet pas ses reglages"));
    }
    if target.exe != "autre.exe" {
        return Err(anyhow!("le preset enregistre a change le jeu vise"));
    }
    if target.toggle_stats.key != 0x5A {
        return Err(anyhow!("le preset enregistre a change un raccourci"));
    }
    if target.preset.as_deref() != Some("Mon reglage") {
        return Err(anyhow!("le preset enregistre ne se nomme pas"));
    }
    if back.preset_choices().len() != crate::settings::Preset::ALL.len() + 1 {
        return Err(anyhow!("la liste des presets est incomplete"));
    }

    // A profile saved with the old Pixel art preset (whole blocks, black bars
    // on a window that does not divide the screen) moves to "Fill the screen".
    let mut old = crate::settings::Settings::default();
    old.profiles.push(Profile {
        exe: "brotato.exe".to_string(),
        mode: ScaleMode::Integer,
        aspect: AspectMode::Aspect,
        preset: Some("Pixel art".to_string()),
        ..Profile::default()
    });
    old.profiles.push(Profile {
        exe: "autre.exe".to_string(),
        mode: ScaleMode::Integer,
        aspect: AspectMode::Aspect,
        preset: Some("Mon reglage".to_string()),
        ..Profile::default()
    });
    if !crate::settings::migrate_pixel_art(&mut old) {
        return Err(anyhow!("la migration du preset Pixel art n'a rien change"));
    }
    let migrated = old.find("brotato.exe").map(|p| p.aspect);
    let kept = old.find("autre.exe").map(|p| p.aspect);
    if migrated != Some(AspectMode::Stretch) || kept != Some(AspectMode::Aspect) {
        return Err(anyhow!(
            "migration Pixel art fausse : brotato {:?}, autre {:?}",
            migrated,
            kept
        ));
    }
    if crate::settings::migrate_pixel_art(&mut old) {
        return Err(anyhow!("la migration Pixel art se rejoue sans fin"));
    }

    Ok(format!(
        "prereglages : {} essais, tous differents et dans les plages ; preset enregistre relu",
        seen.len()
    ))
}

/// A sharpening pass must earn its place: against the same upscale without it,
/// the picture changes and the edges get steeper.
fn sharpen_smoke(
    device: &Device,
    scaler: &mut Scaler,
    source: &Source,
    mode: ScaleMode,
) -> Result<String> {
    let target = create_target(device, DST_W, DST_H)?;
    let staging = create_staging(device, DST_W, DST_H)?;
    let mut shot = |mode: ScaleMode, sharpness: f32| -> Result<Vec<u8>> {
        let profile = Profile {
            mode,
            sharpness,
            ..Profile::default()
        };
        scaler.draw(
            &device.device,
            &device.ctx,
            crate::d3d::DrawRequest {
                src: &source.srv,
                src_size: (SRC_W, SRC_H),
                target: &target.rtv,
                dst: (DST_W, DST_H),
                profile: &profile,
            },
        )?;
        read_back(device, &target.texture, &staging, DST_W, DST_H)
    };

    // Compare at the same sharpness: the plain Lanczos pass alone, then the
    // same upscale with the sharpening pass on top. Only the second pass
    // differs, so the effect of the sharpening is visible.
    let plain = shot(ScaleMode::Lanczos, 1.0)?;
    let sharp = shot(mode, 1.0)?;
    let diff = plain
        .iter()
        .zip(sharp.iter())
        .map(|(a, b)| (*a as i32 - *b as i32).unsigned_abs() as u64)
        .sum::<u64>() as f64
        / plain.len() as f64;
    let steepness = |pixels: &[u8]| -> f64 {
        let mut total = 0u64;
        for y in 0..DST_H {
            for x in 1..DST_W {
                let i = ((y * DST_W + x) * 4) as usize;
                total += (pixels[i] as i32 - pixels[i - 4] as i32).unsigned_abs() as u64;
            }
        }
        total as f64 / ((DST_W - 1) * DST_H) as f64
    };
    let (soft_edge, sharp_edge) = (steepness(&plain), steepness(&sharp));
    if diff < 0.2 {
        return Err(anyhow!(
            "l'affutage de {} ne change pas l'image (ecart {diff:.2})",
            mode.label()
        ));
    }
    if sharp_edge <= soft_edge {
        return Err(anyhow!(
            "l'affutage de {} ne durcit pas les contours ({soft_edge:.1} -> {sharp_edge:.1})",
            mode.label()
        ));
    }
    Ok(format!(
        "affutage {} : ecart {diff:.2} avec le Lanczos seul, contours {soft_edge:.1} -> {sharp_edge:.1} : ok",
        mode.label()
    ))
}

/// FSR 1 counts pixels from the corner of the picture. With black bars the
/// picture starts lower in the target, and the result must still be exactly
/// the same image as without bars.
fn aspect_offset_check(device: &Device, scaler: &mut Scaler, source: &Source) -> Result<String> {
    let bar_w: u32 = 1280;
    let bar_h: u32 = 800; // 16:10 target for a 16:9 picture: 40 px bars.
    let profile = Profile {
        mode: ScaleMode::Fsr1,
        sharpness: 0.4,
        aspect: AspectMode::Aspect,
        ..Profile::default()
    };
    let (view_w, view_h, vx, vy) =
        crate::d3d::viewport(&profile, (SRC_W, SRC_H), (bar_w, bar_h));
    if vx != 0 || vy != 40 || (view_w, view_h) != (1280, 720) {
        return Err(anyhow!(
            "cadrage de test inattendu : {view_w}x{view_h} a ({vx},{vy})"
        ));
    }

    let target = create_target(device, bar_w, bar_h)?;
    let staging = create_staging(device, bar_w, bar_h)?;
    scaler.draw(
        &device.device,
        &device.ctx,
        crate::d3d::DrawRequest {
            src: &source.srv,
            src_size: (SRC_W, SRC_H),
            target: &target.rtv,
            dst: (bar_w, bar_h),
            profile: &profile,
        },
    )?;
    let with_bars = read_back(device, &target.texture, &staging, bar_w, bar_h)?;
    for y in 0..vy as u32 {
        for x in 0..bar_w {
            let i = ((y * bar_w + x) * 4) as usize;
            if with_bars[i] != 0 || with_bars[i + 1] != 0 || with_bars[i + 2] != 0 {
                return Err(anyhow!("la bande noire n'est pas noire en ({x},{y})"));
            }
        }
    }

    let plain = create_target(device, view_w, view_h)?;
    let plain_staging = create_staging(device, view_w, view_h)?;
    scaler.draw(
        &device.device,
        &device.ctx,
        crate::d3d::DrawRequest {
            src: &source.srv,
            src_size: (SRC_W, SRC_H),
            target: &plain.rtv,
            dst: (view_w, view_h),
            profile: &profile,
        },
    )?;
    let reference = read_back(device, &plain.texture, &plain_staging, view_w, view_h)?;
    let mut worst = 0i32;
    for y in 0..view_h {
        for x in 0..view_w {
            let a = (((y as i32 + vy) as u32 * bar_w + x + vx as u32) * 4) as usize;
            let b = ((y * view_w + x) * 4) as usize;
            for c in 0..3 {
                let d = (with_bars[a + c] as i32 - reference[b + c] as i32).abs();
                if d > worst {
                    worst = d;
                }
            }
        }
    }
    if worst > 1 {
        return Err(anyhow!(
            "FSR 1 decale l'image quand il y a des bandes noires (ecart {worst} avec le rendu sans bandes)"
        ));
    }
    Ok(format!(
        "FSR 1 avec bandes noires : meme image que sans bandes (ecart {worst}) : ok"
    ))
}

/// Integer with "Fill the screen" must cover the whole target even when the
/// ratio is not whole (here 320x180 -> 800x450, 2.5x), with hard pixels read
/// from the nearest source texel. With "Keep the ratio" it must keep equal
/// blocks and black bars, and the Pixel art preset must fill the screen.
fn integer_fill_check(device: &Device, scaler: &mut Scaler, source: &Source) -> Result<String> {
    let cases = [
        (
            (1280u32, 720u32),
            (2048u32, 1152u32),
            AspectMode::Aspect,
            (1280u32, 720u32, 384i32, 216i32),
            "1280x720 vers 2048x1152, Conserver le ratio",
        ),
        (
            (1280, 720),
            (2048, 1152),
            AspectMode::Stretch,
            (2048, 1152, 0, 0),
            "1280x720 vers 2048x1152, Remplir l'ecran",
        ),
        (
            (1024, 576),
            (2048, 1152),
            AspectMode::Aspect,
            (2048, 1152, 0, 0),
            "1024x576 vers 2048x1152, Conserver le ratio",
        ),
        (
            (2560, 1600),
            (1920, 1080),
            AspectMode::Aspect,
            (1728, 1080, 96, 0),
            "2560x1600 vers 1920x1080, Conserver le ratio",
        ),
    ];
    for (src, dst, aspect, want, name) in cases {
        let profile = Profile {
            mode: ScaleMode::Integer,
            aspect,
            ..Profile::default()
        };
        let got = crate::d3d::viewport(&profile, src, dst);
        if got != want {
            return Err(anyhow!(
                "cadrage Integer faux pour {name} : {got:?} au lieu de {want:?}"
            ));
        }
    }

    let mut preset = Profile::default();
    crate::settings::Preset::PixelArt.apply(&mut preset);
    if preset.mode != ScaleMode::Integer || preset.aspect != AspectMode::Stretch {
        return Err(anyhow!(
            "le prereglage Pixel art doit remplir l'ecran (Integer + Remplir l'ecran)"
        ));
    }

    let (w, h) = (800u32, 450u32);
    let stretch = Profile {
        mode: ScaleMode::Integer,
        aspect: AspectMode::Stretch,
        ..Profile::default()
    };
    let target = create_target(device, w, h)?;
    let staging = create_staging(device, w, h)?;
    scaler.draw(
        &device.device,
        &device.ctx,
        crate::d3d::DrawRequest {
            src: &source.srv,
            src_size: (SRC_W, SRC_H),
            target: &target.rtv,
            dst: (w, h),
            profile: &stretch,
        },
    )?;
    let pixels = read_back(device, &target.texture, &staging, w, h)?;
    let mut bad = 0u32;
    for y in 0..h {
        let fy = (y as f32 + 0.5) * SRC_H as f32 / h as f32;
        let (y_lo, y_hi) = nearest_span(fy);
        for x in 0..w {
            let fx = (x as f32 + 0.5) * SRC_W as f32 / w as f32;
            let (x_lo, x_hi) = nearest_span(fx);
            let i = ((y * w + x) * 4) as usize;
            let mut ok = false;
            for ny in y_lo..=y_hi {
                for nx in x_lo..=x_hi {
                    let nx = nx.clamp(0, SRC_W as i64 - 1) as u32;
                    let ny = ny.clamp(0, SRC_H as i64 - 1) as u32;
                    if texel_matches(&pixels, i, nx, ny) {
                        ok = true;
                    }
                }
            }
            if !ok {
                bad += 1;
            }
        }
    }
    if bad > 0 {
        return Err(anyhow!(
            "Integer Remplir l'ecran ne lit pas les pixels les plus proches ({bad} pixels faux sur {})",
            w * h
        ));
    }
    // Bottom-right corner: no black bar there.
    let corner = (((h - 1) * w + (w - 1)) * 4) as usize;
    if pixels[corner..corner + 3].iter().any(|v| *v < 200) {
        return Err(anyhow!(
            "Integer Remplir l'ecran laisse une bande noire en bas a droite"
        ));
    }
    Ok("Integer Remplir l'ecran : 320x180 vers 800x450 couvert, pixels les plus proches : ok".to_string())
}

/// Source texel indices to accept for a position: the nearest one, and the
/// neighbour on the other side of an exact texel boundary where rounding can
/// go either way.
fn nearest_span(pos: f32) -> (i64, i64) {
    let base = pos.floor() as i64;
    let frac = pos - pos.floor();
    if frac < 0.001 {
        (base - 1, base)
    } else if frac > 0.999 {
        (base, base + 1)
    } else {
        (base, base)
    }
}

fn texel_matches(pixels: &[u8], index: usize, x: u32, y: u32) -> bool {
    let want = source_pixel(x, y);
    (0..3).all(|c| (pixels[index + c] as i32 - want[c] as i32).abs() <= 1)
}

/// Blend the test image with itself: the result must be the source image, which
/// checks the frame generation pass and its two texture inputs.
fn blend_smoke(device: &Device, scaler: &mut Scaler, source: &Source) -> Result<String> {
    let target = create_target(device, SRC_W, SRC_H)?;
    let staging = create_staging(device, SRC_W, SRC_H)?;
    scaler.blend(
        &device.ctx,
        &source.srv,
        &source.srv,
        &target.rtv,
        (SRC_W, SRC_H),
        0.5,
    )?;
    let blended = read_back(device, &target.texture, &staging, SRC_W, SRC_H)?;

    let profile = Profile {
        mode: ScaleMode::Integer,
        ..Profile::default()
    };
    scaler.draw(
        &device.device,
        &device.ctx,
        crate::d3d::DrawRequest {
            src: &source.srv,
            src_size: (SRC_W, SRC_H),
            target: &target.rtv,
            dst: (SRC_W, SRC_H),
            profile: &profile,
        },
    )?;
    let reference = read_back(device, &target.texture, &staging, SRC_W, SRC_H)?;

    let diff = blended
        .iter()
        .zip(reference.iter())
        .map(|(a, b)| (*a as i32 - *b as i32).abs())
        .max()
        .unwrap_or(0);
    if diff > 2 {
        return Err(anyhow!(
            "le fondu de deux images identiques differe de l'original (ecart {diff})"
        ));
    }
    // Ghost guard: blending two very different frames must give the newest one.
    let other = create_flat(device, 250, 250, 250)?;
    scaler.blend(
        &device.ctx,
        &source.srv,
        &other.srv,
        &target.rtv,
        (SRC_W, SRC_H),
        0.5,
    )?;
    let guarded = read_back(device, &target.texture, &staging, SRC_W, SRC_H)?;
    scaler.draw(
        &device.device,
        &device.ctx,
        crate::d3d::DrawRequest {
            src: &other.srv,
            src_size: (SRC_W, SRC_H),
            target: &target.rtv,
            dst: (SRC_W, SRC_H),
            profile: &profile,
        },
    )?;
    let other_ref = read_back(device, &target.texture, &staging, SRC_W, SRC_H)?;
    let guard_diff = guarded
        .iter()
        .zip(other_ref.iter())
        .map(|(a, b)| (*a as i32 - *b as i32).abs())
        .max()
        .unwrap_or(0);
    if guard_diff > 2 {
        return Err(anyhow!(
            "le fondu de deux images differentes garde une image double (ecart {guard_diff})"
        ));
    }
    Ok(format!(
        "fondu (generation d'image) : ecart {diff} sur images identiques, {guard_diff} sur images differentes : ok"
    ))
}

/// One plain colour texture, used to check the ghost guard of the blend pass.
fn create_flat(device: &Device, r: u8, g: u8, b: u8) -> Result<Source> {
    let mut data = vec![0u8; (SRC_W * SRC_H * 4) as usize];
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel[0] = b;
        pixel[1] = g;
        pixel[2] = r;
        pixel[3] = 255;
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: SRC_W,
        Height: SRC_H,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: data.as_ptr() as *const c_void,
        SysMemPitch: SRC_W * 4,
        SysMemSlicePitch: 0,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    unsafe { device.device.CreateTexture2D(&desc, Some(&init), Some(&mut texture)) }?;
    let texture = texture.ok_or_else(|| anyhow!("texture unie non creee"))?;
    let resource: ID3D11Resource = texture.cast()?;
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    unsafe { device.device.CreateShaderResourceView(&resource, None, Some(&mut srv)) }?;
    Ok(Source {
        srv: srv.ok_or_else(|| anyhow!("vue unie non creee"))?,
        texture,
    })
}

/// Create a small window, capture it with Windows Graphics Capture and push the
/// picture through the scaler. This checks the capture path without a game.
fn capture_smoke(device: &Device, scaler: &mut Scaler) -> Result<String> {
    unsafe extern "system" fn test_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                static TICK: AtomicU32 = AtomicU32::new(0);
                let tick = TICK.fetch_add(1, Ordering::Relaxed);
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let brush = CreateSolidBrush(COLORREF(0x003070B0 ^ (tick & 0x0F)));
                let mut rc = windows::Win32::Foundation::RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                FillRect(hdc, &rc, brush);
                let _ = DeleteObject(brush);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_DESTROY => {
                windows::Win32::UI::WindowsAndMessaging::PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn pump(millis: u32) {
        let end = Instant::now() + Duration::from_millis(millis as u64);
        let mut msg = MSG::default();
        loop {
            unsafe {
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if Instant::now() >= end {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    let hinstance = unsafe { GetModuleHandleW(None) }?;
    let class_name = w!("FrameScaleSelfTest");
    let class = WNDCLASSW {
        lpfnWndProc: Some(test_proc),
        hInstance: HINSTANCE(hinstance.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let hwnd = unsafe {
        CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            class_name,
            w!("FrameScale capture test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            60,
            60,
            420,
            320,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(hinstance.0),
            None,
        )
    }
    .map_err(|e| anyhow!("fenetre de test impossible : {e}"))?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    pump(150);

    let result = (|| -> Result<String> {
        let mut capture = crate::capture::WindowCapture::new(&device.device, hwnd)?;
        let mut fresh = false;
        for _ in 0..400 {
            pump(2);
            if capture.update(&device.device, &device.ctx)? {
                fresh = true;
                break;
            }
        }
        if !fresh {
            return Err(anyhow!("aucune image recue de la fenetre de test"));
        }
        let src_size = capture.size();
        let srv = capture.srv().ok_or_else(|| anyhow!("vue de capture absente"))?;
        let target = create_target(device, DST_W, DST_H)?;
        let staging = create_staging(device, DST_W, DST_H)?;
        let profile = Profile {
            mode: ScaleMode::Lanczos,
            sharpness: 0.3,
            ..Profile::default()
        };
        scaler.draw(
            &device.device,
            &device.ctx,
            crate::d3d::DrawRequest {
                src: srv,
                src_size,
                target: &target.rtv,
                dst: (DST_W, DST_H),
                profile: &profile,
            },
        )?;
        let pixels = read_back(device, &target.texture, &staging, DST_W, DST_H)?;
        let mean = pixels.iter().map(|v| *v as u64).sum::<u64>() as f64 / pixels.len() as f64;
        if mean < 1.0 {
            return Err(anyhow!("la capture de fenetre donne une image noire"));
        }

        // Grow the window: the capture pool must follow the new size. Without
        // it the frames keep the old pool size and the picture loses pixels.
        unsafe {
            let _ = SetWindowPos(hwnd, HWND_TOP, 60, 60, 760, 520, SWP_NOACTIVATE);
            let _ = InvalidateRect(hwnd, None, true);
        }
        pump(150);
        let mut resized: Option<(u32, u32)> = None;
        // First without repainting the window: a resize alone should give a
        // frame at the new size. If the desktop sends none, ask for a repaint.
        for _ in 0..200 {
            pump(2);
            if capture.update(&device.device, &device.ctx)? {
                resized = Some(capture.size());
                break;
            }
        }
        let mut needed_repaint = false;
        if resized.is_none() {
            needed_repaint = true;
            for tick in 0..600 {
                if tick % 8 == 0 {
                    unsafe {
                        let _ = InvalidateRect(hwnd, None, false);
                    }
                }
                pump(2);
                if capture.update(&device.device, &device.ctx)? {
                    resized = Some(capture.size());
                    break;
                }
            }
        }
        let resized =
            resized.ok_or_else(|| anyhow!("aucune image apres agrandissement de la fenetre"))?;
        if resized.0 <= src_size.0 || resized.1 <= src_size.1 {
            return Err(anyhow!(
                "la capture garde l'ancienne taille apres agrandissement : {}x{} puis {}x{}",
                src_size.0,
                src_size.1,
                resized.0,
                resized.1
            ));
        }
        Ok(format!(
            "capture de fenetre : {}x{} capturee, moyenne {:.1}, puis {}x{} apres agrandissement{} : ok",
            src_size.0,
            src_size.1,
            mean,
            resized.0,
            resized.1,
            if needed_repaint { " (apres rafraichissement)" } else { "" }
        ))
    })();

    unsafe {
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, HINSTANCE(hinstance.0));
    }
    result
}

/// The counter panel must stay hidden, then appear, while the scaling runs.
/// This is the effect the shortcut and the interface both ask for.
fn stats_toggle_smoke() -> Result<String> {
    unsafe extern "system" fn test_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let hdc = BeginPaint(hwnd, &mut ps);
                let brush = CreateSolidBrush(COLORREF(0x003070B0));
                let mut rc = windows::Win32::Foundation::RECT::default();
                let _ = GetClientRect(hwnd, &mut rc);
                FillRect(hdc, &rc, brush);
                let _ = DeleteObject(brush);
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            WM_DESTROY => LRESULT(0),
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    // The test window must keep painting, otherwise the capture has nothing new
    // to count and the panel would show zero.
    fn pump(hwnd: HWND, millis: u32) {
        let end = Instant::now() + Duration::from_millis(millis as u64);
        let mut msg = MSG::default();
        loop {
            unsafe {
                let _ = InvalidateRect(hwnd, None, false);
                while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            if Instant::now() >= end {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn panel_visible() -> bool {
        match unsafe { FindWindowW(w!("FrameScaleStats"), PCWSTR::null()) } {
            Ok(hwnd) if !hwnd.is_invalid() => unsafe { IsWindowVisible(hwnd).as_bool() },
            _ => false,
        }
    }

    fn overlay_visible() -> bool {
        match unsafe { FindWindowW(w!("FrameScaleOverlay"), PCWSTR::null()) } {
            Ok(hwnd) if !hwnd.is_invalid() => unsafe { IsWindowVisible(hwnd).as_bool() },
            _ => false,
        }
    }

    let hinstance = unsafe { GetModuleHandleW(None) }?;
    let class_name = w!("FrameScaleStatsToggle");
    let class = WNDCLASSW {
        lpfnWndProc: Some(test_proc),
        hInstance: HINSTANCE(hinstance.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let hwnd = unsafe {
        CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            class_name,
            w!("FrameScale compteurs test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            120,
            120,
            420,
            320,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(hinstance.0),
            None,
        )
    }
    .map_err(|e| anyhow!("fenetre de test impossible : {e}"))?;
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    pump(hwnd, 150);

    let result = (|| -> Result<String> {
        let mut profile = Profile {
            mode: ScaleMode::Lanczos,
            show_stats: false,
            ..Profile::default()
        };
        let mut overlay = crate::overlay::Overlay::start(
            crate::win::WinHandle(hwnd.0 as isize),
            profile.clone(),
        )?;
        pump(hwnd, 1400);
        if panel_visible() {
            overlay.stop();
            return Err(anyhow!("le panneau est visible alors qu'il est eteint"));
        }

        profile.show_stats = true;
        overlay.set_profile(profile);
        pump(hwnd, 1400);
        let shown = panel_visible();
        // The numbers must come from the frames that really ran.
        let status = overlay.status();

        // A game that hides its window (minimized, or changing display mode)
        // must not stop the scaling: the picture hides and waits, then comes
        // back when the game shows its window again.
        unsafe {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        pump(hwnd, 900);
        let paused = overlay.is_running() && !panel_visible() && !overlay_visible();
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        pump(hwnd, 1200);
        let back_running = overlay.is_running() && overlay_visible() && panel_visible();
        let status_back = overlay.status();
        overlay.stop();
        if !shown {
            return Err(anyhow!("le panneau reste cache apres la demande"));
        }
        if status.base_fps <= 0.0 || status.frame_ms <= 0.0 {
            return Err(anyhow!(
                "compteurs muets : jeu {:.1} i/s, {:.1} ms",
                status.base_fps,
                status.frame_ms
            ));
        }
        if !paused {
            return Err(anyhow!(
                "l'overlay ne se met pas en pause quand le jeu masque sa fenetre"
            ));
        }
        if !back_running || status_back.base_fps <= 0.0 {
            return Err(anyhow!(
                "l'overlay ne reprend pas quand le jeu revient (jeu {:.1} i/s, visible {})",
                status_back.base_fps,
                overlay_visible()
            ));
        }
        Ok(format!(
            "compteurs : panneau cache, puis affiche ; {:.0} i/s mesurees, {:.1} ms par image ; pause quand le jeu se cache, reprise quand il revient",
            status.base_fps, status.frame_ms
        ))
    })();

    unsafe {
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, HINSTANCE(hinstance.0));
    }
    result
}

/// Borderless fullscreen and forced windowed mode on a real window: the style
/// and size must change, and the original state must come back on restore.
fn window_modes_check() -> Result<String> {
    unsafe extern "system" fn mode_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    let hinstance = unsafe { GetModuleHandleW(None) }?;
    let class_name = w!("FrameScaleWindowModeTest");
    let class = WNDCLASSW {
        lpfnWndProc: Some(mode_proc),
        hInstance: HINSTANCE(hinstance.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let hwnd = unsafe {
        CreateWindowExW(
            windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
            class_name,
            w!("FrameScale window mode test"),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            80,
            80,
            640,
            400,
            HWND::default(),
            HMENU::default(),
            HINSTANCE(hinstance.0),
            None,
        )
    }
    .map_err(|e| anyhow!("fenetre de test impossible : {e}"))?;
    let handle = crate::win::WinHandle(hwnd.0 as isize);
    let rect_of = |hwnd: HWND| -> windows::Win32::Foundation::RECT {
        let mut rc = windows::Win32::Foundation::RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut rc);
        }
        rc
    };
    let style_of = |hwnd: HWND| unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) };
    let before = rect_of(hwnd);
    let before_style = style_of(hwnd);

    let result = (|| -> Result<()> {
        if crate::win::fills_monitor(handle) {
            return Err(anyhow!(
                "une fenetre normale est vue comme deja en plein ecran"
            ));
        }
        let monitor = crate::win::monitor_rect(handle)
            .ok_or_else(|| anyhow!("moniteur de la fenetre de test introuvable"))?;
        let saved = crate::win::enable_borderless(handle, false)?;
        if !crate::win::fills_monitor(handle) {
            return Err(anyhow!(
                "le mode sans bordure n'est pas vu comme plein ecran"
            ));
        }
        let rc = rect_of(hwnd);
        let style = style_of(hwnd);
        if (style & WS_POPUP.0 as isize) == 0 || (style & WS_CAPTION.0 as isize) != 0 {
            return Err(anyhow!("le mode sans bordure n'a pas retire la barre de titre"));
        }
        if rc.left > monitor.left
            || rc.top > monitor.top
            || rc.right < monitor.right
            || rc.bottom < monitor.bottom
        {
            return Err(anyhow!("le mode sans bordure ne couvre pas l'ecran"));
        }
        crate::win::restore_window(handle, saved)?;
        if crate::win::fills_monitor(handle) {
            return Err(anyhow!(
                "la fenetre d'origine reste vue comme plein ecran apres le retour"
            ));
        }
        let rc = rect_of(hwnd);
        if rc.left != before.left
            || rc.top != before.top
            || rc.right != before.right
            || rc.bottom != before.bottom
        {
            return Err(anyhow!("le mode sans bordure ne rend pas la taille d'origine"));
        }

        let saved = crate::win::make_windowed(handle)?;
        let rc = rect_of(hwnd);
        let style = style_of(hwnd);
        if (style & WS_CAPTION.0 as isize) != WS_CAPTION.0 as isize {
            return Err(anyhow!("le mode fenetre n'a pas mis de barre de titre"));
        }
        if (rc.right - rc.left) >= (monitor.right - monitor.left)
            && (rc.bottom - rc.top) >= (monitor.bottom - monitor.top)
        {
            return Err(anyhow!("le mode fenetre garde la taille de l'ecran"));
        }
        // The forced window must be large and 16:9, so the game keeps almost
        // as many pixels as the screen.
        let mut client = windows::Win32::Foundation::RECT::default();
        unsafe {
            let _ = GetClientRect(hwnd, &mut client);
        }
        let cw = client.right - client.left;
        let ch = client.bottom - client.top;
        let monitor_w = monitor.right - monitor.left;
        let monitor_h = monitor.bottom - monitor.top;
        if cw < monitor_w * 4 / 5 || ch < monitor_h * 3 / 5 {
            return Err(anyhow!(
                "le mode fenetre donne une fenetre trop petite ({cw}x{ch} pour un ecran {monitor_w}x{monitor_h})"
            ));
        }
        if (cw * 9 - ch * 16).abs() * 100 > cw * 9 {
            return Err(anyhow!(
                "le mode fenetre ne garde pas le format 16:9 ({cw}x{ch})"
            ));
        }
        crate::win::restore_window(handle, saved)?;
        let rc = rect_of(hwnd);
        let style = style_of(hwnd);
        if rc.left != before.left
            || rc.top != before.top
            || rc.right != before.right
            || rc.bottom != before.bottom
            || style != before_style
        {
            return Err(anyhow!("le mode fenetre ne remet pas la fenetre d'origine"));
        }
        Ok(())
    })();

    unsafe {
        let _ = DestroyWindow(hwnd);
        let _ = UnregisterClassW(class_name, HINSTANCE(hinstance.0));
    }
    result?;
    Ok("modes de fenetre : plein ecran sans bordure puis mode fenetre, retour a l'origine : ok".to_string())
}

/// When the game shows several windows (a splash screen, the game itself),
/// the picker keeps the biggest one and ignores small tool windows.
fn window_pick_check() -> Result<String> {
    let make = |title: &str, h: isize| crate::win::WindowRef {
        handle: crate::win::WinHandle(h),
        title: title.to_string(),
        exe: "game.exe".to_string(),
    };
    let rect = |w: i32, h: i32| windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: w,
        bottom: h,
    };
    let picked = crate::win::pick_largest([
        (make("ecran de demarrage", 1), rect(640, 360)),
        (make("jeu", 2), rect(1920, 1080)),
        (make("outil", 3), rect(200, 120)),
    ]);
    match picked {
        Some(window) if window.handle == crate::win::WinHandle(2) => {}
        Some(window) => {
            return Err(anyhow!(
                "la plus grande fenetre n'est pas gardee ({})",
                window.title
            ))
        }
        None => return Err(anyhow!("aucune fenetre gardee parmi les candidates")),
    }
    let small = crate::win::pick_largest([
        (make("outil 1", 4), rect(200, 120)),
        (make("outil 2", 5), rect(160, 90)),
    ]);
    if small.is_some() {
        return Err(anyhow!("une petite fenetre est prise pour le jeu"));
    }
    Ok("choix de fenetre : la plus grande fenetre du jeu est gardee : ok".to_string())
}

/// A brief hide of the game window (display mode change, loading) must keep
/// the same target; only a closed window, or one hidden for longer than the
/// grace while the game shows another window, is replaced.
fn hidden_window_check() -> Result<String> {
    let grace = Duration::from_millis(1500);
    let cases = [
        (true, true, Duration::ZERO, true, false, "fenetre visible"),
        (
            true,
            false,
            Duration::from_millis(300),
            true,
            false,
            "masquage court",
        ),
        (
            true,
            false,
            Duration::from_millis(2000),
            true,
            true,
            "masquage long avec autre fenetre",
        ),
        (
            true,
            false,
            Duration::from_millis(2000),
            false,
            false,
            "masquage long sans autre fenetre",
        ),
        (
            false,
            false,
            Duration::ZERO,
            true,
            true,
            "fenetre fermee avec autre fenetre",
        ),
        (
            false,
            false,
            Duration::ZERO,
            false,
            false,
            "fenetre fermee sans autre fenetre",
        ),
    ];
    for (valid, shown, hidden_for, other, expected, name) in cases {
        if crate::engine::should_switch_window(valid, shown, hidden_for, grace, other) != expected {
            return Err(anyhow!("choix de fenetre faux pour {name}"));
        }
    }
    Ok(format!(
        "fenetre cachee : {} cas verifies, un masquage court garde la meme fenetre : ok",
        cases.len()
    ))
}

/// Dispatch pending messages for a short time.
fn pump_messages(millis: u64) {
    let end = Instant::now() + Duration::from_millis(millis);
    let mut msg = MSG::default();
    loop {
        unsafe {
            while PeekMessageW(&mut msg, HWND::default(), 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        if Instant::now() >= end {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The z-order check tells which of two windows is in front: the overlay uses
/// it to come back above a game that lifts its own window.
fn z_order_check() -> Result<String> {
    unsafe extern "system" fn order_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    let hinstance = unsafe { GetModuleHandleW(None) }?;
    let class_name = w!("FrameScaleZOrderTest");
    let class = WNDCLASSW {
        lpfnWndProc: Some(order_proc),
        hInstance: HINSTANCE(hinstance.0),
        lpszClassName: class_name,
        ..Default::default()
    };
    unsafe { RegisterClassW(&class) };
    let make = |title: &str, x: i32| -> Result<HWND> {
        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let hwnd = unsafe {
            CreateWindowExW(
                windows::Win32::UI::WindowsAndMessaging::WINDOW_EX_STYLE(0),
                class_name,
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                x,
                80,
                320,
                200,
                HWND::default(),
                HMENU::default(),
                HINSTANCE(hinstance.0),
                None,
            )
        }
        .map_err(|e| anyhow!("fenetre de test impossible : {e}"))?;
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
        Ok(hwnd)
    };

    let result = (|| -> Result<()> {
        let lower = make("FrameScale z-order bas", 60)?;
        let upper = make("FrameScale z-order haut", 120)?;
        pump_messages(100);
        let ordered = crate::win::is_above(upper, lower) && !crate::win::is_above(lower, upper);
        unsafe {
            let _ = SetWindowPos(
                lower,
                HWND_TOP,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
        pump_messages(60);
        let flipped = crate::win::is_above(lower, upper) && !crate::win::is_above(upper, lower);
        unsafe {
            let _ = DestroyWindow(upper);
            let _ = DestroyWindow(lower);
        }
        if !ordered {
            return Err(anyhow!("l'ordre des fenetres n'est pas lu correctement"));
        }
        if !flipped {
            return Err(anyhow!("la fenetre remontee n'est pas vue au-dessus"));
        }
        Ok(())
    })();

    unsafe {
        let _ = UnregisterClassW(class_name, HINSTANCE(hinstance.0));
    }
    result?;
    Ok("ordre des fenetres : detection de la fenetre au-dessus : ok".to_string())
}

/// The low-pixel warning must fire for a small game picture shown large, and
/// stay quiet for native sizes and for the pixel-art filters.
fn pixels_check() -> Result<String> {
    use crate::ui::pixels_are_low;
    let cases = [
        ((1280, 720), (1920, 1080), ScaleMode::Fsr1, true, "720p sur 1080p"),
        ((1920, 1080), (1920, 1080), ScaleMode::Fsr1, false, "natif"),
        ((1900, 1068), (1920, 1080), ScaleMode::Fsr1, false, "presque natif"),
        ((1280, 720), (1920, 1080), ScaleMode::Integer, false, "pixel art entier"),
        ((1280, 720), (1920, 1080), ScaleMode::Xbr, false, "pixel art xbr"),
        ((1600, 1200), (1440, 1080), ScaleMode::Fsr1, false, "4:3 natif"),
        ((720, 1280), (1080, 1920), ScaleMode::Cas, true, "format portrait"),
    ];
    for (src, view, mode, expected, name) in cases {
        if pixels_are_low(src, view, mode) != expected {
            return Err(anyhow!("avertissement de pixels faux pour {name}"));
        }
    }
    Ok(format!("avertissement de pixels : {} cas verifies : ok", cases.len()))
}

/// The frame rate is built from real frame gaps, never from the refresh rate.
fn rates_check() -> Result<String> {
    let sixty = crate::overlay::fps_from_gaps(61, 1.0);
    let none = crate::overlay::fps_from_gaps(1, 1.0);
    let half = crate::overlay::fps_from_gaps(31, 1.0);
    if (sixty - 60.0).abs() > 0.01 || half != 30.0 || none != 0.0 {
        return Err(anyhow!(
            "le calcul des images par seconde est faux ({sixty}, {half}, {none})"
        ));
    }
    Ok(format!("compteurs : 60 intervalles en 1 s donnent {sixty:.1} i/s"))
}

fn slug(mode: ScaleMode) -> &'static str {
    match mode {
        ScaleMode::Integer => "integer",
        ScaleMode::Lanczos => "lanczos",
        ScaleMode::Fsr1 => "fsr1",
        ScaleMode::Nis => "nis",
        ScaleMode::SharpBilinear => "sharp-bilinear",
        ScaleMode::BicubicCas => "bicubic-cas-approx",
        ScaleMode::Cas => "cas-amd",
        ScaleMode::Xbr => "xbr",
    }
}

struct Source {
    srv: ID3D11ShaderResourceView,
    #[allow(dead_code)]
    texture: ID3D11Texture2D,
}

/// One pixel of the test picture, as the three bytes stored in memory.
fn source_pixel(x: u32, y: u32) -> [u8; 3] {
    let block = ((x / 16 + y / 16) % 2) as u8 * 190;
    let gradient = (x * 255 / SRC_W) as u8;
    if y >= SRC_H * 2 / 3 {
        // Flat diagonal stripes: the case of the 2D filter (xBR).
        let band = ((x + y) / 8).is_multiple_of(2);
        if band {
            [250, 240, 230]
        } else {
            [30, 50, 120]
        }
    } else {
        [block / 2 + gradient / 3, block, gradient]
    }
}

fn create_source(device: &Device) -> Result<Source> {
    let mut data = vec![0u8; (SRC_W * SRC_H * 4) as usize];
    for y in 0..SRC_H {
        for x in 0..SRC_W {
            let [c0, c1, c2] = source_pixel(x, y);
            let index = ((y * SRC_W + x) * 4) as usize;
            data[index] = c0;
            data[index + 1] = c1;
            data[index + 2] = c2;
            data[index + 3] = 255;
        }
    }
    let desc = D3D11_TEXTURE2D_DESC {
        Width: SRC_W,
        Height: SRC_H,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    };
    let init = D3D11_SUBRESOURCE_DATA {
        pSysMem: data.as_ptr() as *const c_void,
        SysMemPitch: SRC_W * 4,
        SysMemSlicePitch: 0,
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    unsafe { device.device.CreateTexture2D(&desc, Some(&init), Some(&mut texture)) }?;
    let texture = texture.ok_or_else(|| anyhow!("texture source non creee"))?;
    let resource: ID3D11Resource = texture.cast()?;
    let mut srv: Option<ID3D11ShaderResourceView> = None;
    unsafe { device.device.CreateShaderResourceView(&resource, None, Some(&mut srv)) }?;
    Ok(Source {
        srv: srv.ok_or_else(|| anyhow!("vue source non creee"))?,
        texture,
    })
}

struct Target {
    texture: ID3D11Texture2D,
    rtv: ID3D11RenderTargetView,
}

fn create_target(device: &Device, width: u32, height: u32) -> Result<Target> {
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
        BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
        ..Default::default()
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    unsafe { device.device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
    let texture = texture.ok_or_else(|| anyhow!("texture cible non creee"))?;
    let resource: ID3D11Resource = texture.cast()?;
    let mut rtv: Option<ID3D11RenderTargetView> = None;
    unsafe { device.device.CreateRenderTargetView(&resource, None, Some(&mut rtv)) }?;
    Ok(Target {
        texture,
        rtv: rtv.ok_or_else(|| anyhow!("vue cible non creee"))?,
    })
}

fn create_staging(device: &Device, width: u32, height: u32) -> Result<ID3D11Texture2D> {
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
        Usage: D3D11_USAGE_STAGING,
        CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
        ..Default::default()
    };
    let mut texture: Option<ID3D11Texture2D> = None;
    unsafe { device.device.CreateTexture2D(&desc, None, Some(&mut texture)) }?;
    texture.ok_or_else(|| anyhow!("texture de lecture non creee"))
}

fn read_back(
    device: &Device,
    target: &ID3D11Texture2D,
    staging: &ID3D11Texture2D,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    let target_res: ID3D11Resource = target.cast()?;
    let staging_res: ID3D11Resource = staging.cast()?;
    unsafe {
        device.ctx.CopyResource(&staging_res, &target_res);
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        device.ctx.Map(
            &staging_res,
            0,
            D3D11_MAP_READ,
            0,
            Some(&mut mapped),
        )?;
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        let row_bytes = (width * 4) as usize;
        for y in 0..height as usize {
            let src = mapped.pData as *const u8;
            let row = src.add(y * mapped.RowPitch as usize);
            std::ptr::copy_nonoverlapping(row, pixels.as_mut_ptr().add(y * row_bytes), row_bytes);
        }
        device.ctx.Unmap(&staging_res, 0);
        Ok(pixels)
    }
}

fn check_integer_blocks(pixels: &[u8], scale: u32) -> Result<()> {
    let width = DST_W;
    for y in (0..DST_H).step_by(scale as usize) {
        for x in (0..width).step_by(scale as usize) {
            let base = ((y * width + x) * 4) as usize;
            for dy in 0..scale {
                for dx in 0..scale {
                    let px = x + dx;
                    let py = y + dy;
                    if px >= width || py >= DST_H {
                        continue;
                    }
                    let index = ((py * width + px) * 4) as usize;
                    if pixels[index..index + 3] != pixels[base..base + 3] {
                        return Err(anyhow!(
                            "le mode entier n'est pas uniforme par bloc en ({px},{py}) : {:?} vs {:?} (bloc a {x},{y})",
                            &pixels[index..index + 3],
                            &pixels[base..base + 3]
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn fnv(data: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf29ce484222325;
    for byte in data {
        hash ^= *byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn write_bmp(path: &PathBuf, width: u32, height: u32, bgra: &[u8]) -> Result<()> {
    let image_size = width * height * 4;
    let file_size = 54 + image_size;
    let mut out = Vec::with_capacity(file_size as usize);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(-(height as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&image_size.to_le_bytes());
    out.extend_from_slice(&[0u8; 16]);
    out.extend_from_slice(bgra);
    std::fs::write(path, out)?;
    Ok(())
}
