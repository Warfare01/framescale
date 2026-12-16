// AMD ADLX bindings, written by hand from the public SDK headers
// (SDK/Include/ADLX.h, ISystem.h, IPerformanceMonitoring.h).
// AMD publishes no Rust binding, so this file states the C layouts directly.
// Only three metrics are read: usage, temperature and clocks.

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Result};
use windows::core::{s, w};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

type AdlxResult = i32;

type QueryFullVersionFn = unsafe extern "system" fn(*mut u64) -> AdlxResult;
type InitializeFn = unsafe extern "system" fn(u64, *mut *mut System) -> AdlxResult;
type TerminateFn = unsafe extern "system" fn() -> AdlxResult;

// ---------------------------------------------------------------- interfaces

#[repr(C)]
struct System {
    vtbl: *const SystemVtbl,
}

/// Layout of IADLXSystemVtbl. This interface has no Acquire/Release: the
/// library is closed with ADLXTerminate. Fields we never call stay as pointers.
#[repr(C)]
struct SystemVtbl {
    get_hybrid_graphics_type: *const c_void,
    get_gpus: unsafe extern "system" fn(*mut System, *mut *mut GpuList) -> AdlxResult,
    query_interface: *const c_void,
    get_displays_services: *const c_void,
    get_desktops_services: *const c_void,
    get_gpus_changed_handling: *const c_void,
    enable_log: *const c_void,
    get_3d_settings_services: *const c_void,
    get_gpu_tuning_services: *const c_void,
    get_performance_monitoring_services:
        unsafe extern "system" fn(*mut System, *mut *mut PmServices) -> AdlxResult,
    total_system_ram: *const c_void,
    get_i2c: *const c_void,
}

#[repr(C)]
struct GpuList {
    vtbl: *const GpuListVtbl,
}

/// Layout of IADLXGPUListVtbl: the base interface, then IADLXList, then At.
#[repr(C)]
struct GpuListVtbl {
    acquire: *const c_void,
    release: unsafe extern "system" fn(*mut GpuList) -> i32,
    query_interface: *const c_void,
    size: unsafe extern "system" fn(*mut GpuList) -> u32,
    empty: *const c_void,
    begin: *const c_void,
    end: *const c_void,
    /// Generic At of IADLXList, kept for the layout, not called.
    at: *const c_void,
    clear: *const c_void,
    remove_back: *const c_void,
    add_back: *const c_void,
    /// Typed At of IADLXGPUList, the one the C++ samples call.
    at_gpu: unsafe extern "system" fn(*mut GpuList, u32, *mut *mut c_void) -> AdlxResult,
    add_back_gpu: *const c_void,
}

#[repr(C)]
struct PmServices {
    vtbl: *const PmServicesVtbl,
}

/// Layout of IADLXPerformanceMonitoringServicesVtbl.
#[repr(C)]
struct PmServicesVtbl {
    acquire: *const c_void,
    release: *const c_void,
    query_interface: *const c_void,
    get_sampling_interval_range: *const c_void,
    set_sampling_interval: *const c_void,
    get_sampling_interval: *const c_void,
    get_max_performance_metrics_history_size_range: *const c_void,
    set_max_performance_metrics_history_size: *const c_void,
    get_max_performance_metrics_history_size: *const c_void,
    clear_performance_metrics_history: *const c_void,
    get_current_performance_metrics_history_size: *const c_void,
    start_performance_metrics_tracking: *const c_void,
    stop_performance_metrics_tracking: *const c_void,
    get_all_metrics_history: *const c_void,
    get_gpu_metrics_history: *const c_void,
    get_system_metrics_history: *const c_void,
    get_fps_history: *const c_void,
    get_current_all_metrics: *const c_void,
    get_current_gpu_metrics:
        unsafe extern "system" fn(*mut PmServices, *mut c_void, *mut *mut GpuMetrics) -> AdlxResult,
    get_current_system_metrics: *const c_void,
    get_current_fps: *const c_void,
    get_supported_gpu_metrics: *const c_void,
    get_supported_system_metrics: *const c_void,
}

#[repr(C)]
struct GpuMetrics {
    vtbl: *const GpuMetricsVtbl,
}

/// Layout of IADLXGPUMetricsVtbl.
#[repr(C)]
struct GpuMetricsVtbl {
    acquire: *const c_void,
    release: unsafe extern "system" fn(*mut GpuMetrics) -> i32,
    query_interface: *const c_void,
    timestamp: *const c_void,
    gpu_usage: unsafe extern "system" fn(*mut GpuMetrics, *mut f64) -> AdlxResult,
    gpu_clock_speed: unsafe extern "system" fn(*mut GpuMetrics, *mut i32) -> AdlxResult,
    gpu_vram_clock_speed: unsafe extern "system" fn(*mut GpuMetrics, *mut i32) -> AdlxResult,
    gpu_temperature: unsafe extern "system" fn(*mut GpuMetrics, *mut f64) -> AdlxResult,
}

// ---------------------------------------------------------------- metrics

#[derive(Clone, Debug)]
pub struct AmdMetrics {
    pub usage: Option<f64>,
    pub temperature: Option<f64>,
    pub clock_mhz: Option<i32>,
    pub vram_clock_mhz: Option<i32>,
}

impl AmdMetrics {
    pub fn summary(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        let lang = crate::lang::current();
        if let Some(usage) = self.usage {
            parts.push(format!(
                "{} {usage:.0} %",
                crate::lang::tr(lang, "charge", "load", "carga", "Last")
            ));
        }
        if let Some(temp) = self.temperature {
            parts.push(format!("{temp:.0} °C"));
        }
        if let Some(clock) = self.clock_mhz {
            parts.push(format!("{clock} MHz"));
        }
        if let Some(vram) = self.vram_clock_mhz {
            parts.push(format!(
                "{} {vram} MHz",
                crate::lang::tr(lang, "memoire", "memory", "memoria", "Speicher")
            ));
        }
        parts.join(", ")
    }
}

// ---------------------------------------------------------------- session

struct Session {
    system: *mut System,
    gpu: *mut c_void,
    pm: *mut PmServices,
    terminate: TerminateFn,
}

impl Session {
    fn open() -> Result<Self> {
        unsafe {
            let lib: HMODULE = LoadLibraryW(w!("amdadlx64.dll"))
                .map_err(|e| anyhow!("amdadlx64.dll introuvable : {e}"))?;
            let query_full: QueryFullVersionFn = load_symbol(lib, s!("ADLXQueryFullVersion"))?;
            let initialize: InitializeFn = load_symbol(lib, s!("ADLXInitialize"))?;
            let terminate: TerminateFn = load_symbol(lib, s!("ADLXTerminate"))?;

            let mut version = 0u64;
            let result = query_full(&mut version);
            if result != 0 {
                return Err(anyhow!("ADLXQueryFullVersion a echoue (code {result})"));
            }

            let mut system: *mut System = std::ptr::null_mut();
            let result = initialize(version, &mut system);
            if result != 0 || system.is_null() {
                return Err(anyhow!("ADLXInitialize a echoue (code {result})"));
            }

            // First GPU of the list: the discrete card on a desktop PC.
            let mut list: *mut GpuList = std::ptr::null_mut();
            let result = ((*(*system).vtbl).get_gpus)(system, &mut list);
            if result != 0 || list.is_null() {
                let _ = terminate();
                return Err(anyhow!("liste des GPU ADLX indisponible (code {result})"));
            }
            let mut gpu: *mut c_void = std::ptr::null_mut();
            let result = ((*(*list).vtbl).at_gpu)(list, 0, &mut gpu);
            ((*(*list).vtbl).release)(list);
            if result != 0 || gpu.is_null() {
                let _ = terminate();
                return Err(anyhow!("premier GPU ADLX indisponible (code {result})"));
            }

            let mut pm: *mut PmServices = std::ptr::null_mut();
            let result = ((*(*system).vtbl).get_performance_monitoring_services)(system, &mut pm);
            if result != 0 || pm.is_null() {
                let _ = terminate();
                return Err(anyhow!(
                    "compteurs ADLX indisponibles (code {result})"
                ));
            }

            Ok(Self {
                system,
                gpu,
                pm,
                terminate,
            })
        }
    }

    fn metrics(&self) -> Option<AmdMetrics> {
        unsafe {
            let mut metrics: *mut GpuMetrics = std::ptr::null_mut();
            let result = ((*(*self.pm).vtbl).get_current_gpu_metrics)(self.pm, self.gpu, &mut metrics);
            if result != 0 || metrics.is_null() {
                return None;
            }
            let vtbl = &*(*metrics).vtbl;
            let mut usage = 0f64;
            let mut temperature = 0f64;
            let mut clock = 0i32;
            let mut vram = 0i32;
            let ok_usage = (vtbl.gpu_usage)(metrics, &mut usage) == 0;
            let ok_temp = (vtbl.gpu_temperature)(metrics, &mut temperature) == 0;
            let ok_clock = (vtbl.gpu_clock_speed)(metrics, &mut clock) == 0;
            let ok_vram = (vtbl.gpu_vram_clock_speed)(metrics, &mut vram) == 0;
            (vtbl.release)(metrics);
            if !ok_usage && !ok_temp && !ok_clock {
                return None;
            }
            Some(AmdMetrics {
                usage: ok_usage.then_some(usage),
                temperature: ok_temp.then_some(temperature),
                clock_mhz: ok_clock.then_some(clock),
                vram_clock_mhz: ok_vram.then_some(vram),
            })
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.terminate)();
        }
        let _ = self.system;
    }
}

unsafe fn load_symbol<T: Copy>(lib: HMODULE, name: windows::core::PCSTR) -> Result<T> {
    let address = unsafe { GetProcAddress(lib, name) }
        .ok_or_else(|| anyhow!("symbole ADLX absent : {}", name.to_string().unwrap_or_default()))?;
    Ok(unsafe { std::mem::transmute_copy(&address) })
}

// ---------------------------------------------------------------- monitor

/// Reads the AMD counters once per second on its own thread.
pub struct Monitor {
    latest: Arc<Mutex<Option<AmdMetrics>>>,
    stop: Arc<AtomicBool>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Monitor {
    pub fn start() -> Option<Self> {
        let latest = Arc::new(Mutex::new(None));
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();

        let thread_latest = latest.clone();
        let thread_stop = stop.clone();
        let join = std::thread::Builder::new()
            .name("framescale-adlx".into())
            .spawn(move || {
                let session = match Session::open() {
                    Ok(session) => {
                        let _ = tx.send(true);
                        session
                    }
                    Err(err) => {
                        crate::settings::log(&format!("ADLX : {err:#}"));
                        let _ = tx.send(false);
                        return;
                    }
                };
                while !thread_stop.load(Ordering::SeqCst) {
                    if let Some(metrics) = session.metrics() {
                        if let Ok(mut slot) = thread_latest.lock() {
                            *slot = Some(metrics);
                        }
                    }
                    std::thread::sleep(Duration::from_millis(1000));
                }
            })
            .ok()?;

        match rx.recv_timeout(Duration::from_millis(3000)) {
            Ok(true) => Some(Self {
                latest,
                stop,
                join: Some(join),
            }),
            _ => {
                stop.store(true, Ordering::SeqCst);
                let _ = join.join();
                None
            }
        }
    }

    pub fn latest(&self) -> Option<AmdMetrics> {
        self.latest.lock().ok().and_then(|slot| slot.clone())
    }
}

impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

/// One read, used by the self test.
pub fn probe() -> Result<String> {
    let session = Session::open()?;
    let metrics = session
        .metrics()
        .ok_or_else(|| anyhow!("ADLX ouvert, mais aucune mesure lue"))?;
    Ok(metrics.summary())
}
