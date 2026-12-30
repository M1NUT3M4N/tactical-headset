//! Native Rust 3-stage Mastering DSP Engine + Critically-Damped Midpoint PI Ring Buffer.
//!
//! - Stage 0 (Built-in): 129-tap Windowed-Sinc FIR Adaptive Tinnitus Notch (-45 dB on 2.2-15 kHz pure tones)
//! - Stage 1: Continuous Pre-Lookahead Peak-Envelope Upward Compression (-66..-60 dB smoothstep noise gate)
//! - Stage 2: Exact Block-Reduced O(N) 5.0 ms Lookahead + 2.5 ms FIR Mastering Brickwall (0.000 dB overshoot)
//! - Zero heap allocations on the audio callback hot path.

use crate::config::DspParams;
use ringbuf::traits::{Consumer, Producer, Split};
use ringbuf::{HeapCons, HeapProd, HeapRb};
use rustfft::{num_complex::Complex, Fft, FftPlanner};
use std::f32::consts::PI;
use std::sync::Arc;

pub const FLOOR_DB: f32 = -72.0;
pub const BOOST_OFF_DB: f32 = -60.0;
const LN10_OVER_20: f32 = std::f32::consts::LN_10 / 20.0;
const UPWARD_SLOPE: f32 = 0.85;
const MAX_BOOST_DB: f32 = 18.0;
pub const NOISE_GATE_LOW_DB: f32 = -66.0;
const NOISE_GATE_HIGH_DB: f32 = -60.0;
const BOOST_DET_ATTACK_MS: f32 = 1.5;
const BOOST_DET_RELEASE_MS: f32 = 120.0;
const BOOST_ATTACK_MS: f32 = 12.0;
const BOOST_RELEASE_MS: f32 = 8.0;
pub const LOOKAHEAD_MS: f32 = 5.0;
const SMOOTH_ATTACK_MS: f32 = 2.5;
const SUB_STEP: usize = 32;

/// Stereo frame `[L, R]`.
pub type StereoFrame = [f32; 2];

/// Bi-directional critically-damped midpoint PI rate-matching stereo ring buffer.
///
/// Absorbs +-0.40% clock drift (<7 cents, inaudible) with zero underflows/overflows down to 15 ms.
pub struct AudioRingBuffer {
    cap: usize,
    target: usize,
    buf: Vec<StereoFrame>,
    rpos: f64,
    wpos: usize,
    count: f64,
    err_int: f64,
    primed: bool,
    need_fade_in: bool,
    fade_in_96: [f32; 96],
    fade_out_64: [f32; 64],
    pub underflows: u64,
    pub overflows: u64,
}

impl AudioRingBuffer {
    pub fn new(sample_rate: u32, capacity_ms: f32, target_cushion_ms: f32) -> Self {
        let sr = sample_rate.max(8000) as f64;
        let cap = ((sr * capacity_ms as f64 / 1000.0).round() as usize).max(8192);
        let target = ((sr * target_cushion_ms as f64 / 1000.0).round() as usize).max(720);
        let mut fade_in_96 = [0.0f32; 96];
        for (i, v) in fade_in_96.iter_mut().enumerate() {
            *v = i as f32 / 95.0;
        }
        let mut fade_out_64 = [0.0f32; 64];
        for (i, v) in fade_out_64.iter_mut().enumerate() {
            *v = 1.0 - (i as f32 / 63.0);
        }
        Self {
            cap,
            target,
            buf: vec![[0.0, 0.0]; cap],
            rpos: 0.0,
            wpos: 0,
            count: 0.0,
            err_int: 0.0,
            primed: false,
            need_fade_in: false,
            fade_in_96,
            fade_out_64,
            underflows: 0,
            overflows: 0,
        }
    }

    #[cfg(test)]
    pub fn target_samples(&self) -> usize {
        self.target
    }

    pub fn write(&mut self, mut frames: &[StereoFrame]) {
        let mut n = frames.len();
        if n == 0 {
            return;
        }
        if n >= self.cap - 64 {
            let start = n.saturating_sub(self.target);
            frames = &frames[start..];
            n = frames.len();
            self.rpos = 0.0;
            self.wpos = 0;
            self.count = 0.0;
        }
        if self.count + n as f64 > (self.cap - 64) as f64 {
            let drop = ((self.count + n as f64) - self.target as f64).max(0.0) as usize;
            self.rpos = (self.rpos + drop as f64) % self.cap as f64;
            self.count = (self.count - drop as f64).max(0.0);
            self.overflows += 1;
        }
        let first = n.min(self.cap - self.wpos);
        self.buf[self.wpos..self.wpos + first].copy_from_slice(&frames[..first]);
        let rem = n - first;
        if rem > 0 {
            self.buf[..rem].copy_from_slice(&frames[first..]);
        }
        self.wpos = (self.wpos + n) % self.cap;
        self.count += n as f64;
        if !self.primed && self.count >= (self.target + (n / 2)) as f64 {
            self.primed = true;
            self.need_fade_in = true;
        }
    }

    pub fn read_into(&mut self, out: &mut [StereoFrame]) {
        let n = out.len();
        if n == 0 {
            return;
        }
        if !self.primed || self.count < 2.0 {
            out.fill([0.0, 0.0]);
            return;
        }

        let eff_target = (self.target as f64).max(n as f64 * 1.5 + 64.0);
        let mid_count = self.count - 0.5 * n as f64;
        let err = (mid_count - eff_target) / eff_target;
        if err.abs() < 0.25 {
            self.err_int = (self.err_int + err * 0.000020).clamp(-0.0038, 0.0038);
        }
        let p_term = if err.abs() < 0.02 {
            0.0
        } else {
            (err - 0.02_f64.copysign(err)) * 0.030
        };
        let step = 1.0 + (p_term + self.err_int).clamp(-0.0040, 0.0040);

        let need = n as f64 * step + 2.0;
        if self.count < need {
            let avail = ((self.count as isize - 1).max(0) as usize).min(n);
            if avail > 0 {
                let r0 = (self.rpos as usize) % self.cap;
                let first = avail.min(self.cap - r0);
                out[..first].copy_from_slice(&self.buf[r0..r0 + first]);
                let rem = avail - first;
                if rem > 0 {
                    out[first..avail].copy_from_slice(&self.buf[..rem]);
                }
                if avail >= 64 {
                    for (s, g) in out[avail - 64..avail].iter_mut().zip(self.fade_out_64.iter()) {
                        s[0] *= *g;
                        s[1] *= *g;
                    }
                } else if avail > 1 {
                    let denom = (avail - 1) as f32;
                    for (i, s) in out[..avail].iter_mut().enumerate() {
                        let g = 1.0 - (i as f32 / denom);
                        s[0] *= g;
                        s[1] *= g;
                    }
                }
            }
            for s in &mut out[avail..] {
                *s = [0.0, 0.0];
            }
            self.rpos = self.wpos as f64;
            self.count = 0.0;
            self.primed = false;
            self.underflows += 1;
            return;
        }

        if (step - 1.0).abs() < 1e-9 && (self.rpos - self.rpos.round()).abs() < 1e-4 {
            let r0 = (self.rpos.round() as usize) % self.cap;
            let first = n.min(self.cap - r0);
            out[..first].copy_from_slice(&self.buf[r0..r0 + first]);
            let rem = n - first;
            if rem > 0 {
                out[first..n].copy_from_slice(&self.buf[..rem]);
            }
            self.rpos = ((r0 + n) % self.cap) as f64;
            self.count -= n as f64;
        } else {
            let cap_f = self.cap as f64;
            let mut pos = self.rpos;
            for dst in out.iter_mut() {
                let i0 = (pos as usize) % self.cap;
                let i1 = if i0 + 1 == self.cap { 0 } else { i0 + 1 };
                let frac = (pos - pos.floor()) as f32;
                let a = self.buf[i0];
                let b = self.buf[i1];
                dst[0] = a[0] + (b[0] - a[0]) * frac;
                dst[1] = a[1] + (b[1] - a[1]) * frac;
                pos += step;
                if pos >= cap_f {
                    pos -= cap_f;
                }
            }
            self.rpos = pos;
            self.count -= n as f64 * step;
        }

        if self.need_fade_in {
            self.need_fade_in = false;
            if n >= 96 {
                for (s, g) in out[..96].iter_mut().zip(self.fade_in_96.iter()) {
                    s[0] *= *g;
                    s[1] *= *g;
                }
            } else if n > 1 {
                let denom = (n - 1) as f32;
                for (i, s) in out.iter_mut().enumerate() {
                    let g = i as f32 / denom;
                    s[0] *= g;
                    s[1] *= g;
                }
            }
        }
    }
}

/// Wait-free SPSC producer owned exclusively by the WASAPI capture thread (zero locks, zero allocs).
pub struct LockFreeAudioWriter {
    prod: HeapProd<StereoFrame>,
    pub overflows: u64,
}

impl LockFreeAudioWriter {
    #[inline]
    pub fn write(&mut self, frames: &[StereoFrame]) {
        if frames.is_empty() {
            return;
        }
        let pushed = self.prod.push_slice(frames);
        if pushed < frames.len() {
            self.overflows += 1;
        }
    }
}

/// Lock-free SPSC consumer owned exclusively by the WASAPI render thread.
///
/// Drains incoming frames from the wait-free `ringbuf` into a thread-private `AudioRingBuffer`
/// (zero Mutex contention!) where the critically-damped midpoint PI controller runs.
pub struct LockFreeAudioReader {
    cons: HeapCons<StereoFrame>,
    drain_scratch: Vec<StereoFrame>,
    local_ring: AudioRingBuffer,
}

impl LockFreeAudioReader {
    #[inline]
    pub fn read_into(&mut self, out: &mut [StereoFrame]) {
        loop {
            let n = self.cons.pop_slice(&mut self.drain_scratch);
            if n == 0 {
                break;
            }
            self.local_ring.write(&self.drain_scratch[..n]);
            if n < self.drain_scratch.len() {
                break;
            }
        }
        self.local_ring.read_into(out);
    }

    pub fn underflows(&self) -> u64 {
        self.local_ring.underflows
    }

    pub fn overflows(&self) -> u64 {
        self.local_ring.overflows
    }
}

pub fn create_lockfree_audio_pipe(
    sample_rate: u32,
    capacity_ms: f32,
    target_cushion_ms: f32,
) -> (LockFreeAudioWriter, LockFreeAudioReader) {
    let sr = sample_rate.max(8000) as f64;
    let spsc_cap = ((sr * capacity_ms as f64 / 1000.0).round() as usize).max(8192);
    let rb = HeapRb::<StereoFrame>::new(spsc_cap);
    let (prod, cons) = rb.split();
    let writer = LockFreeAudioWriter { prod, overflows: 0 };
    let reader = LockFreeAudioReader {
        cons,
        drain_scratch: vec![[0.0, 0.0]; 2048],
        local_ring: AudioRingBuffer::new(sample_rate, capacity_ms, target_cushion_ms),
    };
    (writer, reader)
}

/// Built-in 129-tap Windowed-Sinc FIR Adaptive Tinnitus Suppressor (-45 dB on 2.2-15 kHz rings).
pub struct AdaptiveTinnitusNotch {
    sr: f32,
    fft_n: usize,
    fft: Arc<dyn Fft<f32>>,
    fft_ring: Vec<f32>,
    hann: Vec<f32>,
    fft_buf: Vec<Complex<f32>>,
    fft_scratch: Vec<Complex<f32>>,
    mag_band: Vec<f32>,
    neighbors: Vec<f32>,
    lo_bin: usize,
    hi_bin: usize,

    num_taps: usize,
    half: usize,
    ov_len: usize,
    blackman: Vec<f64>,
    overlap: Vec<StereoFrame>,
    kernel: Vec<f32>,
    conv_buf: Vec<StereoFrame>,
    out_buf: Vec<StereoFrame>,

    fft_tick: u32,
    last_found: (bool, f32, f32),
    active_freq: f32,
    mix: f32,
    detect_streak: u32,
    hold_ms: f32,
    last_f: f32,
    last_mix: f32,
}

impl AdaptiveTinnitusNotch {
    pub fn new(sample_rate: u32, num_taps: usize) -> Self {
        let sr = sample_rate.max(8000) as f32;
        let fft_n = 1024usize;
        let mut planner = FftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(fft_n);
        let fft_scratch_len = fft.get_inplace_scratch_len();

        let mut hann = vec![0.0f32; fft_n];
        for (i, h) in hann.iter_mut().enumerate() {
            *h = 0.5 * (1.0 - (2.0 * PI * i as f32 / (fft_n - 1) as f32).cos());
        }

        let bin_hz = sr / fft_n as f32;
        let lo_bin = ((2200.0 / bin_hz).ceil() as usize).min(fft_n / 2 - 1);
        let hi_bin = ((15000.0 / bin_hz).ceil() as usize).min(fft_n / 2);

        let num_taps = num_taps | 1;
        let half = num_taps / 2;
        let ov_len = num_taps - 1;
        let mut blackman = vec![0.0f64; num_taps];
        for (i, w) in blackman.iter_mut().enumerate() {
            let x = i as f64 / (num_taps - 1) as f64;
            *w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * x).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * x).cos();
        }
        let mut kernel = vec![0.0f32; num_taps];
        kernel[half] = 1.0;

        let max_block = 4096usize;
        Self {
            sr,
            fft_n,
            fft,
            fft_ring: vec![0.0; fft_n],
            hann,
            fft_buf: vec![Complex::new(0.0, 0.0); fft_n],
            fft_scratch: vec![Complex::new(0.0, 0.0); fft_scratch_len],
            mag_band: vec![0.0; hi_bin.saturating_sub(lo_bin)],
            neighbors: Vec::with_capacity(32),
            lo_bin,
            hi_bin,
            num_taps,
            half,
            ov_len,
            blackman,
            overlap: vec![[0.0, 0.0]; ov_len],
            kernel,
            conv_buf: vec![[0.0, 0.0]; ov_len + max_block],
            out_buf: vec![[0.0, 0.0]; max_block],
            fft_tick: 0,
            last_found: (false, 0.0, 0.0),
            active_freq: 10100.0,
            mix: 0.0,
            detect_streak: 0,
            hold_ms: 0.0,
            last_f: -1.0,
            last_mix: -1.0,
        }
    }

    pub fn reset(&mut self) {
        self.fft_ring.fill(0.0);
        self.overlap.fill([0.0, 0.0]);
        self.fft_tick = 0;
        self.last_found = (false, 0.0, 0.0);
        self.mix = 0.0;
        self.detect_streak = 0;
        self.hold_ms = 0.0;
        self.last_f = -1.0;
        self.last_mix = -1.0;
    }

    fn build_kernel(&mut self, center_hz: f32, mix: f32, bw_hz: f32) {
        if (center_hz - self.last_f).abs() < 15.0 && (mix - self.last_mix).abs() < 0.015 {
            return;
        }
        self.last_f = center_hz;
        self.last_mix = mix;

        let sr = self.sr as f64;
        let c_hz = center_hz as f64;
        let bw = bw_hz as f64;
        let f1 = (c_hz - bw * 0.5).max(200.0) / sr;
        let f2 = (c_hz + bw * 0.5).min(sr * 0.48) / sr;
        let w_c = 2.0 * std::f64::consts::PI * c_hz / sr;
        let half = self.half as f64;

        let mut bp = [0.0f64; 193];
        let taps = self.num_taps.min(bp.len());
        let mut resp = 0.0f64;
        for i in 0..taps {
            let n = i as f64 - half;
            let s2 = sinc(2.0 * f2 * n);
            let s1 = sinc(2.0 * f1 * n);
            let v = (2.0 * f2 * s2 - 2.0 * f1 * s1) * self.blackman[i];
            bp[i] = v;
            resp += v * (w_c * n).cos();
        }
        let inv_resp = if resp.abs() > 1e-6 { 1.0 / resp } else { 1.0 };
        let m = mix as f64;
        for i in 0..taps {
            let mut h = -m * bp[i] * inv_resp;
            if i == self.half {
                h += 1.0;
            }
            self.kernel[i] = h as f32;
        }
    }

    fn detect_tone(&mut self, block: &[StereoFrame]) -> (bool, f32, f32) {
        let n = block.len();
        if n >= self.fft_n {
            let start = n - self.fft_n;
            for (dst, s) in self.fft_ring.iter_mut().zip(&block[start..]) {
                *dst = 0.5 * (s[0] + s[1]);
            }
        } else {
            self.fft_ring.copy_within(n.., 0);
            let tail = self.fft_n - n;
            for (dst, s) in self.fft_ring[tail..].iter_mut().zip(block) {
                *dst = 0.5 * (s[0] + s[1]);
            }
        }

        self.fft_tick = (self.fft_tick + 1) % 3;
        if self.fft_tick != 0 {
            return self.last_found;
        }

        for i in 0..self.fft_n {
            self.fft_buf[i] = Complex::new(self.fft_ring[i] * self.hann[i], 0.0);
        }
        self.fft
            .process_with_scratch(&mut self.fft_buf, &mut self.fft_scratch);

        let band_len = self.hi_bin.saturating_sub(self.lo_bin);
        if band_len < 16 {
            self.last_found = (false, 0.0, 0.0);
            return self.last_found;
        }

        let mut pk = 0.0f32;
        let mut idx = 0usize;
        for j in 0..band_len {
            let c = self.fft_buf[self.lo_bin + j];
            let m = c.re.hypot(c.im);
            self.mag_band[j] = m;
            if m > pk {
                pk = m;
                idx = j;
            }
        }

        if pk < 5e-4 * (self.fft_n as f32 * 0.25) {
            self.last_found = (false, 0.0, 0.0);
            return self.last_found;
        }

        self.neighbors.clear();
        let lo1 = idx.saturating_sub(14);
        let hi1 = idx.saturating_sub(3);
        let lo2 = (idx + 4).min(band_len);
        let hi2 = (idx + 15).min(band_len);
        self.neighbors.extend_from_slice(&self.mag_band[lo1..hi1]);
        self.neighbors.extend_from_slice(&self.mag_band[lo2..hi2]);
        if self.neighbors.is_empty() {
            self.last_found = (false, 0.0, 0.0);
            return self.last_found;
        }
        self.neighbors
            .sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mid = self.neighbors.len() / 2;
        let med = if self.neighbors.len() % 2 == 1 {
            self.neighbors[mid]
        } else {
            0.5 * (self.neighbors[mid - 1] + self.neighbors[mid])
        };

        let prom_db = 20.0 * ((pk + 1e-12) / (med + 1e-12)).log10();
        if prom_db < 28.0 {
            self.last_found = (false, 0.0, prom_db);
            return self.last_found;
        }

        let delta = if idx > 0 && idx + 1 < band_len {
            let y0 = (self.mag_band[idx - 1] + 1e-12).ln();
            let y1 = (pk + 1e-12).ln();
            let y2 = (self.mag_band[idx + 1] + 1e-12).ln();
            let denom = y0 - 2.0 * y1 + y2;
            if denom.abs() > 1e-9 {
                (0.5 * (y0 - y2) / denom).clamp(-0.5, 0.5)
            } else {
                0.0
            }
        } else {
            0.0
        };

        let hz = ((self.lo_bin + idx) as f32 + delta) * (self.sr / self.fft_n as f32);
        self.last_found = (true, hz, prom_db);
        self.last_found
    }

    pub fn process_block<'a>(
        &'a mut self,
        block: &'a [StereoFrame],
        enabled: bool,
    ) -> (&'a [StereoFrame], f32, f32) {
        if !enabled {
            if self.mix > 0.0 {
                self.reset();
            }
            return (block, 0.0, 0.0);
        }

        let n = block.len();
        if self.ov_len + n > self.conv_buf.len() {
            let new_max = (n * 2).max(self.out_buf.len() * 2);
            self.conv_buf.resize(self.ov_len + new_max, [0.0, 0.0]);
            self.out_buf.resize(new_max, [0.0, 0.0]);
        }

        let dt_ms = n as f32 * 1000.0 / self.sr;
        let (found, hz, _) = self.detect_tone(block);

        let target_mix = if found {
            self.detect_streak = (self.detect_streak + 1).min(10);
            if self.detect_streak >= 3 {
                if self.mix < 0.1 || (hz - self.active_freq).abs() > 400.0 {
                    self.active_freq = hz;
                } else {
                    self.active_freq += 0.35 * (hz - self.active_freq);
                }
                self.hold_ms = 220.0;
                0.995
            } else {
                0.0
            }
        } else {
            self.detect_streak = 0;
            if self.hold_ms > 0.0 {
                self.hold_ms = (self.hold_ms - dt_ms).max(0.0);
                if self.mix > 0.05 { 0.995 } else { 0.0 }
            } else {
                0.0
            }
        };

        let tau = if target_mix > self.mix { 12.0 } else { 80.0 };
        let alpha = 1.0 - (-dt_ms / tau).exp();
        self.mix += alpha * (target_mix - self.mix);
        if self.mix < 0.005 && target_mix == 0.0 {
            self.mix = 0.0;
        }

        let ov = self.ov_len;
        self.conv_buf[..ov].copy_from_slice(&self.overlap);
        self.conv_buf[ov..ov + n].copy_from_slice(block);
        self.overlap.copy_from_slice(&self.conv_buf[n..n + ov]);

        if self.mix <= 0.005 {
            return (block, 0.0, 0.0);
        }

        self.build_kernel(self.active_freq, self.mix, 900.0);
        let taps = self.num_taps;
        for i in 0..n {
            let mut acc_l = 0.0f32;
            let mut acc_r = 0.0f32;
            let slice = &self.conv_buf[i..i + taps];
            for (s, &k) in slice.iter().zip(self.kernel.iter().rev()) {
                acc_l += s[0] * k;
                acc_r += s[1] * k;
            }
            self.out_buf[i] = [acc_l, acc_r];
        }

        let cut_db = -20.0 * (1.0 - self.mix).max(1e-3).log10();
        (&self.out_buf[..n], cut_db, self.active_freq)
    }
}

#[inline]
fn sinc(x: f64) -> f64 {
    if x.abs() < 1e-12 {
        1.0
    } else {
        let px = std::f64::consts::PI * x;
        px.sin() / px
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BlockMetrics {
    pub in_db: f32,
    pub out_db: f32,
    pub gr_db: f32,
    pub boost_db: f32,
    pub tinnitus_cut_db: f32,
    pub tinnitus_freq_hz: f32,
}

/// Complete 3-stage DSP pipeline (zero allocations during steady-state playback).
pub struct BrickwallDspProcessor {
    pub sample_rate: u32,
    lookahead_samples: usize,
    smooth_samples: usize,
    delay_buf: Vec<StereoFrame>,
    dry_delay_buf: Vec<StereoFrame>,
    env_hist: Vec<f32>,
    current_gr_db: f32,
    hold_remaining_ms: f32,
    boost_det_db: f32,
    current_boost_db: f32,
    tinnitus_notch: AdaptiveTinnitusNotch,

    // Pre-allocated scratch buffers
    max_block: usize,
    clean_copy: Vec<StereoFrame>,
    dry_full: Vec<StereoFrame>,
    boosted_in: Vec<StereoFrame>,
    boost_env: Vec<f32>,
    full_buf: Vec<StereoFrame>,
    full_abs: Vec<f32>,
    env_raw: Vec<f32>,
    fir_in: Vec<f32>,
    cumsum: Vec<f64>,
    gr_smooth: Vec<f32>,
    out_buf: Vec<StereoFrame>,
}

impl BrickwallDspProcessor {
    pub fn new(sample_rate: u32, lookahead_ms: f32) -> Self {
        let sr = sample_rate.max(8000);
        let lookahead_samples = ((sr as f32 * lookahead_ms / 1000.0).round() as usize).max(2);
        let smooth_samples = ((sr as f32 * SMOOTH_ATTACK_MS / 1000.0).round() as usize)
            .clamp(1, lookahead_samples);
        let max_block = 4096usize;
        let full_len = lookahead_samples + max_block;
        let hist_len = smooth_samples - 1;

        Self {
            sample_rate: sr,
            lookahead_samples,
            smooth_samples,
            delay_buf: vec![[0.0, 0.0]; lookahead_samples],
            dry_delay_buf: vec![[0.0, 0.0]; lookahead_samples],
            env_hist: vec![0.0; hist_len],
            current_gr_db: 0.0,
            hold_remaining_ms: 0.0,
            boost_det_db: FLOOR_DB,
            current_boost_db: 0.0,
            tinnitus_notch: AdaptiveTinnitusNotch::new(sr, 129),
            max_block,
            clean_copy: vec![[0.0, 0.0]; max_block],
            dry_full: vec![[0.0, 0.0]; full_len],
            boosted_in: vec![[0.0, 0.0]; max_block],
            boost_env: vec![0.0; max_block],
            full_buf: vec![[0.0, 0.0]; full_len],
            full_abs: vec![0.0; full_len],
            env_raw: vec![0.0; max_block],
            fir_in: vec![0.0; hist_len + max_block],
            cumsum: vec![0.0; hist_len + max_block + 1],
            gr_smooth: vec![0.0; max_block],
            out_buf: vec![[0.0, 0.0]; max_block],
        }
    }

    fn ensure_capacity(&mut self, n: usize) {
        if n <= self.max_block {
            return;
        }
        let max_block = (n * 2).max(self.max_block * 2);
        let full_len = self.lookahead_samples + max_block;
        let hist_len = self.smooth_samples - 1;
        self.max_block = max_block;
        self.clean_copy.resize(max_block, [0.0, 0.0]);
        self.dry_full.resize(full_len, [0.0, 0.0]);
        self.boosted_in.resize(max_block, [0.0, 0.0]);
        self.boost_env.resize(max_block, 0.0);
        self.full_buf.resize(full_len, [0.0, 0.0]);
        self.full_abs.resize(full_len, 0.0);
        self.env_raw.resize(max_block, 0.0);
        self.fir_in.resize(hist_len + max_block, 0.0);
        self.cumsum.resize(hist_len + max_block + 1, 0.0);
        self.gr_smooth.resize(max_block, 0.0);
        self.out_buf.resize(max_block, [0.0, 0.0]);
    }

    pub fn process_block(
        &mut self,
        in_block: &[StereoFrame],
        cfg: &DspParams,
        headset_offset_db: f32,
        compute_telemetry: bool,
    ) -> (&[StereoFrame], BlockMetrics) {
        let n = in_block.len();
        if n == 0 {
            return (&self.out_buf[..0], BlockMetrics { in_db: FLOOR_DB, out_db: FLOOR_DB, ..Default::default() });
        }
        self.ensure_capacity(n);

        let l = self.lookahead_samples;
        let m = self.smooth_samples;

        // STAGE 0 (Built-in): Adaptive FIR Tinnitus Notch
        let (clean_slice, tin_cut_db, tin_freq_hz) = self.tinnitus_notch.process_block(in_block, cfg.enabled);
        self.clean_copy[..n].copy_from_slice(clean_slice);

        // Time-aligned dry buffer
        self.dry_full[..l].copy_from_slice(&self.dry_delay_buf);
        self.dry_full[l..l + n].copy_from_slice(&self.clean_copy[..n]);
        self.dry_delay_buf.copy_from_slice(&self.dry_full[n..n + l]);

        if !cfg.enabled {
            self.current_gr_db = 0.0;
            self.hold_remaining_ms = 0.0;
            self.boost_det_db = FLOOR_DB;
            self.current_boost_db = 0.0;
            self.env_hist.fill(0.0);
            self.delay_buf.copy_from_slice(&self.dry_full[n..n + l]);
            self.out_buf[..n].copy_from_slice(&self.dry_full[..n]);
            let in_db = if compute_telemetry {
                let pk = peak_abs(&self.dry_full[..n]);
                if pk > 1e-6 { (20.0 * pk.log10() + headset_offset_db).max(FLOOR_DB) } else { FLOOR_DB }
            } else {
                FLOOR_DB
            };
            return (
                &self.out_buf[..n],
                BlockMetrics { in_db, out_db: in_db, ..Default::default() },
            );
        }

        let in_peak_lin = peak_abs(&self.clean_copy[..n]);
        let orig_peak_lin = peak_abs(&self.dry_full[..n]);
        let env_hist_max = self.env_hist.iter().copied().fold(0.0f32, f32::max);
        if in_peak_lin < 1e-5
            && orig_peak_lin < 1e-5
            && self.current_gr_db <= 0.0
            && self.hold_remaining_ms <= 0.0
            && self.current_boost_db <= 0.01
            && env_hist_max <= 0.0
        {
            self.boost_det_db = FLOOR_DB;
            self.current_boost_db = 0.0;
            self.delay_buf.fill([0.0, 0.0]);
            self.out_buf[..n].copy_from_slice(&self.dry_full[..n]);
            return (
                &self.out_buf[..n],
                BlockMetrics {
                    in_db: FLOOR_DB,
                    out_db: FLOOR_DB,
                    tinnitus_cut_db: tin_cut_db,
                    tinnitus_freq_hz: tin_freq_hz,
                    ..Default::default()
                },
            );
        }

        let in_db = if compute_telemetry && orig_peak_lin > 1e-6 {
            (20.0 * orig_peak_lin.log10() + headset_offset_db).max(FLOOR_DB)
        } else {
            FLOOR_DB
        };

        let dsp_ceiling_db = (cfg.ceiling_db - headset_offset_db).min(0.0);
        let dsp_ceiling_lin = (dsp_ceiling_db * LN10_OVER_20).exp();
        let boost_enabled = cfg.floor_db > BOOST_OFF_DB + 0.1;
        let dsp_floor_db = (cfg.floor_db - headset_offset_db).min(dsp_ceiling_db - 2.0);
        let dsp_gate_low_db = (NOISE_GATE_LOW_DB - headset_offset_db).min(dsp_floor_db - 4.0);
        let dsp_gate_high_db = (NOISE_GATE_HIGH_DB - headset_offset_db).min(dsp_floor_db - 1.0);
        let gate_span = (dsp_gate_high_db - dsp_gate_low_db).max(1.0);
        let dt_per_sample_ms = 1000.0 / self.sample_rate as f32;

        // STAGE 1: Pre-Lookahead Peak-Envelope Upward Compression
        let has_boost = boost_enabled || self.current_boost_db > 0.01;
        let mut max_boost_block = 0.0f32;
        if has_boost {
            let mut prev_boost = self.current_boost_db;
            let mut pos = 0usize;
            while pos < n {
                let end = (pos + SUB_STEP).min(n);
                let sub_len = end - pos;
                let dt_ms = sub_len as f32 * dt_per_sample_ms;
                let pk_lin = peak_abs(&self.clean_copy[pos..end]);
                let sub_level_db = if pk_lin > 1e-6 { 20.0 * pk_lin.log10() } else { FLOOR_DB };

                let det_tau = if sub_level_db >= self.boost_det_db {
                    BOOST_DET_ATTACK_MS
                } else {
                    BOOST_DET_RELEASE_MS
                };
                let det_alpha = 1.0 - (-dt_ms / det_tau).exp();
                self.boost_det_db += det_alpha * (sub_level_db - self.boost_det_db);

                let mut desired_boost = if !boost_enabled || self.boost_det_db <= dsp_gate_low_db {
                    0.0
                } else {
                    let shortage = dsp_floor_db - self.boost_det_db;
                    if shortage <= 0.0 {
                        0.0
                    } else {
                        let gate_w = if self.boost_det_db < dsp_gate_high_db {
                            let gt = (self.boost_det_db - dsp_gate_low_db) / gate_span;
                            gt * gt * (3.0 - 2.0 * gt)
                        } else {
                            1.0
                        };
                        (shortage * UPWARD_SLOPE * gate_w).min(MAX_BOOST_DB)
                    }
                };

                if self.current_gr_db > 0.0 {
                    let gr_fade = (1.0 - self.current_gr_db / 3.0).max(0.0);
                    desired_boost *= gr_fade;
                }

                let b_tau = if desired_boost >= self.current_boost_db {
                    BOOST_ATTACK_MS
                } else {
                    BOOST_RELEASE_MS
                };
                let b_alpha = 1.0 - (-dt_ms / b_tau).exp();
                self.current_boost_db += b_alpha * (desired_boost - self.current_boost_db);
                if self.current_boost_db < 0.02 && desired_boost <= 0.0 {
                    self.current_boost_db = 0.0;
                }

                let denom = (sub_len.saturating_sub(1)).max(1) as f32;
                let diff = self.current_boost_db - prev_boost;
                for k in 0..sub_len {
                    let t = if sub_len > 1 { k as f32 / denom } else { 1.0 };
                    let b_db = prev_boost + diff * t;
                    self.boost_env[pos + k] = b_db;
                    if b_db > max_boost_block {
                        max_boost_block = b_db;
                    }
                    let g = (b_db * LN10_OVER_20).exp();
                    let s = self.clean_copy[pos + k];
                    self.boosted_in[pos + k] = [s[0] * g, s[1] * g];
                }
                prev_boost = self.current_boost_db;
                pos = end;
            }
            self.full_buf[..l].copy_from_slice(&self.delay_buf);
            self.full_buf[l..l + n].copy_from_slice(&self.boosted_in[..n]);
        } else {
            self.full_buf[..l].copy_from_slice(&self.delay_buf);
            self.full_buf[l..l + n].copy_from_slice(&self.clean_copy[..n]);
        }

        // STAGE 2: Exact Block-Reduced O(N) 5.0 ms Lookahead + 2.5 ms FIR Brickwall
        self.delay_buf.copy_from_slice(&self.full_buf[n..n + l]);
        for i in 0..l + n {
            let s = self.full_buf[i];
            self.full_abs[i] = s[0].abs().max(s[1].abs());
        }

        let slope = if cfg.ratio >= 50.0 {
            1.0
        } else {
            (1.0 - (1.0 / cfg.ratio.max(1.0))).max(0.0)
        };
        let hold_ms = cfg.hold_ms();
        let release_ms = cfg.release_ms();
        let mut prev_gr = self.current_gr_db;
        let mut pos = 0usize;

        while pos < n {
            let end = (pos + SUB_STEP).min(n);
            let sub_len = end - pos;
            let dt_ms = sub_len as f32 * dt_per_sample_ms;

            let mut pk = 0.0f32;
            for &v in &self.full_abs[pos..end + l] {
                if v > pk {
                    pk = v;
                }
            }

            let t_gr = if pk > dsp_ceiling_lin {
                ((20.0 * pk.log10() - dsp_ceiling_db) * slope).min(80.0)
            } else {
                0.0
            };

            if t_gr >= self.current_gr_db {
                self.current_gr_db = t_gr;
                if t_gr > 0.2 {
                    self.hold_remaining_ms = hold_ms;
                }
            } else if self.hold_remaining_ms > 0.0 {
                self.hold_remaining_ms = (self.hold_remaining_ms - dt_ms).max(0.0);
            } else {
                let alpha = 1.0 - (-dt_ms / release_ms).exp();
                self.current_gr_db += alpha * (t_gr - self.current_gr_db);
                if self.current_gr_db < 0.04 && t_gr <= 0.01 {
                    self.current_gr_db = 0.0;
                }
            }

            if self.current_gr_db >= prev_gr {
                self.env_raw[pos..end].fill(self.current_gr_db);
            } else {
                let denom = (sub_len.saturating_sub(1)).max(1) as f32;
                let diff = self.current_gr_db - prev_gr;
                for k in 0..sub_len {
                    let t = if sub_len > 1 { k as f32 / denom } else { 1.0 };
                    self.env_raw[pos + k] = prev_gr + diff * t;
                }
            }
            prev_gr = self.current_gr_db;
            pos = end;
        }

        // 2.5 ms FIR Moving-Average Smoother via O(N) prefix sum
        let hist_len = m - 1;
        if hist_len > 0 {
            self.fir_in[..hist_len].copy_from_slice(&self.env_hist);
            self.fir_in[hist_len..hist_len + n].copy_from_slice(&self.env_raw[..n]);
            self.env_hist.copy_from_slice(&self.fir_in[n..n + hist_len]);
            self.cumsum[0] = 0.0;
            let mut acc = 0.0f64;
            for i in 0..hist_len + n {
                acc += self.fir_in[i] as f64;
                self.cumsum[i + 1] = acc;
            }
            let inv_m = 1.0 / m as f64;
            for i in 0..n {
                self.gr_smooth[i] = ((self.cumsum[i + m] - self.cumsum[i]) * inv_m) as f32;
            }
        } else {
            self.gr_smooth[..n].copy_from_slice(&self.env_raw[..n]);
        }

        // Apply stereo-linked smooth limiting gain + mathematical brickwall safety net
        let brickwall = cfg.ratio >= 50.0;
        let mut max_gr_block = 0.0f32;
        let mut out_peak_lin = 0.0f32;

        for i in 0..n {
            let gr = self.gr_smooth[i];
            if gr > max_gr_block {
                max_gr_block = gr;
            }
            let g = (-gr * LN10_OVER_20).exp();
            let dry = self.full_buf[i];
            let mut l_s = dry[0] * g;
            let mut r_s = dry[1] * g;
            let pk = l_s.abs().max(r_s.abs());
            if brickwall && pk > dsp_ceiling_lin {
                let sc = dsp_ceiling_lin / pk;
                l_s *= sc;
                r_s *= sc;
                if dsp_ceiling_lin > out_peak_lin {
                    out_peak_lin = dsp_ceiling_lin;
                }
            } else if pk > out_peak_lin {
                out_peak_lin = pk;
            }
            self.out_buf[i] = [l_s, r_s];
        }

        if !compute_telemetry {
            return (&self.out_buf[..n], BlockMetrics { in_db: FLOOR_DB, out_db: FLOOR_DB, ..Default::default() });
        }

        let out_db = if out_peak_lin > 1e-6 {
            (20.0 * out_peak_lin.log10() + headset_offset_db).max(FLOOR_DB)
        } else {
            FLOOR_DB
        };
        (
            &self.out_buf[..n],
            BlockMetrics {
                in_db,
                out_db,
                gr_db: max_gr_block,
                boost_db: max_boost_block,
                tinnitus_cut_db: tin_cut_db,
                tinnitus_freq_hz: tin_freq_hz,
            },
        )
    }
}

#[inline]
fn peak_abs(frames: &[StereoFrame]) -> f32 {
    let mut pk = 0.0f32;
    for s in frames {
        let a = s[0].abs().max(s[1].abs());
        if a > pk {
            pk = a;
        }
    }
    pk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_15ms_bidirectional_drift_zero_dropouts() {
        for drift in [0.0025f64, -0.0025f64] {
            let mut rb = AudioRingBuffer::new(48000, 220.0, 15.0);
            assert_eq!(rb.target_samples(), 720);
            let blk = vec![[0.25f32, -0.25f32]; 480];
            let mut out = vec![[0.0f32, 0.0f32]; 480];
            let mut acc = 0.0f64;
            for _ in 0..3000 {
                rb.write(&blk);
                acc += 1.0 + drift;
                while acc >= 1.0 {
                    rb.read_into(&mut out);
                    acc -= 1.0;
                }
            }
            assert_eq!(rb.underflows, 0, "drift {drift} had underflows");
            assert_eq!(rb.overflows, 0, "drift {drift} had overflows");
        }
    }

    #[test]
    fn test_brickwall_zero_overshoot_and_upward_boost() {
        let mut dsp = BrickwallDspProcessor::new(48000, LOOKAHEAD_MS);
        let cfg = DspParams {
            enabled: true,
            ceiling_db: -18.0,
            floor_db: -34.0,
            recovery_ms: 300.0,
            ratio: 100.0,
        };
        let ceil_lin = 10.0f32.powf(-18.0 / 20.0);

        // 1. Quiet -50 dB tone should be boosted cleanly
        let quiet_amp = 10.0f32.powf(-50.0 / 20.0);
        let mut quiet = vec![[0.0f32; 2]; 480];
        for i in 0..480 {
            let v = quiet_amp * (2.0 * PI * 440.0 * i as f32 / 48000.0).sin();
            quiet[i] = [v, v];
        }
        let mut last_boost = 0.0f32;
        for _ in 0..10 {
            let (_, m) = dsp.process_block(&quiet, &cfg, 0.0, true);
            last_boost = m.boost_db;
        }
        assert!(last_boost > 8.0, "expected strong upward boost on -50 dB signal, got {last_boost}");

        // 2. Sudden 0 dBFS gunshot blast right after boost -> 0.000 dB overshoot!
        let blast = vec![[0.98f32, -0.98f32]; 480];
        for _ in 0..4 {
            let (out, _) = dsp.process_block(&blast, &cfg, 0.0, true);
            let pk = peak_abs(out);
            assert!(pk <= ceil_lin + 1e-5, "overshoot detected: pk={pk} > ceil={ceil_lin}");
        }
    }

    #[test]
    fn test_tinnitus_notch_suppresses_10khz_preserves_500hz() {
        let mut notch = AdaptiveTinnitusNotch::new(48000, 129);
        let mut blk = vec![[0.0f32; 2]; 480];
        let mut phase = 0usize;
        let mut out_rms = 0.0f32;
        let mut in_rms = 0.0f32;
        for step in 0..35 {
            for i in 0..480 {
                let t = (phase + i) as f32 / 48000.0;
                let s = 0.4 * (2.0 * PI * 10300.0 * t).sin();
                blk[i] = [s, s];
            }
            phase += 480;
            let (out, _, _) = notch.process_block(&blk, true);
            if step == 34 {
                in_rms = (blk.iter().map(|s| s[0] * s[0]).sum::<f32>() / 480.0).sqrt();
                out_rms = (out.iter().map(|s| s[0] * s[0]).sum::<f32>() / 480.0).sqrt();
            }
        }
        let atten_db = 20.0 * (in_rms / out_rms.max(1e-9)).log10();
        assert!(atten_db > 32.0, "expected >32 dB notch attenuation on 10.3 kHz ring, got {atten_db:.1} dB");
        assert!(
            notch.fft_scratch.len() >= notch.fft.get_inplace_scratch_len(),
            "FFT scratch buffer must be pre-allocated for zero-alloc audio callbacks"
        );
    }

    #[test]
    fn test_lockfree_spsc_pipe_two_thread_concurrent() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (mut tx, mut rx) = create_lockfree_audio_pipe(48000, 220.0, 15.0);
        let written = std::sync::Arc::new(AtomicUsize::new(0));
        let consumed = std::sync::Arc::new(AtomicUsize::new(0));
        let w_clone = std::sync::Arc::clone(&written);
        let c_clone = std::sync::Arc::clone(&consumed);

        let producer = std::thread::spawn(move || {
            let blk = vec![[0.25f32, -0.25f32]; 480];
            for i in 0usize..800 {
                // Keep producer within 3 blocks ahead of consumer (simulating real-time WASAPI cadence)
                while i.saturating_sub(c_clone.load(Ordering::Acquire)) > 3 {
                    std::thread::yield_now();
                }
                tx.write(&blk);
                w_clone.store(i + 1, Ordering::Release);
            }
            tx.overflows
        });

        let mut out = vec![[0.0f32, 0.0f32]; 480];
        let mut non_zero = 0usize;
        for i in 0usize..798 {
            while written.load(Ordering::Acquire) < i + 2 {
                std::thread::yield_now();
            }
            rx.read_into(&mut out);
            consumed.store(i + 1, Ordering::Release);
            if out[240][0].abs() > 0.1 {
                non_zero += 1;
            }
        }
        let tx_of = producer.join().unwrap();
        assert_eq!(tx_of, 0, "producer should have 0 overflows");
        assert_eq!(rx.underflows(), 0, "consumer should have 0 underflows");
        assert!(non_zero > 750, "consumer should receive >750 active blocks cleanly, got {non_zero}");
    }
}
