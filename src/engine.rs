//! Native Event-Driven Windows WASAPI Shared-Mode Audio Engine (MMCSS Pro Audio).
//!
//! Zero PortAudio, zero Python GIL, zero per-callback allocations:
//! - Capture thread reads `CABLE Output` via `IAudioCaptureClient` (by exact Endpoint ID)
//! - Runs 3-stage Rust DSP (`BrickwallDspProcessor`) and pushes into `AudioRingBuffer`
//! - Render thread feeds physical headset via `IAudioRenderClient` (by exact Endpoint ID)
//! - Automatically negotiates 48000 / 44100 / 96000 Hz stereo float32 via WASAPI `AUTOCONVERTPCM`

use crate::audio_device::{
    ensure_endpoint_unity_unmuted, find_preferred_real_headset, find_vbcable_capture_endpoint,
    find_vbcable_input_endpoint, get_default_playback_endpoint, get_device_by_id,
    list_non_vbcable_playback_names, EndpointVolumeWatcher,
};
use crate::config::{DspParams, LimiterSettings};
use crate::dsp::{
    create_lockfree_audio_pipe, BrickwallDspProcessor, LockFreeAudioReader, LockFreeAudioWriter,
    StereoFrame, FLOOR_DB, LOOKAHEAD_MS,
};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows::core::GUID;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::{
    IAudioCaptureClient, IAudioClient, IAudioRenderClient, AUDCLNT_BUFFERFLAGS_SILENT,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::Media::KernelStreaming::WAVE_FORMAT_EXTENSIBLE;
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetThreadPriority, WaitForSingleObject,
    THREAD_PRIORITY_ABOVE_NORMAL,
};

const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
    GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

const SPEAKER_FRONT_LEFT_RIGHT: u32 = 0x3;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct TelemetrySnapshot {
    pub input_db: f32,
    pub output_db: f32,
    pub gain_reduction_db: f32,
    pub boost_db: f32,
    pub tinnitus_cut_db: f32,
    pub tinnitus_freq_hz: f32,
    pub ceiling_db: f32,
    pub floor_db: f32,
    pub is_limiting: bool,
    pub is_boosting: bool,
    pub is_notching: bool,
    pub device_name: String,
    pub limiter_active: bool,
    pub standby_reason: String,
    pub dsp_ready: bool,
    pub vbcable_missing: bool,
}

impl Default for TelemetrySnapshot {
    fn default() -> Self {
        Self {
            input_db: FLOOR_DB,
            output_db: FLOOR_DB,
            gain_reduction_db: 0.0,
            boost_db: 0.0,
            tinnitus_cut_db: 0.0,
            tinnitus_freq_hz: 0.0,
            ceiling_db: -18.0,
            floor_db: -60.0,
            is_limiting: false,
            is_boosting: false,
            is_notching: false,
            device_name: "감지 중".into(),
            limiter_active: false,
            standby_reason: "초기화 중".into(),
            dsp_ready: false,
            vbcable_missing: false,
        }
    }
}

struct LiveMetrics {
    in_db: f32,
    out_db: f32,
    gr_db: f32,
    boost_db: f32,
    tin_db: f32,
    tin_hz: f32,
}

impl Default for LiveMetrics {
    fn default() -> Self {
        Self {
            in_db: FLOOR_DB,
            out_db: FLOOR_DB,
            gr_db: 0.0,
            boost_db: 0.0,
            tin_db: 0.0,
            tin_hz: 0.0,
        }
    }
}

struct ScanState {
    active: bool,
    in_last: Option<Instant>,
    out_last: Option<Instant>,
    max_jitter_ms: f32,
    start_uf: u64,
    start_of: u64,
}

impl Default for ScanState {
    fn default() -> Self {
        Self {
            active: false,
            in_last: None,
            out_last: None,
            max_jitter_ms: 0.0,
            start_uf: 0,
            start_of: 0,
        }
    }
}

/// Wait-free, zero-allocation atomic store for DSP scalar parameters.
struct AtomicDspParams {
    enabled: AtomicBool,
    ceiling_db: AtomicU32,
    floor_db: AtomicU32,
    recovery_ms: AtomicU32,
    ratio: AtomicU32,
}

impl AtomicDspParams {
    fn new(p: DspParams) -> Self {
        Self {
            enabled: AtomicBool::new(p.enabled),
            ceiling_db: AtomicU32::new(p.ceiling_db.to_bits()),
            floor_db: AtomicU32::new(p.floor_db.to_bits()),
            recovery_ms: AtomicU32::new(p.recovery_ms.to_bits()),
            ratio: AtomicU32::new(p.ratio.to_bits()),
        }
    }

    #[inline]
    fn store(&self, p: DspParams) {
        self.ceiling_db.store(p.ceiling_db.to_bits(), Ordering::Relaxed);
        self.floor_db.store(p.floor_db.to_bits(), Ordering::Relaxed);
        self.recovery_ms.store(p.recovery_ms.to_bits(), Ordering::Relaxed);
        self.ratio.store(p.ratio.to_bits(), Ordering::Relaxed);
        self.enabled.store(p.enabled, Ordering::Release);
    }

    #[inline]
    fn load(&self) -> DspParams {
        let enabled = self.enabled.load(Ordering::Acquire);
        DspParams {
            enabled,
            ceiling_db: f32::from_bits(self.ceiling_db.load(Ordering::Relaxed)),
            floor_db: f32::from_bits(self.floor_db.load(Ordering::Relaxed)),
            recovery_ms: f32::from_bits(self.recovery_ms.load(Ordering::Relaxed)),
            ratio: f32::from_bits(self.ratio.load(Ordering::Relaxed)),
        }
    }
}

struct SharedState {
    settings: Mutex<LimiterSettings>,
    dsp_params: AtomicDspParams,
    telemetry: Mutex<TelemetrySnapshot>,
    live: Mutex<LiveMetrics>,
    scan_active: AtomicBool,
    scan: Mutex<ScanState>,
    headset_offset_db_bits: AtomicU32,
    graph_active: AtomicBool,
    stop_all: AtomicBool,
    stream_stop: AtomicBool,
    reopen_requested: AtomicBool,
    device_list_requested: AtomicBool,
    cached_output_devices: Mutex<Vec<String>>,
    wakeup: (Mutex<bool>, Condvar),
    active_sr: AtomicU32,
    active_buffer_ms: AtomicU32,
    total_uf: AtomicU64,
    total_of: AtomicU64,
}

impl SharedState {
    fn notify_manager(&self) {
        let (lock, cv) = &self.wakeup;
        if let Ok(mut guard) = lock.lock() {
            *guard = true;
            cv.notify_all();
        }
    }

    fn headset_offset_db(&self) -> f32 {
        f32::from_bits(self.headset_offset_db_bits.load(Ordering::Relaxed))
    }

    fn set_headset_offset_db(&self, db: f32) {
        self.headset_offset_db_bits.store(db.to_bits(), Ordering::Relaxed);
    }
}

pub struct LimiterEngine {
    shared: Arc<SharedState>,
    manager: Option<JoinHandle<()>>,
}

impl LimiterEngine {
    pub fn new(initial: LimiterSettings) -> Self {
        let cfg = initial.clamped();
        let dsp_p = cfg.dsp_params();
        let shared = Arc::new(SharedState {
            settings: Mutex::new(cfg.clone()),
            dsp_params: AtomicDspParams::new(dsp_p),
            telemetry: Mutex::new(TelemetrySnapshot {
                ceiling_db: cfg.ceiling_db,
                floor_db: cfg.floor_db,
                ..Default::default()
            }),
            live: Mutex::new(LiveMetrics::default()),
            scan_active: AtomicBool::new(false),
            scan: Mutex::new(ScanState::default()),
            headset_offset_db_bits: AtomicU32::new(0.0f32.to_bits()),
            graph_active: AtomicBool::new(cfg.graph_enabled),
            stop_all: AtomicBool::new(false),
            stream_stop: AtomicBool::new(false),
            reopen_requested: AtomicBool::new(false),
            device_list_requested: AtomicBool::new(true),
            cached_output_devices: Mutex::new(Vec::new()),
            wakeup: (Mutex::new(false), Condvar::new()),
            active_sr: AtomicU32::new(48000),
            active_buffer_ms: AtomicU32::new(cfg.buffer_ms as u32),
            total_uf: AtomicU64::new(0),
            total_of: AtomicU64::new(0),
        });
        Self {
            shared,
            manager: None,
        }
    }

    pub fn start(&mut self) {
        if self.manager.is_some() {
            return;
        }
        self.shared.stop_all.store(false, Ordering::SeqCst);
        let shared = Arc::clone(&self.shared);
        self.manager = Some(
            thread::Builder::new()
                .name("TacticalHeadsetManager".into())
                .spawn(move || run_manager(shared))
                .expect("spawn audio manager thread"),
        );
    }

    pub fn stop(&mut self) {
        self.shared.stop_all.store(true, Ordering::SeqCst);
        self.shared.stream_stop.store(true, Ordering::SeqCst);
        self.shared.notify_manager();
        if let Some(h) = self.manager.take() {
            let _ = h.join();
        }
    }

    pub fn update_settings(&self, new_cfg: LimiterSettings) {
        let clamped = new_cfg.clamped();
        self.shared.dsp_params.store(clamped.dsp_params());
        self.shared
            .graph_active
            .store(clamped.graph_enabled, Ordering::Relaxed);
        if let Ok(mut g) = self.shared.settings.lock() {
            *g = clamped;
        }
        self.shared.notify_manager();
    }

    pub fn set_graph_active(&self, active: bool) {
        self.shared.graph_active.store(active, Ordering::Relaxed);
        if !active {
            if let Ok(mut lm) = self.shared.live.lock() {
                *lm = LiveMetrics::default();
            }
        }
        self.shared.notify_manager();
    }

    pub fn apply_buffer_ms(&self, buffer_ms: i32) {
        let snapped = (((buffer_ms as f32 / 5.0).round() as i32) * 5).clamp(15, 100);
        if let Ok(mut g) = self.shared.settings.lock() {
            g.buffer_ms = snapped;
        }
        if self.shared.active_buffer_ms.load(Ordering::Relaxed) != snapped as u32 {
            self.shared.reopen_requested.store(true, Ordering::SeqCst);
            self.shared.stream_stop.store(true, Ordering::SeqCst);
            self.shared.notify_manager();
        }
    }

    pub fn apply_output_device(&self, name: String) {
        if let Ok(mut g) = self.shared.settings.lock() {
            g.output_device = name.trim().to_string();
        }
        self.shared.reopen_requested.store(true, Ordering::SeqCst);
        self.shared.stream_stop.store(true, Ordering::SeqCst);
        self.shared.notify_manager();
    }

    pub fn retry_device_setup(&self) {
        self.shared.reopen_requested.store(true, Ordering::SeqCst);
        self.shared.stream_stop.store(true, Ordering::SeqCst);
        self.shared.notify_manager();
    }

    pub fn start_buffer_scan(&self) {
        let uf = self.shared.total_uf.load(Ordering::Relaxed);
        let of = self.shared.total_of.load(Ordering::Relaxed);
        if let Ok(mut sc) = self.shared.scan.lock() {
            sc.active = true;
            sc.in_last = None;
            sc.out_last = None;
            sc.max_jitter_ms = 0.0;
            sc.start_uf = uf;
            sc.start_of = of;
        }
        self.shared.scan_active.store(true, Ordering::Release);
    }

    pub fn finish_buffer_scan(&self) -> (i32, f32) {
        self.shared.scan_active.store(false, Ordering::Release);
        let uf_now = self.shared.total_uf.load(Ordering::Relaxed);
        let of_now = self.shared.total_of.load(Ordering::Relaxed);
        let (jitter, uf_delta, of_delta) = if let Ok(mut sc) = self.shared.scan.lock() {
            sc.active = false;
            (
                sc.max_jitter_ms,
                uf_now.saturating_sub(sc.start_uf),
                of_now.saturating_sub(sc.start_of),
            )
        } else {
            (0.0, 0, 0)
        };

        let mut raw_rec = 15.0 + jitter * 1.8;
        if uf_delta > 0 {
            raw_rec = (raw_rec + uf_delta as f32 * 12.0).max(50.0);
        }
        if of_delta > 0 {
            raw_rec += 10.0;
        }
        let rec_ms = (((raw_rec / 5.0).round() as i32) * 5).clamp(15, 100);
        (rec_ms, jitter)
    }

    pub fn get_telemetry(&self) -> TelemetrySnapshot {
        self.shared
            .telemetry
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }

    pub fn request_output_devices_refresh(&self) {
        self.shared
            .device_list_requested
            .store(true, Ordering::Release);
        self.shared.notify_manager();
    }

    pub fn cached_output_devices(&self) -> Vec<String> {
        self.shared
            .cached_output_devices
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

impl Drop for LimiterEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

fn make_stereo_float32_format(sample_rate: u32) -> WAVEFORMATEXTENSIBLE {
    WAVEFORMATEXTENSIBLE {
        Format: WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
            nChannels: 2,
            nSamplesPerSec: sample_rate,
            nAvgBytesPerSec: sample_rate * 8,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 22,
        },
        Samples: windows::Win32::Media::Audio::WAVEFORMATEXTENSIBLE_0 {
            wValidBitsPerSample: 32,
        },
        dwChannelMask: SPEAKER_FRONT_LEFT_RIGHT,
        SubFormat: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
    }
}

struct EventHandleGuard(HANDLE);

impl Drop for EventHandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

struct ActiveStreams {
    cap_thread: Option<JoinHandle<()>>,
    ren_thread: Option<JoinHandle<()>>,
    out_id: String,
    out_name: String,
}

impl ActiveStreams {
    fn is_alive(&self) -> bool {
        let cap_ok = self.cap_thread.as_ref().is_some_and(|h| !h.is_finished());
        let ren_ok = self.ren_thread.as_ref().is_some_and(|h| !h.is_finished());
        cap_ok && ren_ok
    }

    fn stop_and_join(&mut self, shared: &SharedState) {
        shared.stream_stop.store(true, Ordering::SeqCst);
        if let Some(h) = self.cap_thread.take() {
            let _ = h.join();
        }
        if let Some(h) = self.ren_thread.take() {
            let _ = h.join();
        }
    }
}

fn open_wasapi_pair(
    shared: &Arc<SharedState>,
    cap_id: &str,
    ren_id: &str,
    ren_name: &str,
    buf_ms: i32,
) -> Result<ActiveStreams, String> {
    let ren_dev = get_device_by_id(ren_id).map_err(|e| format!("출력 장치 열기 실패: {e}"))?;

    // Probe native headset mix sample rate to prefer zero resampling
    let out_native_sr = unsafe {
        let mut sr = 48000u32;
        if let Ok(ac) = ren_dev.Activate::<IAudioClient>(CLSCTX_ALL, None) {
            if let Ok(mix_ptr) = ac.GetMixFormat() {
                if !mix_ptr.is_null() {
                    sr = (*mix_ptr).nSamplesPerSec;
                    CoTaskMemFree(Some(mix_ptr as *const _));
                }
            }
        }
        sr
    };
    drop(ren_dev);

    let primary_sr = if out_native_sr == 44100 || out_native_sr == 48000 {
        out_native_sr
    } else {
        48000
    };
    let mut rates = vec![primary_sr];
    for r in [48000u32, 44100u32] {
        if !rates.contains(&r) {
            rates.push(r);
        }
    }
    if out_native_sr == 96000 && !rates.contains(&96000) {
        rates.push(96000);
    }

    let wasapi_lat_ms = (buf_ms as f32 * 0.6).clamp(10.0, 45.0);
    let hns_duration = (wasapi_lat_ms * 10_000.0).round() as i64; // 100-ns units
    let ring_cap_ms = (buf_ms as f32 * 4.5).max(220.0);

    // Try candidate sample rates by actually starting both audio threads and awaiting their
    // synchronous startup handshake (eliminates redundant double-Initialize AND guarantees
    // dsp_ready is NEVER true if either WASAPI thread fails Initialize/SetEventHandle/Start).
    let mut last_err = String::new();
    for &sr in &rates {
        let (pipe_tx, pipe_rx) = create_lockfree_audio_pipe(sr, ring_cap_ms, buf_ms as f32);
        let (cap_ready_tx, cap_ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);
        let (ren_ready_tx, ren_ready_rx) = mpsc::sync_channel::<Result<(), String>>(1);

        shared.stream_stop.store(false, Ordering::SeqCst);

        let cap_id_owned = cap_id.to_string();
        let ren_id_owned = ren_id.to_string();
        let sh_cap = Arc::clone(shared);
        let sh_ren = Arc::clone(shared);

        let cap_thread = thread::Builder::new()
            .name("WasapiCaptureDsp".into())
            .spawn(move || {
                run_capture_loop(sh_cap, cap_id_owned, sr, hns_duration, pipe_tx, cap_ready_tx)
            })
            .map_err(|e| e.to_string())?;

        let ren_thread = thread::Builder::new()
            .name("WasapiRenderOut".into())
            .spawn(move || {
                run_render_loop(sh_ren, ren_id_owned, sr, hns_duration, pipe_rx, ren_ready_tx)
            })
            .map_err(|e| e.to_string())?;

        let timeout = Duration::from_secs(3);
        let cap_res = cap_ready_rx
            .recv_timeout(timeout)
            .unwrap_or_else(|_| Err(format!("Capture start timeout {sr}Hz")));
        let ren_res = ren_ready_rx
            .recv_timeout(timeout)
            .unwrap_or_else(|_| Err(format!("Render start timeout {sr}Hz")));

        match (cap_res, ren_res) {
            (Ok(()), Ok(())) => {
                shared.active_sr.store(sr, Ordering::Relaxed);
                shared.active_buffer_ms.store(buf_ms as u32, Ordering::Relaxed);
                return Ok(ActiveStreams {
                    cap_thread: Some(cap_thread),
                    ren_thread: Some(ren_thread),
                    out_id: ren_id.to_string(),
                    out_name: ren_name.to_string(),
                });
            }
            (c_r, r_r) => {
                shared.stream_stop.store(true, Ordering::SeqCst);
                let _ = cap_thread.join();
                let _ = ren_thread.join();
                last_err = match (c_r, r_r) {
                    (Err(e), _) => e,
                    (_, Err(e)) => e,
                    _ => format!("DSP init failed {sr}Hz"),
                };
            }
        }
    }

    Err(format!("DSP 스트림 오류: {last_err}"))
}

fn run_capture_loop(
    shared: Arc<SharedState>,
    cap_id: String,
    sr: u32,
    hns_duration: i64,
    mut pipe_tx: LockFreeAudioWriter,
    ready_tx: SyncSender<Result<(), String>>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);

        let init_res = (|| -> windows::core::Result<(IAudioClient, IAudioCaptureClient, EventHandleGuard)> {
            let dev = get_device_by_id(&cap_id)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = make_stereo_float32_format(sr);
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                hns_duration,
                0,
                &fmt.Format as *const WAVEFORMATEX,
                None,
            )?;

            let event = EventHandleGuard(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(event.0)?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok((client, capture, event))
        })();

        let (client, capture, event) = match init_res {
            Ok(v) => {
                let _ = ready_tx.send(Ok(()));
                v
            }
            Err(e) => {
                let _ = ready_tx.send(Err(format!("Capture init {sr}Hz: {e}")));
                CoUninitialize();
                return;
            }
        };

        let mut dsp = BrickwallDspProcessor::new(sr, LOOKAHEAD_MS);
        let mut in_scratch: Vec<StereoFrame> = Vec::with_capacity(2048);

        while !shared.stream_stop.load(Ordering::Relaxed) && !shared.stop_all.load(Ordering::Relaxed) {
            let _ = WaitForSingleObject(event.0, 40);
            if shared.stream_stop.load(Ordering::Relaxed) || shared.stop_all.load(Ordering::Relaxed) {
                break;
            }

            loop {
                let pkt_len = match capture.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(_) => {
                        shared.reopen_requested.store(true, Ordering::SeqCst);
                        shared.stream_stop.store(true, Ordering::SeqCst);
                        shared.notify_manager();
                        break;
                    }
                };
                if pkt_len == 0 {
                    break;
                }

                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames = 0u32;
                let mut buf_flags = 0u32;
                if capture
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut buf_flags, None, None)
                    .is_err()
                {
                    shared.reopen_requested.store(true, Ordering::SeqCst);
                    shared.stream_stop.store(true, Ordering::SeqCst);
                    shared.notify_manager();
                    break;
                }

                let nf = num_frames as usize;
                if nf > 0 {
                    in_scratch.resize(nf, [0.0, 0.0]);
                    if (buf_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0 || data_ptr.is_null() {
                        in_scratch.fill([0.0, 0.0]);
                    } else {
                        let src = std::slice::from_raw_parts(data_ptr as *const StereoFrame, nf);
                        for (dst, s) in in_scratch.iter_mut().zip(src.iter()) {
                            dst[0] = if s[0].is_finite() { s[0] } else { 0.0 };
                            dst[1] = if s[1].is_finite() { s[1] } else { 0.0 };
                        }
                    }
                }
                let _ = capture.ReleaseBuffer(num_frames);

                if nf == 0 {
                    continue;
                }

                // Manual jitter scan sampling (single atomic check = zero lock cost when inactive)
                if shared.scan_active.load(Ordering::Relaxed) {
                    if let Ok(mut sc) = shared.scan.try_lock() {
                        if sc.active {
                            let now = Instant::now();
                            if let Some(prev) = sc.in_last {
                                let expected_ms = nf as f32 * 1000.0 / sr as f32;
                                let gap_ms = now.duration_since(prev).as_secs_f32() * 1000.0;
                                let jit = (gap_ms - expected_ms).abs();
                                if jit > sc.max_jitter_ms {
                                    sc.max_jitter_ms = jit;
                                }
                            }
                            sc.in_last = Some(now);
                        }
                    }
                }

                // Wait-free atomic load (zero Mutex, zero String clone, zero heap allocation!)
                let cfg = shared.dsp_params.load();
                let want_tel = shared.graph_active.load(Ordering::Relaxed);
                let offset_db = shared.headset_offset_db();

                let (y_out, metrics) = dsp.process_block(&in_scratch[..nf], &cfg, offset_db, want_tel);

                // Wait-free SPSC ringbuf push (zero Mutex contention with render thread!)
                pipe_tx.write(y_out);
                if pipe_tx.overflows > 0 {
                    shared.total_of.store(pipe_tx.overflows, Ordering::Relaxed);
                }

                if want_tel {
                    if let Ok(mut lm) = shared.live.try_lock() {
                        lm.in_db = metrics.in_db.max(lm.in_db - 1.5);
                        lm.out_db = metrics.out_db.max(lm.out_db - 1.5);
                        lm.gr_db = metrics.gr_db.max(lm.gr_db - 1.0);
                        lm.boost_db = metrics.boost_db.max(lm.boost_db - 1.0);
                        if metrics.tinnitus_cut_db > 1.0 {
                            lm.tin_db = metrics.tinnitus_cut_db.max(lm.tin_db - 1.5);
                            lm.tin_hz = metrics.tinnitus_freq_hz;
                        } else {
                            lm.tin_db = (lm.tin_db - 2.0).max(0.0);
                        }
                    }
                }
            }
        }

        let _ = client.Stop();
        drop(event);
        CoUninitialize();
    }
}

fn run_render_loop(
    shared: Arc<SharedState>,
    ren_id: String,
    sr: u32,
    hns_duration: i64,
    mut pipe_rx: LockFreeAudioReader,
    ready_tx: SyncSender<Result<(), String>>,
) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_ABOVE_NORMAL);

        let init_res = (|| -> windows::core::Result<(IAudioClient, IAudioRenderClient, u32, EventHandleGuard)> {
            let dev = get_device_by_id(&ren_id)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = make_stereo_float32_format(sr);
            let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                flags,
                hns_duration,
                0,
                &fmt.Format as *const WAVEFORMATEX,
                None,
            )?;

            let buf_frames = client.GetBufferSize()?;
            let event = EventHandleGuard(CreateEventW(None, false, false, None)?);
            client.SetEventHandle(event.0)?;
            let render: IAudioRenderClient = client.GetService()?;

            // Pre-fill silence so Start() begins cleanly
            if let Ok(ptr) = render.GetBuffer(buf_frames) {
                std::ptr::write_bytes(ptr, 0, (buf_frames as usize) * 8);
                let _ = render.ReleaseBuffer(buf_frames, 0);
            }
            client.Start()?;
            Ok((client, render, buf_frames, event))
        })();

        let (client, render, buf_frames, event) = match init_res {
            Ok(v) => {
                let _ = ready_tx.send(Ok(()));
                v
            }
            Err(e) => {
                let _ = ready_tx.send(Err(format!("Render init {sr}Hz: {e}")));
                CoUninitialize();
                return;
            }
        };

        while !shared.stream_stop.load(Ordering::Relaxed) && !shared.stop_all.load(Ordering::Relaxed) {
            let _ = WaitForSingleObject(event.0, 40);
            if shared.stream_stop.load(Ordering::Relaxed) || shared.stop_all.load(Ordering::Relaxed) {
                break;
            }

            let padding = match client.GetCurrentPadding() {
                Ok(p) => p,
                Err(_) => {
                    shared.reopen_requested.store(true, Ordering::SeqCst);
                    shared.stream_stop.store(true, Ordering::SeqCst);
                    shared.notify_manager();
                    break;
                }
            };
            let avail = buf_frames.saturating_sub(padding);
            if avail == 0 {
                continue;
            }

            if shared.scan_active.load(Ordering::Relaxed) {
                if let Ok(mut sc) = shared.scan.try_lock() {
                    if sc.active {
                        let now = Instant::now();
                        if let Some(prev) = sc.out_last {
                            let expected_ms = avail as f32 * 1000.0 / sr as f32;
                            let gap_ms = now.duration_since(prev).as_secs_f32() * 1000.0;
                            let jit = (gap_ms - expected_ms).abs();
                            if jit > sc.max_jitter_ms {
                                sc.max_jitter_ms = jit;
                            }
                        }
                        sc.out_last = Some(now);
                    }
                }
            }

            match render.GetBuffer(avail) {
                Ok(ptr) => {
                    let dst = std::slice::from_raw_parts_mut(ptr as *mut StereoFrame, avail as usize);
                    // Lock-free SPSC drain + thread-private midpoint PI resampler (zero Mutex!)
                    pipe_rx.read_into(dst);
                    let uf = pipe_rx.underflows();
                    if uf > 0 {
                        shared.total_uf.store(uf, Ordering::Relaxed);
                    }
                    let rx_of = pipe_rx.overflows();
                    if rx_of > 0 {
                        shared.total_of.fetch_max(rx_of, Ordering::Relaxed);
                    }
                    let _ = render.ReleaseBuffer(avail, 0);
                }
                Err(_) => {
                    shared.reopen_requested.store(true, Ordering::SeqCst);
                    shared.stream_stop.store(true, Ordering::SeqCst);
                    shared.notify_manager();
                    break;
                }
            }
        }

        let _ = client.Stop();
        drop(event);
        CoUninitialize();
    }
}

fn run_manager(shared: Arc<SharedState>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }

    let mut vol_watcher = EndpointVolumeWatcher::new();
    let mut active_streams: Option<ActiveStreams> = None;
    let mut dsp_ready = false;
    let mut vbcable_missing = false;
    let mut error_reason = String::new();
    let mut device_name = "감지 중".to_string();

    let init_pipeline = |vol_watcher: &mut EndpointVolumeWatcher,
                             active_streams: &mut Option<ActiveStreams>,
                             dsp_ready: &mut bool,
                             vbcable_missing: &mut bool,
                             error_reason: &mut String,
                             device_name: &mut String| {
        if let Some(mut st) = active_streams.take() {
            st.stop_and_join(&shared);
        }
        vol_watcher.close();
        *dsp_ready = false;

        let cfg = shared.settings.lock().map(|g| g.clone()).unwrap_or_default();
        let vbc_in = find_vbcable_input_endpoint();
        let vbc_cap = find_vbcable_capture_endpoint();
        let real_ep = find_preferred_real_headset(&cfg.output_device);

        if vbc_in.is_none() || vbc_cap.is_none() {
            *vbcable_missing = true;
            *error_reason = "VB-CABLE 드라이버 설치가 필요합니다".into();
            if let Some(ep) = real_ep {
                *device_name = ep.friendly_name;
            }
            return;
        }
        *vbcable_missing = false;

        let Some(real_ep) = real_ep else {
            *error_reason = "출력 헤드셋/스피커를 찾을 수 없습니다".into();
            *device_name = "장치 없음".into();
            return;
        };

        let vbc_in = vbc_in.unwrap();
        let vbc_cap = vbc_cap.unwrap();
        ensure_endpoint_unity_unmuted(&vbc_in.endpoint_id);
        ensure_endpoint_unity_unmuted(&vbc_cap.endpoint_id);

        vol_watcher.attach(&real_ep.endpoint_id);
        shared.set_headset_offset_db(vol_watcher.get_level_db(0.0));
        *device_name = real_ep.friendly_name.clone();

        match open_wasapi_pair(
            &shared,
            &vbc_cap.endpoint_id,
            &real_ep.endpoint_id,
            &real_ep.friendly_name,
            cfg.buffer_ms,
        ) {
            Ok(streams) => {
                *device_name = streams.out_name.clone();
                *active_streams = Some(streams);
                *dsp_ready = true;
                error_reason.clear();
            }
            Err(e) => {
                *error_reason = e;
                *dsp_ready = false;
            }
        }
    };

    init_pipeline(
        &mut vol_watcher,
        &mut active_streams,
        &mut dsp_ready,
        &mut vbcable_missing,
        &mut error_reason,
        &mut device_name,
    );

    if let Ok(mut devs) = shared.cached_output_devices.lock() {
        *devs = list_non_vbcable_playback_names();
    }
    shared.device_list_requested.store(false, Ordering::Release);

    let mut last_vol_poll = Instant::now();
    let mut last_device_watch = Instant::now();

    while !shared.stop_all.load(Ordering::Relaxed) {
        let mut need_reopen = shared.reopen_requested.swap(false, Ordering::SeqCst);

        // Detect unexpected audio thread exit immediately so UI never reports healthy while silent
        if dsp_ready {
            let alive = active_streams.as_ref().is_some_and(ActiveStreams::is_alive);
            if !alive {
                dsp_ready = false;
                need_reopen = true;
            }
        }

        // Periodic hotplug recovery & automatic Windows default output device tracking
        let watch_interval = if dsp_ready {
            Duration::from_secs(2)
        } else {
            Duration::from_millis(1500)
        };
        if !need_reopen && last_device_watch.elapsed() >= watch_interval {
            last_device_watch = Instant::now();
            let cfg_snap = shared.settings.lock().map(|g| g.clone()).unwrap_or_default();

            if !dsp_ready {
                // Retry automatically whenever a headset is plugged back in or VB-CABLE becomes active
                let has_vbc = find_vbcable_input_endpoint().is_some()
                    && find_vbcable_capture_endpoint().is_some();
                let target = find_preferred_real_headset(&cfg_snap.output_device);
                if has_vbc && target.is_some() {
                    need_reopen = true;
                } else {
                    vbcable_missing = !has_vbc;
                    if let Some(ep) = target {
                        device_name = ep.friendly_name;
                    } else {
                        device_name = "장치 없음".into();
                    }
                }
            } else if let Some(ref st) = active_streams {
                if cfg_snap.output_device.is_empty() {
                    // Auto mode: track Windows default playback device switches
                    if let Some(def_ep) = get_default_playback_endpoint() {
                        if !def_ep.is_vbcable && def_ep.endpoint_id != st.out_id {
                            need_reopen = true;
                        }
                    }
                } else if let Some(pref_ep) = find_preferred_real_headset(&cfg_snap.output_device) {
                    // Manual mode: automatically return to user's chosen headset if it reconnects
                    if pref_ep.endpoint_id != st.out_id {
                        need_reopen = true;
                    }
                }
            }
        }

        if need_reopen {
            last_device_watch = Instant::now();
            init_pipeline(
                &mut vol_watcher,
                &mut active_streams,
                &mut dsp_ready,
                &mut vbcable_missing,
                &mut error_reason,
                &mut device_name,
            );
            if let Ok(mut devs) = shared.cached_output_devices.lock() {
                *devs = list_non_vbcable_playback_names();
            }
            shared.device_list_requested.store(false, Ordering::Release);
        } else if shared.device_list_requested.swap(false, Ordering::AcqRel) {
            let fresh = list_non_vbcable_playback_names();
            if let Ok(mut devs) = shared.cached_output_devices.lock() {
                *devs = fresh;
            }
        }

        // Low-frequency safe headset volume polling (3s, zero COM callback crash risk)
        if last_vol_poll.elapsed() >= Duration::from_secs(3) {
            last_vol_poll = Instant::now();
            let cur = shared.headset_offset_db();
            shared.set_headset_offset_db(vol_watcher.get_level_db(cur));
        }

        let cfg = shared.settings.lock().map(|g| g.clone()).unwrap_or_default();
        let graph_on = shared.graph_active.load(Ordering::Relaxed);
        let active = cfg.enabled && dsp_ready;
        let standby_reason = if !dsp_ready {
            if error_reason.is_empty() {
                "DSP 초기화 중".into()
            } else {
                error_reason.clone()
            }
        } else if !cfg.enabled {
            "리미터 꺼짐 (바이패스)".into()
        } else {
            String::new()
        };

        let (in_db, out_db, gr_db, boost_db, tin_db, tin_hz) = if graph_on {
            if let Ok(mut lm) = shared.live.lock() {
                let vals = (lm.in_db, lm.out_db, lm.gr_db, lm.boost_db, lm.tin_db, lm.tin_hz);
                lm.in_db = (lm.in_db - 2.5).max(FLOOR_DB);
                lm.out_db = (lm.out_db - 2.5).max(FLOOR_DB);
                lm.gr_db = (lm.gr_db - 1.8).max(0.0);
                lm.boost_db = (lm.boost_db - 1.8).max(0.0);
                lm.tin_db = (lm.tin_db - 3.0).max(0.0);
                vals
            } else {
                (FLOOR_DB, FLOOR_DB, 0.0, 0.0, 0.0, 0.0)
            }
        } else {
            (FLOOR_DB, FLOOR_DB, 0.0, 0.0, 0.0, 0.0)
        };

        if let Ok(mut tel) = shared.telemetry.lock() {
            *tel = TelemetrySnapshot {
                input_db: in_db,
                output_db: out_db,
                gain_reduction_db: gr_db,
                boost_db,
                tinnitus_cut_db: tin_db,
                tinnitus_freq_hz: tin_hz,
                ceiling_db: cfg.ceiling_db,
                floor_db: cfg.floor_db,
                is_limiting: active && graph_on && gr_db > 0.25,
                is_boosting: active && graph_on && boost_db > 0.4,
                is_notching: active && graph_on && tin_db > 2.0,
                device_name: device_name.clone(),
                limiter_active: active,
                standby_reason,
                dsp_ready,
                vbcable_missing,
            };
        }

        let wait_dur = if graph_on {
            Duration::from_millis(66)
        } else if !dsp_ready {
            Duration::from_millis(1500)
        } else {
            Duration::from_secs(2)
        };
        let (lock, cv) = &shared.wakeup;
        if let Ok(mut guard) = lock.lock() {
            if !*guard {
                let (g2, _) = cv.wait_timeout(guard, wait_dur).unwrap();
                guard = g2;
            }
            *guard = false;
        }
    }

    if let Some(mut st) = active_streams.take() {
        st.stop_and_join(&shared);
    }
    vol_watcher.close();
    unsafe {
        CoUninitialize();
    }
}
