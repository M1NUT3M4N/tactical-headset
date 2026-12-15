//! Flat architectural dark UI for Tactical Headset v0.2.6 (Zero-GPU Lock-Free Pure Rust).
//!
//! Design rules preserved 100%:
//! - Embedded Pretendard typography (zero external font files)
//! - Unified 2px corner radius across every control, graph frame, and dB tag
//! - Crisp procedural vector icons (zero emojis, zero status dots, zero middle dots, zero em-dashes)
//! - Zero nested card boxes, zero pills, hairline dividers only
//! - Zero OpenGL / Direct3D / Vulkan context (zero AMD/NVIDIA 3D hook interference with games)

use crate::config::{
    config_path, load_settings, save_settings, LimiterSettings, SoundPreset, APP_VERSION,
};
use crate::dsp::{BOOST_OFF_DB, NOISE_GATE_LOW_DB};
use crate::engine::{LimiterEngine, TelemetrySnapshot};
use egui::{
    Align, Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Layout, Pos2, Rect,
    Response, RichText, Rounding, Sense, Shadow, Shape, Stroke, TextureHandle, TextureOptions, Ui,
    Vec2,
};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const BG_MAIN: Color32 = Color32::from_rgb(0x11, 0x14, 0x12);

const FONT_REGULAR: &[u8] = include_bytes!("../assets/fonts/Pretendard-Regular.ttf");
const FONT_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Pretendard-SemiBold.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../assets/fonts/Pretendard-Bold.ttf");
const ICON_PNG: &[u8] = include_bytes!("../assets/tactical_headset.png");

const BG_PANEL: Color32 = Color32::from_rgb(0x0d, 0x10, 0x0e);
const BG_BTN: Color32 = Color32::from_rgb(0x1a, 0x20, 0x1b);
const BG_BTN_HOVER: Color32 = Color32::from_rgb(0x23, 0x2b, 0x24);
const BORDER_SUBTLE: Color32 = Color32::from_rgb(0x23, 0x2a, 0x24);
const BORDER_CTRL: Color32 = Color32::from_rgb(0x2e, 0x37, 0x2f);
const BORDER_HOVER: Color32 = Color32::from_rgb(0x4c, 0x5a, 0x4d);
const TEXT_PRIMARY: Color32 = Color32::from_rgb(0xe8, 0xec, 0xe4);
const TEXT_BODY: Color32 = Color32::from_rgb(0xcf, 0xd5, 0xcb);
const TEXT_MUTED: Color32 = Color32::from_rgb(0x8a, 0x94, 0x87);
const ACCENT_AMBER: Color32 = Color32::from_rgb(0xd8, 0xb2, 0x72);
const ACCENT_AMBER_DIM: Color32 = Color32::from_rgb(0xb5, 0x92, 0x5b);
const ACCENT_CYAN: Color32 = Color32::from_rgb(0x5a, 0xb8, 0xc9);
const ACCENT_GREEN: Color32 = Color32::from_rgb(0x7e, 0xcc, 0x6e);
const ACCENT_RED: Color32 = Color32::from_rgb(0xeb, 0x68, 0x53);

const HISTORY_LEN: usize = 75;
const MIN_DISPLAY_DB: f32 = -62.0;
const MAX_DISPLAY_DB: f32 = 0.0;
const MIN_GAP_DB: f32 = 2.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DragTarget {
    Ceiling,
    Floor,
}

pub fn decode_embedded_icon_rgba() -> (Vec<u8>, u32, u32) {
    let decoder = png::Decoder::new(ICON_PNG);
    let mut reader = decoder.read_info().expect("valid embedded icon png");
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).expect("decode icon frame");
    let mut rgba = Vec::with_capacity((info.width * info.height * 4) as usize);
    match info.color_type {
        png::ColorType::Rgba => rgba.extend_from_slice(&buf[..info.buffer_size()]),
        png::ColorType::Rgb => {
            for px in buf[..info.buffer_size()].chunks_exact(3) {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        _ => rgba.resize((info.width * info.height * 4) as usize, 255),
    }
    (rgba, info.width, info.height)
}

pub fn configure_fonts_and_style(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "pretendard_reg".into(),
        FontData::from_static(FONT_REGULAR),
    );
    fonts.font_data.insert(
        "pretendard_semi".into(),
        FontData::from_static(FONT_SEMIBOLD),
    );
    fonts.font_data.insert(
        "pretendard_bold".into(),
        FontData::from_static(FONT_BOLD),
    );

    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "pretendard_reg".into());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .insert(0, "pretendard_semi".into());
    fonts
        .families
        .insert(FontFamily::Name("semibold".into()), vec!["pretendard_semi".into(), "pretendard_reg".into()]);
    fonts
        .families
        .insert(FontFamily::Name("bold".into()), vec!["pretendard_bold".into(), "pretendard_reg".into()]);
    ctx.set_fonts(fonts);

    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = BG_MAIN;
    style.visuals.window_fill = Color32::from_rgb(0x16, 0x1b, 0x17);
    style.visuals.extreme_bg_color = BG_PANEL;
    style.visuals.faint_bg_color = Color32::from_rgb(0x16, 0x1b, 0x17);
    style.visuals.override_text_color = Some(TEXT_BODY);
    style.visuals.window_rounding = Rounding::same(2.0);
    style.visuals.menu_rounding = Rounding::same(2.0);
    style.visuals.window_shadow = Shadow::NONE;
    style.visuals.popup_shadow = Shadow::NONE;
    style.visuals.window_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x35, 0x3f, 0x36));
    style.animation_time = 0.0;
    style.visuals.selection.bg_fill = Color32::from_rgb(0x2a, 0x25, 0x1c);
    style.visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT_AMBER_DIM);
    style.visuals.widgets.noninteractive.bg_fill = BG_MAIN;
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_BODY);
    style.visuals.widgets.noninteractive.rounding = Rounding::same(2.0);
    style.visuals.widgets.inactive.bg_fill = BG_BTN;
    style.visuals.widgets.inactive.weak_bg_fill = BG_BTN;
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_CTRL);
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_BODY);
    style.visuals.widgets.inactive.rounding = Rounding::same(2.0);
    style.visuals.widgets.hovered.bg_fill = BG_BTN_HOVER;
    style.visuals.widgets.hovered.weak_bg_fill = BG_BTN_HOVER;
    style.visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_HOVER);
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    style.visuals.widgets.hovered.rounding = Rounding::same(2.0);
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(0x14, 0x19, 0x15);
    style.visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_AMBER_DIM);
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    style.visuals.widgets.active.rounding = Rounding::same(2.0);
    style.spacing.item_spacing = Vec2::new(8.0, 6.0);
    style.spacing.tooltip_width = 460.0;
    ctx.set_style(style);
}

pub struct TacticalHeadsetApp {
    cfg_path: PathBuf,
    settings: LimiterSettings,
    engine: LimiterEngine,
    icon_tex: Option<TextureHandle>,
    history: VecDeque<(f32, f32, f32)>,
    drag_target: Option<DragTarget>,
    hover_target: Option<DragTarget>,
    ceil_tag_rect: Rect,
    floor_tag_rect: Rect,

    output_devices: Vec<String>,
    last_device_refresh: Instant,
    combo_was_open: bool,

    buffer_slider_ms: i32,
    applied_buffer_ms: i32,
    scan_in_progress: bool,
    scan_started_at: Option<Instant>,
    scan_rec_ms: Option<i32>,
    scan_jitter_ms: f32,

    last_telemetry_at: Instant,
    telemetry: TelemetrySnapshot,
    dirty_since: Option<Instant>,
    show_preset_save_popup: bool,
    preset_name_input: String,
    preset_input_needs_focus: bool,

    // Preview / screenshot verification mode (used only when --capture-preview is passed)
    preview_mode: bool,
}

impl TacticalHeadsetApp {
    pub fn new(
        ctx: &egui::Context,
        preview_mode: bool,
        preview_graph_off: bool,
        preview_preset_popup: bool,
    ) -> Self {
        configure_fonts_and_style(ctx);

        let (rgba, w, h) = decode_embedded_icon_rgba();
        let color_img = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        let icon_tex = Some(ctx.load_texture(
            "headset_icon",
            color_img,
            TextureOptions::LINEAR,
        ));

        let cfg_path = config_path();
        let mut settings = if preview_mode {
            LimiterSettings {
                enabled: true,
                ceiling_db: -20.0,
                floor_db: -34.0,
                recovery_ms: 50.0,
                ratio: 100.0,
                buffer_ms: 15,
                output_device: String::new(),
                graph_enabled: !preview_graph_off,
                presets: vec![
                    SoundPreset {
                        name: "배그".into(),
                        ceiling_db: -20.0,
                        floor_db: -34.0,
                        recovery_ms: 50.0,
                        ratio: 100.0,
                    },
                    SoundPreset {
                        name: "영화".into(),
                        ceiling_db: -14.0,
                        floor_db: -60.0,
                        recovery_ms: 120.0,
                        ratio: 12.0,
                    },
                ],
                active_preset: "배그".into(),
                ..Default::default()
            }
        } else {
            load_settings(&cfg_path)
        };
        settings = settings.clamped();

        let mut engine = LimiterEngine::new(settings.clone());
        let output_devices = if preview_mode {
            vec![
                "스피커 (Realtek USB Audio)".into(),
                "헤드폰 (USB Audio Device)".into(),
            ]
        } else {
            engine.start();
            engine.cached_output_devices()
        };

        let mut history = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            history.push_back((MIN_DISPLAY_DB, MIN_DISPLAY_DB, 0.0));
        }

        let mut telemetry = TelemetrySnapshot::default();
        let scan_rec_ms = None;
        if preview_mode {
            if !preview_graph_off {
                history.clear();
                for i in 0..HISTORY_LEN {
                    let sample = if i < 14 {
                        (-62.0, -62.0, 0.0)
                    } else if i < 42 {
                        let raw = -52.0 + if i % 5 < 2 { 4.0 } else { -2.0 };
                        let out = -36.5 + if i % 5 < 2 { 1.2 } else { -0.6 };
                        (raw, out, 0.0)
                    } else if i < 55 {
                        let pk = -4.0 + if i % 3 == 0 { 2.0 } else { -1.5 };
                        (pk, -20.0, pk - (-20.0))
                    } else {
                        let raw = -48.0 + if i % 4 < 2 { 3.0 } else { -1.5 };
                        let out = -35.5 + if i % 4 < 2 { 0.8 } else { -0.4 };
                        (raw, out, 0.0)
                    };
                    history.push_back(sample);
                }
            }
            telemetry.device_name = "스피커(Razer BlackShark V2 Pro)".into();
            telemetry.limiter_active = true;
            telemetry.dsp_ready = true;
            telemetry.standby_reason.clear();
            telemetry.is_boosting = !preview_graph_off;
            telemetry.boost_db = 8.4;
        }

        let applied_buffer_ms = settings.buffer_ms;
        let init_preset_input = if preview_mode && preview_preset_popup {
            settings.active_preset.clone()
        } else {
            String::new()
        };

        Self {
            cfg_path,
            settings,
            engine,
            icon_tex,
            history,
            drag_target: None,
            hover_target: None,
            ceil_tag_rect: Rect::NOTHING,
            floor_tag_rect: Rect::NOTHING,
            output_devices,
            last_device_refresh: Instant::now(),
            combo_was_open: false,
            buffer_slider_ms: applied_buffer_ms,
            applied_buffer_ms,
            scan_in_progress: false,
            scan_started_at: None,
            scan_rec_ms,
            scan_jitter_ms: 1.2,
            last_telemetry_at: Instant::now() - Duration::from_secs(1),
            telemetry,
            dirty_since: None,
            show_preset_save_popup: preview_mode && preview_preset_popup,
            preset_name_input: init_preset_input,
            preset_input_needs_focus: false,
            preview_mode,
        }
    }

    pub fn next_repaint_delay(&self, minimized: bool) -> Option<Duration> {
        if self.preview_mode {
            return None;
        }
        if self.dirty_since.is_some() {
            return Some(Duration::from_millis(200));
        }
        if self.scan_in_progress {
            return Some(Duration::from_millis(120));
        }
        if minimized {
            // TRUE ZERO GPU / ZERO CPU / ZERO DWM WAKEUP while minimized!
            return None;
        }
        if self.settings.graph_enabled {
            Some(Duration::from_millis(66))
        } else if !self.telemetry.dsp_ready {
            // Poll once/sec only until initial DSP device name resolves, then sleep completely!
            Some(Duration::from_millis(600))
        } else {
            // TRUE ZERO REPAINT when graph is OFF and DSP is healthy!
            None
        }
    }

    pub fn set_window_size(&mut self, logical_w: f32, logical_h: f32) {
        if self.preview_mode {
            return;
        }
        let w = logical_w.clamp(crate::config::MIN_WIN_WIDTH, 3840.0);
        let h = logical_h.clamp(crate::config::MIN_WIN_HEIGHT, 2160.0);
        if (w - self.settings.window_width).abs() >= 1.0
            || (h - self.settings.window_height).abs() >= 1.0
        {
            self.settings.window_width = w;
            self.settings.window_height = h;
            self.dirty_since = Some(Instant::now());
        }
    }

    pub fn tick_background(&mut self) {
        self.flush_save_if_due(false);
        if self.scan_in_progress {
            self.poll_engine();
        }
    }

    pub fn render(&mut self, ctx: &egui::Context) {
        self.poll_engine();
        self.flush_save_if_due(false);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG_MAIN).inner_margin(egui::Margin::symmetric(18.0, 14.0)))
            .show(ctx, |ui| {
                self.draw_header(ui);
                ui.add_space(8.0);
                draw_divider(ui);
                ui.add_space(10.0);

                if self.telemetry.vbcable_missing {
                    self.draw_vbcable_banner(ui);
                    ui.add_space(10.0);
                }

                self.draw_oscilloscope(ui);

                ui.add_space(10.0);
                draw_divider(ui);
                ui.add_space(8.0);

                self.draw_output_row(ui);

                ui.add_space(8.0);
                draw_divider(ui);
                ui.add_space(8.0);

                self.draw_tuning_section(ui);
            });
    }

    pub fn shutdown(&mut self) {
        if !self.preview_mode {
            save_settings(&self.settings, &self.cfg_path);
            self.dirty_since = None;
        }
        self.engine.stop();
    }

    fn mark_dirty(&mut self) {
        self.settings = self.settings.clone().clamped();
        if !self.preview_mode {
            self.engine.update_settings(self.settings.clone());
            self.dirty_since = Some(Instant::now());
        }
    }

    fn flush_save_if_due(&mut self, force: bool) {
        if self.preview_mode {
            return;
        }
        if let Some(t) = self.dirty_since {
            if force || t.elapsed() >= Duration::from_millis(350) {
                save_settings(&self.settings, &self.cfg_path);
                self.dirty_since = None;
            }
        }
    }

    fn poll_engine(&mut self) {
        if self.preview_mode {
            return;
        }
        if self.scan_in_progress {
            if let Some(started) = self.scan_started_at {
                if started.elapsed() >= Duration::from_millis(2500) {
                    self.scan_in_progress = false;
                    self.scan_started_at = None;
                    let (rec, jit) = self.engine.finish_buffer_scan();
                    self.scan_rec_ms = Some(rec);
                    self.scan_jitter_ms = jit;
                    self.buffer_slider_ms = rec;
                }
            }
        }

        let interval = if self.settings.graph_enabled {
            Duration::from_millis(66)
        } else {
            Duration::from_millis(450)
        };
        if self.last_telemetry_at.elapsed() >= interval {
            self.last_telemetry_at = Instant::now();
            self.telemetry = self.engine.get_telemetry();
            if self.settings.graph_enabled {
                if self.history.len() >= HISTORY_LEN {
                    self.history.pop_front();
                }
                self.history.push_back((
                    self.telemetry.input_db,
                    self.telemetry.output_db,
                    self.telemetry.gain_reduction_db,
                ));
            }
        }
    }

    fn draw_header(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;

            if let Some(ref tex) = self.icon_tex {
                ui.add(egui::Image::new(tex).fit_to_exact_size(Vec2::splat(34.0)));
            }

            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 7.0;
                    ui.label(
                        RichText::new("TACTICAL HEADSET")
                            .font(FontId::new(15.5, FontFamily::Name("bold".into())))
                            .color(TEXT_PRIMARY),
                    );
                    ui.label(
                        RichText::new(APP_VERSION)
                            .font(FontId::new(11.0, FontFamily::Proportional))
                            .color(TEXT_MUTED),
                    );
                });
                ui.label(
                    RichText::new("Active Hearing Defender")
                        .font(FontId::new(11.0, FontFamily::Proportional))
                        .color(Color32::from_rgb(0x79, 0x84, 0x76)),
                );
            });

            // Compute exact remaining horizontal space so right-side controls NEVER collide with title
            let avail_right = ui.available_width();
            let combo_w = (avail_right - 112.0).clamp(84.0, 260.0);

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // Power toggle button
                let pwr_active = self.settings.enabled;
                let (pwr_bg, pwr_border, pwr_ico) = if pwr_active {
                    (
                        Color32::from_rgb(0x1e, 0x38, 0x22),
                        Color32::from_rgb(0x48, 0x85, 0x42),
                        Color32::from_rgb(0x9b, 0xe3, 0x90),
                    )
                } else {
                    (
                        Color32::from_rgb(0x31, 0x1c, 0x19),
                        Color32::from_rgb(0x9e, 0x47, 0x3a),
                        Color32::from_rgb(0xf2, 0xa9, 0x9d),
                    )
                };
                let pwr_resp = draw_icon_button(ui, Vec2::new(30.0, 28.0), pwr_bg, pwr_border, |p, r| {
                    paint_power_icon(p, r, pwr_ico);
                })
                .on_hover_text(if pwr_active {
                    "보호 켜짐 (클릭하여 바이패스)"
                } else {
                    "바이패스 (클릭하여 보호 켜기)"
                });
                if pwr_resp.clicked() {
                    self.settings.enabled = !self.settings.enabled;
                    self.mark_dirty();
                }

                // Graph ON/OFF button
                let graph_on = self.settings.graph_enabled;
                let (g_bg, g_border, g_ico) = if graph_on {
                    (Color32::from_rgb(0x29, 0x24, 0x1a), ACCENT_AMBER_DIM, ACCENT_AMBER)
                } else {
                    (BG_BTN, BORDER_CTRL, Color32::from_rgb(0x85, 0x90, 0x82))
                };
                let g_resp = draw_icon_button(ui, Vec2::new(28.0, 28.0), g_bg, g_border, |p, r| {
                    paint_wave_icon(p, r, g_ico, graph_on);
                })
                .on_hover_text(if graph_on {
                    "실시간 그래프 끄기 (게임 성능 최적화)"
                } else {
                    "실시간 그래프 켜기"
                });
                if g_resp.clicked() {
                    self.settings.graph_enabled = !self.settings.graph_enabled;
                    if !self.settings.graph_enabled {
                        for item in &mut self.history {
                            *item = (MIN_DISPLAY_DB, MIN_DISPLAY_DB, 0.0);
                        }
                    }
                    self.engine.set_graph_active(self.settings.graph_enabled);
                    self.mark_dirty();
                }

                ui.add_space(4.0);

                // Output Device ComboBox (strictly bounded to combo_w with pixel-accurate ellipsis)
                let auto_label = if !self.telemetry.device_name.is_empty() && self.telemetry.device_name != "감지 중" {
                    format!("자동 ({})", self.telemetry.device_name)
                } else {
                    "자동 (기본 장치)".to_string()
                };
                let selected_label = if self.settings.output_device.is_empty() {
                    auto_label.clone()
                } else {
                    self.settings.output_device.clone()
                };
                let combo_font = FontId::new(11.5, FontFamily::Proportional);
                let display_label = elide_text_to_width(ui, &selected_label, combo_font.clone(), (combo_w - 30.0).max(40.0));

                let mut chosen_override: Option<String> = None;
                ui.allocate_ui_with_layout(
                    Vec2::new(combo_w, 28.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(combo_w);
                        ui.set_max_width(combo_w);

                        // Exact ComboBox popup ID + async background device refresh (zero UI-thread COM stall)
                        let popup_id = ui.make_persistent_id("output_device_combo").with("popup");
                        let is_open_now = ui.memory(|m| m.is_popup_open(popup_id));
                        if is_open_now && !self.combo_was_open && !self.preview_mode {
                            if self.last_device_refresh.elapsed() >= Duration::from_millis(400) {
                                self.engine.request_output_devices_refresh();
                                self.last_device_refresh = Instant::now();
                            }
                        }
                        self.combo_was_open = is_open_now;
                        if !self.preview_mode && (is_open_now || self.output_devices.is_empty()) {
                            let cached = self.engine.cached_output_devices();
                            if !cached.is_empty() {
                                self.output_devices = cached;
                            }
                        }

                        let combo_resp = egui::ComboBox::from_id_salt("output_device_combo")
                            .width(combo_w)
                            .truncate()
                            .selected_text(
                                RichText::new(&display_label)
                                    .font(combo_font)
                                    .color(TEXT_BODY),
                            )
                            .show_ui(ui, |ui| {
                                ui.set_min_width(250.0);
                                if ui
                                    .selectable_label(self.settings.output_device.is_empty(), &auto_label)
                                    .clicked()
                                {
                                    chosen_override = Some(String::new());
                                }
                                for dev in &self.output_devices {
                                    let sel = !self.settings.output_device.is_empty()
                                        && self.settings.output_device.eq_ignore_ascii_case(dev);
                                    if ui.selectable_label(sel, dev).clicked() {
                                        chosen_override = Some(dev.clone());
                                    }
                                }
                            });
                        combo_resp.response.on_hover_text(format!(
                            "현재 출력: {selected_label}\n소리가 안 들리면 목록에서 실제 헤드셋/스피커를 직접 선택하세요."
                        ));
                    },
                );

                if let Some(new_dev) = chosen_override {
                    if new_dev != self.settings.output_device {
                        self.settings.output_device = new_dev.clone();
                        self.engine.apply_output_device(new_dev);
                        self.dirty_since = Some(Instant::now());
                    }
                }

                // Headset icon beside combo
                let (h_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                paint_headset_icon(ui.painter(), h_rect, Color32::from_rgb(0x9f, 0xa8, 0x9c));
            });
        });
    }

    fn draw_vbcable_banner(&mut self, ui: &mut Ui) {
        if !self.telemetry.vbcable_missing {
            return;
        }
        egui::Frame::none()
            .fill(Color32::from_rgb(0x23, 0x1d, 0x15))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0x6e, 0x57, 0x35)))
            .rounding(Rounding::same(2.0))
            .inner_margin(egui::Margin::symmetric(10.0, 7.0))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let (a_rect, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
                    paint_alert_icon(ui.painter(), a_rect, ACCENT_AMBER);
                    ui.label(
                        RichText::new("브릭월 DSP 구동을 위해 공식 무료 드라이버(VB-CABLE) 1회 설치가 필요합니다.")
                            .color(Color32::from_rgb(0xf0, 0xdf, 0xb8))
                            .size(12.0),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("설치 후 다시 감지").size(11.0))
                                    .rounding(Rounding::same(2.0)),
                            )
                            .clicked()
                        {
                            self.engine.retry_device_setup();
                        }
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("VB-CABLE 공식 다운로드")
                                        .size(11.5)
                                        .color(Color32::from_rgb(0xf4, 0xe6, 0xc8)),
                                )
                                .fill(Color32::from_rgb(0x30, 0x26, 0x18))
                                .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0x9e, 0x7f, 0x4e)))
                                .rounding(Rounding::same(2.0)),
                            )
                            .clicked()
                        {
                            open_shell_target("https://vb-audio.com/Cable/");
                        }
                    });
                });
            });
    }

    fn draw_oscilloscope(&mut self, ui: &mut Ui) {
        let avail_w = ui.available_width();
        let graph_h = (ui.available_height() - 206.0).max(128.0);
        let (outer_rect, resp) =
            ui.allocate_exact_size(Vec2::new(avail_w, graph_h), Sense::click_and_drag());
        let painter = ui.painter_at(outer_rect);

        // Outer frame
        painter.rect(
            outer_rect,
            Rounding::same(2.0),
            BG_PANEL,
            Stroke::new(1.0_f32, Color32::from_rgb(0x24, 0x2c, 0x25)),
        );

        let plot = Rect::from_min_max(
            Pos2::new(outer_rect.left() + 40.0, outer_rect.top() + 14.0),
            Pos2::new(outer_rect.right() - 12.0, outer_rect.bottom() - 14.0),
        );

        let db_to_y = |db: f32| -> f32 {
            let clamped = db.clamp(MIN_DISPLAY_DB, MAX_DISPLAY_DB);
            let norm = (clamped - MIN_DISPLAY_DB) / (MAX_DISPLAY_DB - MIN_DISPLAY_DB);
            plot.bottom() - norm * plot.height()
        };
        let y_to_db = |y: f32| -> f32 {
            let norm = (plot.bottom() - y) / plot.height().max(1.0);
            let raw = MIN_DISPLAY_DB + norm * (MAX_DISPLAY_DB - MIN_DISPLAY_DB);
            (raw * 2.0).round() * 0.5
        };

        // Handle pointer drag & wheel interaction
        if let Some(pos) = resp.interact_pointer_pos() {
            if resp.drag_started() || resp.clicked() {
                let target = if self.floor_tag_rect.contains(pos) {
                    DragTarget::Floor
                } else if self.ceil_tag_rect.contains(pos) {
                    DragTarget::Ceiling
                } else {
                    let dc = (pos.y - db_to_y(self.settings.ceiling_db)).abs();
                    let df = (pos.y - db_to_y(self.settings.floor_db)).abs();
                    if df < dc {
                        DragTarget::Floor
                    } else {
                        DragTarget::Ceiling
                    }
                };
                self.drag_target = Some(target);
            }
            if let Some(target) = self.drag_target {
                let db = y_to_db(pos.y);
                match target {
                    DragTarget::Ceiling => {
                        let new_c = db.clamp(-50.0, 0.0);
                        if (new_c - self.settings.ceiling_db).abs() >= 0.49 {
                            self.settings.ceiling_db = new_c;
                            if self.settings.floor_db > new_c - MIN_GAP_DB {
                                self.settings.floor_db = (new_c - MIN_GAP_DB).max(BOOST_OFF_DB);
                            }
                            self.mark_dirty();
                        }
                    }
                    DragTarget::Floor => {
                        let max_f = (self.settings.ceiling_db - MIN_GAP_DB).max(BOOST_OFF_DB);
                        let new_f = db.clamp(BOOST_OFF_DB, max_f);
                        if (new_f - self.settings.floor_db).abs() >= 0.49 {
                            self.settings.floor_db = new_f;
                            self.mark_dirty();
                        }
                    }
                }
            }
        }
        if resp.drag_stopped() {
            self.drag_target = None;
        }

        // Hover detection (drag-only threshold editing)
        if let Some(hpos) = resp.hover_pos() {
            let hit = if self.floor_tag_rect.contains(hpos) {
                Some(DragTarget::Floor)
            } else if self.ceil_tag_rect.contains(hpos) {
                Some(DragTarget::Ceiling)
            } else if hpos.x >= plot.left() && hpos.x <= plot.right() {
                let dc = (hpos.y - db_to_y(self.settings.ceiling_db)).abs();
                let df = (hpos.y - db_to_y(self.settings.floor_db)).abs();
                if dc <= 10.0 || df <= 10.0 {
                    Some(if df < dc { DragTarget::Floor } else { DragTarget::Ceiling })
                } else {
                    None
                }
            } else {
                None
            };
            self.hover_target = hit;
            if hit.is_some() || self.drag_target.is_some() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
            }
        } else {
            self.hover_target = None;
        }

        // 1. Horizontal dB grid lines + scale labels
        let grid_col = Color32::from_rgb(0x1b, 0x21, 0x1c);
        let scale_col = Color32::from_rgb(0x6b, 0x76, 0x69);
        let scale_font = FontId::new(10.0, FontFamily::Monospace);
        for db in [0, -10, -20, -30, -40, -50, -60] {
            let y = db_to_y(db as f32);
            painter.line_segment(
                [Pos2::new(plot.left(), y), Pos2::new(plot.right(), y)],
                Stroke::new(1.0_f32, grid_col),
            );
            painter.text(
                Pos2::new(plot.left() - 7.0, y),
                Align2::RIGHT_CENTER,
                format!("{db}"),
                scale_font.clone(),
                scale_col,
            );
        }

        let lim_active = self.settings.enabled && (self.telemetry.dsp_ready || self.preview_mode);
        let ceil_y = db_to_y(self.settings.ceiling_db);
        let floor_y = db_to_y(self.settings.floor_db);
        let boost_on = self.settings.floor_db > BOOST_OFF_DB + 0.1;

        // 2. Subtle zone tints
        if lim_active && ceil_y > plot.top() {
            painter.rect_filled(
                Rect::from_min_max(plot.min, Pos2::new(plot.right(), ceil_y)),
                0.0,
                Color32::from_rgba_unmultiplied(216, 178, 114, 14),
            );
        }
        if lim_active && boost_on {
            let gate_y = db_to_y(NOISE_GATE_LOW_DB);
            if gate_y > floor_y {
                painter.rect_filled(
                    Rect::from_min_max(Pos2::new(plot.left(), floor_y), Pos2::new(plot.right(), gate_y)),
                    0.0,
                    Color32::from_rgba_unmultiplied(90, 184, 201, 12),
                );
            }
        }

        // 3. Waveforms (filled bands + crisp polylines)
        if self.settings.graph_enabled && self.history.len() >= 2 {
            let dx = plot.width() / (HISTORY_LEN - 1) as f32;
            let mut pts_out = Vec::with_capacity(HISTORY_LEN);
            let mut pts_cut = Vec::with_capacity(HISTORY_LEN);
            let mut pts_boost = Vec::with_capacity(HISTORY_LEN);
            let mut has_cut = false;
            let mut has_boost = false;

            for (i, &(in_db, out_db, _)) in self.history.iter().enumerate() {
                let x = plot.left() + i as f32 * dx;
                let y_in = db_to_y(in_db);
                let y_out = db_to_y(out_db);
                pts_out.push(Pos2::new(x, y_out));
                if y_in < y_out - 0.5 {
                    has_cut = true;
                    pts_cut.push(Pos2::new(x, y_in));
                    pts_boost.push(Pos2::new(x, y_out));
                } else if y_in > y_out + 0.5 {
                    has_boost = true;
                    pts_cut.push(Pos2::new(x, y_out));
                    pts_boost.push(Pos2::new(x, y_in));
                } else {
                    pts_cut.push(Pos2::new(x, y_out));
                    pts_boost.push(Pos2::new(x, y_out));
                }
            }

            // Output fill (quad strips — zero non-convex polygon artifacts in OpenGL!)
            let out_fill = Color32::from_rgba_unmultiplied(126, 204, 110, 18);
            let boost_fill = Color32::from_rgba_unmultiplied(90, 184, 201, 32);
            let cut_fill = Color32::from_rgba_unmultiplied(226, 109, 90, 42);
            for i in 0..pts_out.len() - 1 {
                let a = pts_out[i];
                let b = pts_out[i + 1];
                painter.add(Shape::convex_polygon(
                    vec![
                        Pos2::new(a.x, plot.bottom()),
                        a,
                        b,
                        Pos2::new(b.x, plot.bottom()),
                    ],
                    out_fill,
                    Stroke::NONE,
                ));
                if has_boost && (pts_boost[i].y > a.y + 0.5 || pts_boost[i + 1].y > b.y + 0.5) {
                    painter.add(Shape::convex_polygon(
                        vec![a, b, pts_boost[i + 1], pts_boost[i]],
                        boost_fill,
                        Stroke::NONE,
                    ));
                }
                if has_cut && (pts_cut[i].y < a.y - 0.5 || pts_cut[i + 1].y < b.y - 0.5) {
                    painter.add(Shape::convex_polygon(
                        vec![pts_cut[i], pts_cut[i + 1], b, a],
                        cut_fill,
                        Stroke::NONE,
                    ));
                }
            }

            if has_boost {
                painter.add(Shape::line(
                    pts_boost,
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(90, 184, 201, 140)),
                ));
            }
            if has_cut {
                painter.add(Shape::line(
                    pts_cut,
                    Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(226, 109, 90, 180)),
                ));
            }
            let out_col = if lim_active { ACCENT_GREEN } else { Color32::from_rgb(0x66, 0x6e, 0x65) };
            painter.add(Shape::line(pts_out, Stroke::new(1.6_f32, out_col)));
        }

        // 4. Draggable Ceiling & Boost dashed lines + 2px tag boxes
        let ceil_col = if lim_active { ACCENT_AMBER } else { Color32::from_rgb(0x67, 0x70, 0x66) };
        let ceil_thick = if self.hover_target == Some(DragTarget::Ceiling)
            || self.drag_target == Some(DragTarget::Ceiling)
        {
            2.0
        } else {
            1.4
        };
        paint_dashed_hline(&painter, plot.left(), plot.right(), ceil_y, ceil_col, ceil_thick);

        let floor_col = if lim_active && boost_on {
            ACCENT_CYAN
        } else {
            Color32::from_rgb(0x67, 0x70, 0x66)
        };
        let floor_thick = if self.hover_target == Some(DragTarget::Floor)
            || self.drag_target == Some(DragTarget::Floor)
        {
            2.0
        } else {
            1.4
        };
        paint_dashed_hline(&painter, plot.left(), plot.right(), floor_y, floor_col, floor_thick);

        let tag_font = FontId::new(11.0, FontFamily::Name("semibold".into()));
        let tag_bg = Color32::from_rgba_unmultiplied(0x11, 0x14, 0x12, 232);
        let tag_h = 22.0;

        let ceil_text = format!("상한 {:.1} dB", self.settings.ceiling_db);
        let ceil_w = 96.0;
        let ceil_tag_y = (ceil_y - tag_h * 0.5).clamp(plot.top() + 2.0, plot.bottom() - tag_h - 2.0);
        let ceil_tag_rect = Rect::from_min_size(
            Pos2::new(plot.right() - ceil_w - 4.0, ceil_tag_y),
            Vec2::new(ceil_w, tag_h),
        );
        self.ceil_tag_rect = ceil_tag_rect;

        let floor_text = if boost_on {
            format!("증폭 {:.1} dB", self.settings.floor_db)
        } else {
            "증폭 OFF".to_string()
        };
        let floor_w = if boost_on { 96.0 } else { 80.0 };
        let floor_tag_y = (floor_y - tag_h * 0.5).clamp(plot.top() + 2.0, plot.bottom() - tag_h - 2.0);
        let floor_tag_x = if (floor_tag_y - ceil_tag_y).abs() < tag_h + 3.0 {
            (ceil_tag_rect.left() - floor_w - 6.0).max(plot.left() + 4.0)
        } else {
            plot.right() - floor_w - 4.0
        };
        let floor_tag_rect = Rect::from_min_size(Pos2::new(floor_tag_x, floor_tag_y), Vec2::new(floor_w, tag_h));
        self.floor_tag_rect = floor_tag_rect;

        painter.rect(ceil_tag_rect, Rounding::same(2.0), tag_bg, Stroke::new(1.0_f32, ceil_col));
        painter.text(ceil_tag_rect.center(), Align2::CENTER_CENTER, ceil_text, tag_font.clone(), ceil_col);

        painter.rect(floor_tag_rect, Rounding::same(2.0), tag_bg, Stroke::new(1.0_f32, floor_col));
        painter.text(floor_tag_rect.center(), Align2::CENTER_CENTER, floor_text, tag_font, floor_col);

        // 5. Crisp vector-swatch legend (shown only when waveform graph is enabled)
        if self.settings.graph_enabled {
            let leg_font = FontId::new(10.5, FontFamily::Proportional);
            let ly = plot.top() + 10.0;
            let mut cx = plot.left() + 8.0;
            let items: &[(&str, Color32)] = &[
                ("최종 출력", ACCENT_GREEN),
                ("차단", ACCENT_RED),
                ("증폭", ACCENT_CYAN),
            ];

            for &(label, col) in items {
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(cx + 3.5, ly), Vec2::splat(7.0)),
                    0.0,
                    col,
                );
                cx += 11.0;
                let galley = painter.layout_no_wrap(label.into(), leg_font.clone(), col);
                let tw = galley.size().x;
                if cx + tw > plot.right() - 110.0 {
                    break;
                }
                painter.galley(Pos2::new(cx, ly - galley.size().y * 0.5), galley, col);
                cx += tw + 14.0;
            }
        }
    }

    fn draw_output_row(&mut self, ui: &mut Ui) {
        let mut chosen_preset: Option<String> = None;
        let mut open_save_popup = false;
        let mut delete_preset = false;

        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(
                RichText::new("출력 설정")
                    .font(FontId::new(12.0, FontFamily::Name("semibold".into())))
                    .color(ACCENT_AMBER),
            );
            ui.add_space(4.0);

            let mixer_resp = draw_icon_button(ui, Vec2::new(28.0, 28.0), BG_BTN, BORDER_CTRL, |p, r| {
                paint_sliders_icon(p, r, Color32::from_rgb(0xc5, 0xcd, 0xc2));
            })
            .on_hover_text("Windows 볼륨믹서 열기");
            if mixer_resp.clicked() {
                open_shell_target("ms-settings:apps-volume");
            }

            // Pure hover-only info icon (no button box/highlight on hover) with airy line spacing in tooltip
            let (help_rect, help_resp) = ui.allocate_exact_size(Vec2::new(26.0, 26.0), Sense::hover());
            paint_help_icon(ui.painter(), help_rect.shrink(6.0), Color32::from_rgb(0x95, 0xa0, 0x92));
            help_resp.on_hover_ui(|ui| {
                ui.set_max_width(430.0);
                ui.spacing_mut().item_spacing.y = 6.0;
                ui.add_space(2.0);
                ui.label(
                    RichText::new("수동 연결 안내")
                        .font(FontId::new(12.0, FontFamily::Name("semibold".into())))
                        .color(ACCENT_AMBER),
                );
                ui.label(
                    RichText::new("1. 볼륨믹서 아이콘을 눌러 Windows 볼륨믹서를 여세요.")
                        .size(11.5)
                        .color(TEXT_BODY),
                );
                ui.label(
                    RichText::new("2. 소리를 제한할 앱의 출력 장치를 CABLE Input(VB-Audio Virtual Cable)으로 지정하세요.")
                        .size(11.5)
                        .color(TEXT_BODY),
                );
                ui.label(
                    RichText::new("3. 입력 장치(마이크)는 기본값을 유지하고, 종료 시 출력 장치를 기본값으로 되돌려주세요.")
                        .size(11.5)
                        .color(TEXT_BODY),
                );

                ui.add_space(6.0);
                ui.label(
                    RichText::new("문제 해결")
                        .font(FontId::new(12.0, FontFamily::Name("semibold".into())))
                        .color(ACCENT_AMBER),
                );
                ui.label(
                    RichText::new("소리가 두 번 들리면 mmsys.cpl > 녹음 > CABLE Output > 수신 대기에서 '이 장치로 듣기'를 해제하세요.")
                        .size(11.5)
                        .color(TEXT_BODY),
                );
                ui.label(
                    RichText::new("소리가 안 들리면 우측 상단에서 실제 헤드셋을 직접 선택하고, Windows 마이크 액세스 허용을 켜세요.")
                        .size(11.5)
                        .color(TEXT_BODY),
                );
                ui.add_space(2.0);
            });

            // Personal named preset bar on the right side (stored in tactical_headset_settings.json)
            let avail_right = ui.available_width();
            let preset_combo_w = (avail_right - 148.0).clamp(108.0, 176.0);
            let has_active_preset = !self.settings.active_preset.is_empty()
                && self
                    .settings
                    .presets
                    .iter()
                    .any(|p| p.name.eq_ignore_ascii_case(&self.settings.active_preset));

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;

                // Delete active preset button
                let (del_bg, del_border, del_txt) = if has_active_preset {
                    (
                        Color32::from_rgb(0x28, 0x1a, 0x18),
                        Color32::from_rgb(0x6b, 0x38, 0x30),
                        Color32::from_rgb(0xe5, 0xa4, 0x99),
                    )
                } else {
                    (
                        Color32::from_rgb(0x15, 0x19, 0x16),
                        Color32::from_rgb(0x24, 0x2b, 0x25),
                        Color32::from_rgb(0x5b, 0x63, 0x59),
                    )
                };
                if ui
                    .add_enabled(
                        has_active_preset,
                        egui::Button::new(RichText::new("삭제").size(11.0).color(del_txt))
                            .fill(del_bg)
                            .stroke(Stroke::new(1.0_f32, del_border))
                            .min_size(Vec2::new(42.0, 24.0))
                            .rounding(Rounding::same(2.0)),
                    )
                    .on_hover_text("선택된 프리셋을 삭제합니다.")
                    .clicked()
                {
                    delete_preset = true;
                }

                // Save preset button
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new("저장")
                                .size(11.0)
                                .color(Color32::from_rgb(0xf0, 0xdf, 0xb8)),
                        )
                        .fill(Color32::from_rgb(0x2d, 0x24, 0x17))
                        .stroke(Stroke::new(1.0_f32, ACCENT_AMBER_DIM))
                        .min_size(Vec2::new(42.0, 24.0))
                        .rounding(Rounding::same(2.0)),
                    )
                    .on_hover_text("현재 상한/증폭/복구/비율 설정을 이름으로 저장합니다.")
                    .clicked()
                {
                    open_save_popup = true;
                }

                // Preset selector ComboBox
                let preset_font = FontId::new(11.5, FontFamily::Proportional);
                let raw_sel = if has_active_preset {
                    self.settings.active_preset.as_str()
                } else {
                    "프리셋 선택"
                };
                let sel_col = if has_active_preset { TEXT_PRIMARY } else { TEXT_MUTED };
                let display_preset = elide_text_to_width(
                    ui,
                    raw_sel,
                    preset_font.clone(),
                    (preset_combo_w - 28.0).max(48.0),
                );

                ui.allocate_ui_with_layout(
                    Vec2::new(preset_combo_w, 26.0),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_width(preset_combo_w);
                        ui.set_max_width(preset_combo_w);
                        egui::ComboBox::from_id_salt("preset_selector_combo")
                            .width(preset_combo_w)
                            .truncate()
                            .selected_text(
                                RichText::new(&display_preset)
                                    .font(preset_font)
                                    .color(sel_col),
                            )
                            .show_ui(ui, |ui| {
                                ui.set_min_width(170.0);
                                if self.settings.presets.is_empty() {
                                    ui.label(
                                        RichText::new("저장된 프리셋 없음")
                                            .size(11.5)
                                            .color(TEXT_MUTED),
                                    );
                                } else {
                                    for p in &self.settings.presets {
                                        let is_sel = has_active_preset
                                            && p.name.eq_ignore_ascii_case(&self.settings.active_preset);
                                        let summary = format_preset_summary(
                                            p.ceiling_db,
                                            p.floor_db,
                                            p.recovery_ms,
                                            p.ratio,
                                        );
                                        if ui
                                            .selectable_label(is_sel, &p.name)
                                            .on_hover_text(summary)
                                            .clicked()
                                        {
                                            chosen_preset = Some(p.name.clone());
                                        }
                                    }
                                }
                            });
                    },
                );

                ui.label(
                    RichText::new("프리셋")
                        .font(FontId::new(11.5, FontFamily::Name("semibold".into())))
                        .color(TEXT_MUTED),
                );
            });
        });

        if let Some(name) = chosen_preset {
            if self.settings.apply_preset_by_name(&name) {
                self.mark_dirty();
            }
        }
        if delete_preset {
            if self.settings.delete_active_preset() {
                self.mark_dirty();
            }
        }
        if open_save_popup {
            self.preset_name_input = self.settings.active_preset.clone();
            self.preset_input_needs_focus = true;
            self.show_preset_save_popup = true;
        }

        if self.show_preset_save_popup {
            self.draw_preset_save_popup(ui.ctx());
        }
    }

    fn draw_preset_save_popup(&mut self, ctx: &egui::Context) {
        let mut confirm_save = false;
        let mut cancel = false;

        let popup_frame = egui::Frame::window(&ctx.style())
            .inner_margin(egui::Margin::same(12.0));

        egui::Window::new("preset_save_modal")
            .title_bar(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(false)
            .auto_sized()
            .frame(popup_frame)
            .show(ctx, |ui| {
                let popup_w = 276.0;
                ui.set_width(popup_w);

                let summary = format_preset_summary(
                    self.settings.ceiling_db,
                    self.settings.floor_db,
                    self.settings.recovery_ms,
                    self.settings.ratio,
                );
                ui.label(RichText::new(summary).size(11.0).color(TEXT_MUTED));
                ui.add_space(6.0);

                let te = ui.add(
                    egui::TextEdit::singleline(&mut self.preset_name_input)
                        .hint_text("이름 입력 (예: 배그, 발로란트)")
                        .desired_width(popup_w - 8.0)
                        .char_limit(24),
                );
                if self.preset_input_needs_focus {
                    te.request_focus();
                    self.preset_input_needs_focus = false;
                }

                let trimmed = self.preset_name_input.trim();
                let valid = !trimmed.is_empty();
                let will_overwrite = valid
                    && self
                        .settings
                        .presets
                        .iter()
                        .any(|p| p.name.eq_ignore_ascii_case(trimmed));

                if will_overwrite {
                    ui.add_space(3.0);
                    ui.label(
                        RichText::new("같은 이름의 기존 프리셋에 덮어씁니다.")
                            .size(10.5)
                            .color(ACCENT_AMBER),
                    );
                }

                if ui.input(|i| i.key_pressed(egui::Key::Enter)) && valid {
                    confirm_save = true;
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }

                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if ui
                            .add(
                                egui::Button::new(RichText::new("취소").size(11.5))
                                    .min_size(Vec2::new(54.0, 25.0))
                                    .rounding(Rounding::same(2.0)),
                            )
                            .clicked()
                        {
                            cancel = true;
                        }
                        if ui
                            .add_enabled(
                                valid,
                                egui::Button::new(
                                    RichText::new("프리셋 저장")
                                        .size(11.5)
                                        .color(Color32::from_rgb(0xf0, 0xdf, 0xb8)),
                                )
                                .fill(Color32::from_rgb(0x2d, 0x24, 0x17))
                                .stroke(Stroke::new(1.0_f32, ACCENT_AMBER_DIM))
                                .min_size(Vec2::new(82.0, 25.0))
                                .rounding(Rounding::same(2.0)),
                            )
                            .clicked()
                        {
                            confirm_save = true;
                        }
                    });
                });
            });

        if confirm_save {
            let name = self.preset_name_input.clone();
            if self.settings.save_preset_from_current(&name) {
                self.mark_dirty();
            }
            self.show_preset_save_popup = false;
        } else if cancel {
            self.show_preset_save_popup = false;
        }
    }

    fn draw_tuning_section(&mut self, ui: &mut Ui) {
        ui.label(
            RichText::new("세부 리미터 튜닝")
                .font(FontId::new(12.0, FontFamily::Name("semibold".into())))
                .color(ACCENT_AMBER),
        )
        .on_hover_text("리미터 반응 속도와 오디오 버퍼 안정성을 환경에 맞게 조절합니다.");

        ui.add_space(4.0);

        // Track 1: Recovery
        let rec_tip = "큰 소리 후 원래 음량으로 돌아오는 시간 (낮출수록 빠르게 복구, 너무 낮으면 음량 출렁임)";
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(Vec2::new(150.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(150.0);
                ui.label(RichText::new("복구 시간 (Recovery)").size(12.0).color(TEXT_BODY))
                    .on_hover_text(rec_tip);
            });

            let slider_w = (ui.available_width() - 88.0).max(120.0);
            let mut rec_val = self.settings.recovery_ms;
            if draw_custom_slider(ui, slider_w, &mut rec_val, 50.0..=1000.0, 1.0, rec_tip) {
                self.settings.recovery_ms = rec_val;
                self.mark_dirty();
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{:.0} ms", self.settings.recovery_ms))
                        .font(FontId::new(12.0, FontFamily::Monospace))
                        .color(ACCENT_AMBER),
                )
                .on_hover_text(rec_tip);
            });
        });

        ui.add_space(2.0);

        // Track 2: Ratio
        let rat_tip = "상한을 넘긴 소리를 누르는 강도 (낮출수록 자연스럽지만 상한 초과 소리가 일부 통과)";
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.allocate_ui_with_layout(Vec2::new(150.0, 22.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(150.0);
                ui.label(RichText::new("압축 비율 (Ratio)").size(12.0).color(TEXT_BODY))
                    .on_hover_text(rat_tip);
            });

            let slider_w = (ui.available_width() - 88.0).max(120.0);
            let mut rat_ui = if self.settings.ratio >= 50.0 {
                50.0
            } else {
                self.settings.ratio
            };
            if draw_custom_slider(ui, slider_w, &mut rat_ui, 2.0..=50.0, 1.0, rat_tip) {
                self.settings.ratio = if rat_ui >= 50.0 { 100.0 } else { rat_ui };
                self.mark_dirty();
            }

            let rat_txt = if self.settings.ratio >= 50.0 {
                "∞ : 1".to_string()
            } else {
                format!("{:.0} : 1", self.settings.ratio)
            };
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(rat_txt)
                        .font(FontId::new(12.0, FontFamily::Monospace))
                        .color(ACCENT_AMBER),
                )
                .on_hover_text(rat_tip);
            });
        });

        ui.add_space(2.0);

        // Track 3: Buffer (Manual Scan Button showing measured ms + Slider + Apply)
        let buf_tip = "소리 끊김을 막는 임시 저장 여유 (낮출수록 지연 감소, 너무 낮으면 소리 깨짐 증가)";
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.allocate_ui_with_layout(Vec2::new(150.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_min_width(150.0);
                ui.label(RichText::new("오디오 버퍼 (Buffer)").size(12.0).color(TEXT_BODY))
                    .on_hover_text(buf_tip);
            });

            let (scan_label, scan_col, scan_tip) = if self.scan_in_progress {
                (
                    "측정 중".to_string(),
                    ACCENT_AMBER,
                    "현재 PC 오디오 지터를 2.5초간 측정하고 있습니다.".to_string(),
                )
            } else if let Some(ms) = self.scan_rec_ms {
                (
                    format!("{ms} ms"),
                    ACCENT_CYAN,
                    format!("측정 결과: {ms} ms (최대 지터 {:.1} ms)\n클릭하면 다시 측정합니다.", self.scan_jitter_ms),
                )
            } else {
                (
                    "스캔".to_string(),
                    TEXT_BODY,
                    "2.5초간 현재 PC 오디오 지터를 측정해 버튼에 표시합니다.".to_string(),
                )
            };
            let scan_btn = ui
                .add_enabled(
                    !self.scan_in_progress,
                    egui::Button::new(
                        RichText::new(scan_label)
                            .font(FontId::new(11.0, FontFamily::Monospace))
                            .color(scan_col),
                    )
                    .min_size(Vec2::new(56.0, 24.0))
                    .rounding(Rounding::same(2.0)),
                )
                .on_hover_text(scan_tip);
            if scan_btn.clicked() {
                self.scan_in_progress = true;
                self.scan_started_at = Some(Instant::now());
                self.engine.start_buffer_scan();
            }

            let slider_w = (ui.available_width() - 142.0).max(80.0);
            let mut buf_f = self.buffer_slider_ms as f32;
            if draw_custom_slider(ui, slider_w, &mut buf_f, 15.0..=100.0, 5.0, buf_tip) {
                self.buffer_slider_ms = ((buf_f / 5.0).round() as i32 * 5).clamp(15, 100);
            }

            let can_apply = self.buffer_slider_ms != self.applied_buffer_ms;
            let (app_bg, app_border, app_txt_col) = if can_apply {
                (
                    Color32::from_rgb(0x2d, 0x24, 0x17),
                    ACCENT_AMBER_DIM,
                    Color32::from_rgb(0xf0, 0xdf, 0xb8),
                )
            } else {
                (
                    Color32::from_rgb(0x15, 0x19, 0x16),
                    Color32::from_rgb(0x24, 0x2b, 0x25),
                    Color32::from_rgb(0x5b, 0x63, 0x59),
                )
            };
            let apply_btn = ui
                .add_enabled(
                    can_apply,
                    egui::Button::new(RichText::new("적용").size(11.0).color(app_txt_col))
                        .fill(app_bg)
                        .stroke(Stroke::new(1.0_f32, app_border))
                        .min_size(Vec2::new(48.0, 24.0))
                        .rounding(Rounding::same(2.0)),
                )
                .on_hover_text("선택한 버퍼 수치를 오디오 스트림에 즉시 적용합니다.");
            if apply_btn.clicked() {
                self.applied_buffer_ms = self.buffer_slider_ms;
                self.settings.buffer_ms = self.buffer_slider_ms;
                self.engine.apply_buffer_ms(self.buffer_slider_ms);
                self.dirty_since = Some(Instant::now());
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.label(
                    RichText::new(format!("{} ms", self.buffer_slider_ms))
                        .font(FontId::new(12.0, FontFamily::Monospace))
                        .color(ACCENT_AMBER),
                )
                .on_hover_text(buf_tip);
            });
        });
    }
}

fn format_preset_summary(ceiling_db: f32, floor_db: f32, recovery_ms: f32, ratio: f32) -> String {
    let floor_str = if floor_db > BOOST_OFF_DB + 0.1 {
        format!("증폭 {floor_db:.1} dB")
    } else {
        "증폭 OFF".to_string()
    };
    let ratio_str = if ratio >= 50.0 {
        "∞ : 1".to_string()
    } else {
        format!("{ratio:.0} : 1")
    };
    format!("상한 {ceiling_db:.1} dB / {floor_str} / 복구 {recovery_ms:.0} ms / 비율 {ratio_str}")
}

fn draw_divider(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(rect, 0.0, BORDER_SUBTLE);
}

fn draw_icon_button(
    ui: &mut Ui,
    size: Vec2,
    bg: Color32,
    border: Color32,
    paint_icon: impl FnOnce(&egui::Painter, Rect),
) -> Response {
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let fill = if resp.is_pointer_button_down_on() {
        Color32::from_rgb(0x14, 0x19, 0x15)
    } else if resp.hovered() {
        if bg == Color32::TRANSPARENT {
            Color32::from_rgb(0x1c, 0x22, 0x1d)
        } else {
            BG_BTN_HOVER
        }
    } else {
        bg
    };
    let stroke_col = if resp.hovered() {
        if border == Color32::TRANSPARENT {
            Color32::from_rgb(0x36, 0x40, 0x37)
        } else {
            BORDER_HOVER
        }
    } else {
        border
    };
    ui.painter()
        .rect(rect, Rounding::same(2.0), fill, Stroke::new(1.0_f32, stroke_col));
    paint_icon(ui.painter(), rect.shrink(6.0));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_custom_slider(
    ui: &mut Ui,
    width: f32,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    tooltip: &str,
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 20.0), Sense::click_and_drag());
    let min = *range.start();
    let max = *range.end();
    let mut changed = false;

    if resp.dragged() || resp.clicked() {
        if let Some(pos) = resp.interact_pointer_pos() {
            let t = ((pos.x - (rect.left() + 5.0)) / (rect.width() - 10.0).max(1.0)).clamp(0.0, 1.0);
            let raw = min + t * (max - min);
            let snapped = ((raw / step).round() * step).clamp(min, max);
            if (snapped - *value).abs() > 1e-4 {
                *value = snapped;
                changed = true;
            }
        }
    }

    let t = ((*value - min) / (max - min).max(1e-5)).clamp(0.0, 1.0);
    let cy = rect.center().y;
    let track = Rect::from_min_max(
        Pos2::new(rect.left() + 5.0, cy - 2.0),
        Pos2::new(rect.right() - 5.0, cy + 2.0),
    );
    let fill_x = track.left() + t * track.width();
    let p = ui.painter();
    p.rect_filled(track, 2.0, BORDER_SUBTLE);
    p.rect_filled(
        Rect::from_min_max(track.min, Pos2::new(fill_x, track.bottom())),
        2.0,
        ACCENT_AMBER_DIM,
    );

    let handle = Rect::from_center_size(Pos2::new(fill_x, cy), Vec2::new(10.0, 14.0));
    p.rect(
        handle,
        Rounding::same(2.0),
        Color32::from_rgb(0xea, 0xe4, 0xd6),
        Stroke::new(1.0_f32, ACCENT_AMBER_DIM),
    );

    resp.on_hover_text(tooltip).on_hover_cursor(egui::CursorIcon::PointingHand);
    changed
}

fn paint_dashed_hline(painter: &egui::Painter, x0: f32, x1: f32, y: f32, col: Color32, width: f32) {
    let mut x = x0;
    let dash = 6.0;
    let gap = 4.0;
    let stroke = Stroke::new(width, col);
    while x < x1 {
        let xe = (x + dash).min(x1);
        painter.line_segment([Pos2::new(x, y), Pos2::new(xe, y)], stroke);
        x += dash + gap;
    }
}

fn paint_power_icon(p: &egui::Painter, r: Rect, col: Color32) {
    let c = r.center();
    let rad = r.width().min(r.height()) * 0.42;
    let stroke = Stroke::new(1.7_f32, col);
    let mut pts = Vec::with_capacity(20);
    for i in 0..=18 {
        let deg = -50.0 + (280.0 * i as f32 / 18.0);
        let a = deg.to_radians();
        pts.push(Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin()));
    }
    p.add(Shape::line(pts, stroke));
    p.line_segment([Pos2::new(c.x, c.y - rad * 1.15), Pos2::new(c.x, c.y - rad * 0.05)], stroke);
}

fn elide_text_to_width(ui: &Ui, text: &str, font: FontId, max_w: f32) -> String {
    let p = ui.painter();
    if p.layout_no_wrap(text.to_string(), font.clone(), TEXT_BODY).size().x <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        let mut cand: String = chars[..mid].iter().collect();
        cand.push_str("...");
        if p.layout_no_wrap(cand, font.clone(), TEXT_BODY).size().x <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    let mut out: String = chars[..lo].iter().collect();
    out.push_str("...");
    out
}

fn paint_wave_icon(p: &egui::Painter, r: Rect, col: Color32, active: bool) {
    let c = r.center();
    let w = r.width() * 0.48;
    let h = r.height() * 0.44;
    let stroke = Stroke::new(1.6_f32, col);
    let pts = vec![
        Pos2::new(c.x - w, c.y),
        Pos2::new(c.x - w * 0.45, c.y),
        Pos2::new(c.x - w * 0.15, c.y - h),
        Pos2::new(c.x + w * 0.2, c.y + h),
        Pos2::new(c.x + w * 0.5, c.y),
        Pos2::new(c.x + w, c.y),
    ];
    p.add(Shape::line(pts, stroke));
    if !active {
        p.line_segment(
            [Pos2::new(c.x - w * 0.85, c.y - h * 0.85), Pos2::new(c.x + w * 0.85, c.y + h * 0.85)],
            Stroke::new(1.5_f32, Color32::from_rgb(0x85, 0x90, 0x82)),
        );
    }
}

fn paint_headset_icon(p: &egui::Painter, r: Rect, col: Color32) {
    let c = r.center();
    let rad = r.width().min(r.height()) * 0.42;
    let stroke = Stroke::new(1.4_f32, col);
    let mut arc = Vec::with_capacity(13);
    for i in 0..=12 {
        let a = std::f32::consts::PI + (std::f32::consts::PI * i as f32 / 12.0);
        arc.push(Pos2::new(c.x + rad * a.cos(), c.y + rad * a.sin() + 1.0));
    }
    p.add(Shape::line(arc, stroke));
    p.rect_stroke(
        Rect::from_center_size(Pos2::new(c.x - rad + 1.0, c.y + 3.0), Vec2::new(3.5, 6.0)),
        1.0,
        stroke,
    );
    p.rect_stroke(
        Rect::from_center_size(Pos2::new(c.x + rad - 1.0, c.y + 3.0), Vec2::new(3.5, 6.0)),
        1.0,
        stroke,
    );
}

fn paint_sliders_icon(p: &egui::Painter, r: Rect, col: Color32) {
    let stroke = Stroke::new(1.5_f32, col);
    let xs = [r.left() + r.width() * 0.2, r.center().x, r.right() - r.width() * 0.2];
    let knobs = [r.top() + r.height() * 0.35, r.top() + r.height() * 0.65, r.top() + r.height() * 0.45];
    for (x, ky) in xs.into_iter().zip(knobs) {
        p.line_segment([Pos2::new(x, r.top()), Pos2::new(x, r.bottom())], stroke);
        p.line_segment([Pos2::new(x - 2.6, ky), Pos2::new(x + 2.6, ky)], Stroke::new(2.0_f32, col));
    }
}

fn paint_help_icon(p: &egui::Painter, r: Rect, col: Color32) {
    let rad = r.width().min(r.height()) * 0.48;
    p.circle_stroke(r.center(), rad, Stroke::new(1.3_f32, col));
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        "?",
        FontId::new(10.5, FontFamily::Name("semibold".into())),
        col,
    );
}

fn paint_alert_icon(p: &egui::Painter, r: Rect, col: Color32) {
    let pts = vec![
        Pos2::new(r.center().x, r.top() + 1.0),
        Pos2::new(r.right() - 1.0, r.bottom() - 1.0),
        Pos2::new(r.left() + 1.0, r.bottom() - 1.0),
        Pos2::new(r.center().x, r.top() + 1.0),
    ];
    p.add(Shape::line(pts, Stroke::new(1.4_f32, col)));
    p.line_segment(
        [Pos2::new(r.center().x, r.top() + 5.0), Pos2::new(r.center().x, r.bottom() - 5.5)],
        Stroke::new(1.4_f32, col),
    );
    p.circle_filled(Pos2::new(r.center().x, r.bottom() - 3.2), 0.9, col);
}

fn open_shell_target(target: &str) {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let op = HSTRING::from("open");
    let file = HSTRING::from(target);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(op.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

pub fn save_xrgb_png(path: &PathBuf, w: u32, h: u32, xrgb: &[u32]) -> std::io::Result<()> {
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for &px in xrgb {
        rgba.push(((px >> 16) & 0xFF) as u8);
        rgba.push(((px >> 8) & 0xFF) as u8);
        rgba.push((px & 0xFF) as u8);
        rgba.push(255);
    }
    let file = std::fs::File::create(path)?;
    let w_buf = std::io::BufWriter::new(file);
    let mut enc = png::Encoder::new(w_buf, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut writer = enc.write_header().map_err(std::io::Error::other)?;
    writer.write_image_data(&rgba).map_err(std::io::Error::other)?;
    Ok(())
}
