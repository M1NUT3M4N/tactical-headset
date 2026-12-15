#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_device;
mod config;
mod dsp;
mod engine;
mod sw_render;
mod ui;

use crate::config::{
    config_path, load_settings, APP_TITLE, DEFAULT_WIN_HEIGHT, DEFAULT_WIN_WIDTH, MIN_WIN_HEIGHT,
    MIN_WIN_WIDTH,
};
use crate::sw_render::CpuEguiRenderer;
use crate::ui::{decode_embedded_icon_rgba, save_xrgb_png, TacticalHeadsetApp, BG_MAIN};
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::window::{Icon, Window, WindowId};

struct InstanceGuard(HANDLE);

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn acquire_single_instance_mutex() -> Result<Option<InstanceGuard>, ()> {
    unsafe {
        let name = HSTRING::from("Global\\Tactical_Headset_Limiter_Mutex_v1");
        let Ok(handle) = CreateMutexW(None, false, PCWSTR(name.as_ptr())) else {
            return Ok(None);
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            return Err(());
        }
        Ok(Some(InstanceGuard(handle)))
    }
}

struct WindowHost {
    preview_out: Option<PathBuf>,
    preview_size: Option<(f64, f64)>,
    preview_graph_off: bool,
    preview_preset_popup: bool,
    window: Option<Rc<Window>>,
    _sb_ctx: Option<softbuffer::Context<Rc<Window>>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    egui_ctx: egui::Context,
    egui_winit: Option<egui_winit::State>,
    renderer: CpuEguiRenderer,
    app: Option<TacticalHeadsetApp>,
    needs_redraw: bool,
    next_frame_at: Instant,
    egui_repaint_at: Option<Instant>,
    created_at: Instant,
    preview_frames: u32,
}

impl WindowHost {
    fn new(
        preview_out: Option<PathBuf>,
        preview_size: Option<(f64, f64)>,
        preview_graph_off: bool,
        preview_preset_popup: bool,
    ) -> Self {
        Self {
            preview_out,
            preview_size,
            preview_graph_off,
            preview_preset_popup,
            window: None,
            _sb_ctx: None,
            surface: None,
            egui_ctx: egui::Context::default(),
            egui_winit: None,
            renderer: CpuEguiRenderer::new(),
            app: None,
            needs_redraw: true,
            next_frame_at: Instant::now(),
            egui_repaint_at: None,
            created_at: Instant::now(),
            preview_frames: 0,
        }
    }

    fn capture_current_window_size(&mut self) {
        if let (Some(window), Some(app)) = (self.window.as_ref(), self.app.as_mut()) {
            if !window.is_minimized().unwrap_or(false) && !window.is_maximized() {
                let phys = window.inner_size();
                if phys.width > 0 && phys.height > 0 {
                    let scale = window.scale_factor().max(0.5);
                    let lw = (phys.width as f64 / scale).round() as f32;
                    let lh = (phys.height as f64 / scale).round() as f32;
                    app.set_window_size(lw, lh);
                }
            }
        }
    }

    fn render_frame(&mut self, event_loop: &ActiveEventLoop) {
        let (Some(window), Some(surface), Some(ew), Some(app)) = (
            self.window.as_ref(),
            self.surface.as_mut(),
            self.egui_winit.as_mut(),
            self.app.as_mut(),
        ) else {
            return;
        };

        let size = window.inner_size();
        if size.width == 0 || size.height == 0 {
            return;
        }

        let ppp = window.scale_factor() as f32;
        self.egui_ctx.set_pixels_per_point(ppp);

        let raw_input = ew.take_egui_input(window);
        let full_output = self.egui_ctx.run(raw_input, |ctx| {
            app.render(ctx);
        });

        let egui_delay = full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|vo| vo.repaint_delay)
            .filter(|d| *d < Duration::from_secs(3600));
        self.egui_repaint_at = match egui_delay {
            Some(d) if d.is_zero() => {
                self.needs_redraw = true;
                None
            }
            Some(d) => Some(Instant::now() + d),
            None => None,
        };

        ew.handle_platform_output(window, full_output.platform_output);
        self.renderer.update_textures(&full_output.textures_delta);
        let primitives = self
            .egui_ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        let (Some(nw), Some(nh)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if surface.resize(nw, nh).is_ok() {
            if let Ok(mut buffer) = surface.buffer_mut() {
                self.renderer.paint(
                    &mut buffer,
                    size.width as usize,
                    size.height as usize,
                    full_output.pixels_per_point,
                    BG_MAIN,
                    &primitives,
                );

                if let Some(ref out_p) = self.preview_out {
                    self.preview_frames += 1;
                    if self.preview_frames >= 3 {
                        let _ = save_xrgb_png(out_p, size.width, size.height, &buffer);
                        let _ = buffer.present();
                        event_loop.exit();
                        return;
                    }
                }
                let _ = buffer.present();
            }
        }
    }
}

impl ApplicationHandler for WindowHost {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let (rgba, w, h) = decode_embedded_icon_rgba();
        let icon = Icon::from_rgba(rgba, w, h).ok();

        let (init_w, init_h) = if let Some((pw, ph)) = self.preview_size {
            (pw, ph)
        } else if self.preview_out.is_some() {
            (DEFAULT_WIN_WIDTH as f64, DEFAULT_WIN_HEIGHT as f64)
        } else {
            let saved = load_settings(&config_path());
            (saved.window_width as f64, saved.window_height as f64)
        };

        let attrs = Window::default_attributes()
            .with_title(APP_TITLE)
            .with_inner_size(LogicalSize::new(init_w, init_h))
            .with_min_inner_size(LogicalSize::new(MIN_WIN_WIDTH as f64, MIN_WIN_HEIGHT as f64))
            .with_window_icon(icon);

        let window = Rc::new(event_loop.create_window(attrs).expect("create window"));
        // Enforce exact logical size after Windows assigns final monitor Per-Monitor-V2 DPI
        let _ = window.request_inner_size(LogicalSize::new(init_w, init_h));

        let sb_ctx = softbuffer::Context::new(Rc::clone(&window)).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&sb_ctx, Rc::clone(&window)).expect("softbuffer surface");

        let ew = egui_winit::State::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            window.as_ref(),
            Some(window.scale_factor() as f32),
            None,
            None,
        );

        let app = TacticalHeadsetApp::new(
            &self.egui_ctx,
            self.preview_out.is_some(),
            self.preview_graph_off,
            self.preview_preset_popup,
        );

        window.request_redraw();
        self.window = Some(window);
        self._sb_ctx = Some(sb_ctx);
        self.surface = Some(surface);
        self.egui_winit = Some(ew);
        self.app = Some(app);
        self.created_at = Instant::now();
        self.needs_redraw = true;
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        if let (Some(window), Some(ew)) = (self.window.as_ref(), self.egui_winit.as_mut()) {
            let resp = ew.on_window_event(window, &event);
            if resp.repaint {
                self.needs_redraw = true;
            }
        }

        match event {
            WindowEvent::CloseRequested => {
                self.capture_current_window_size();
                if let Some(ref mut app) = self.app {
                    app.shutdown();
                }
                event_loop.exit();
            }
            WindowEvent::Resized(phys_size) => {
                // Ignore initial Win32 window-creation / DPI-negotiation resize burst
                if self.created_at.elapsed() >= Duration::from_millis(250)
                    && phys_size.width > 0
                    && phys_size.height > 0
                {
                    if let (Some(window), Some(app)) = (self.window.as_ref(), self.app.as_mut()) {
                        if !window.is_minimized().unwrap_or(false) && !window.is_maximized() {
                            let scale = window.scale_factor().max(0.5);
                            let lw = (phys_size.width as f64 / scale).round() as f32;
                            let lh = (phys_size.height as f64 / scale).round() as f32;
                            app.set_window_size(lw, lh);
                        }
                    }
                }
                self.needs_redraw = true;
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Focused(_) => {
                self.needs_redraw = true;
            }
            WindowEvent::RedrawRequested => {
                self.needs_redraw = false;
                self.render_frame(event_loop);
            }
            _ => {}
        }
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.capture_current_window_size();
        if let Some(ref mut app) = self.app {
            app.shutdown();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let minimized = self
            .window
            .as_ref()
            .and_then(|w| w.is_minimized())
            .unwrap_or(false);

        if let Some(ref mut app) = self.app {
            app.tick_background();
        }

        if self.preview_out.is_some() {
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::Poll);
            return;
        }

        if minimized {
            self.egui_repaint_at = None;
            let delay = self
                .app
                .as_ref()
                .and_then(|a| a.next_repaint_delay(true));
            if let Some(d) = delay {
                let now = Instant::now();
                if now >= self.next_frame_at {
                    self.next_frame_at = now + d;
                }
                event_loop.set_control_flow(ControlFlow::WaitUntil(self.next_frame_at));
            } else {
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            return;
        }

        let now = Instant::now();
        if let Some(t) = self.egui_repaint_at {
            if now >= t {
                self.egui_repaint_at = None;
                self.needs_redraw = true;
            }
        }

        let delay = self
            .app
            .as_ref()
            .and_then(|a| a.next_repaint_delay(false));

        if self.needs_redraw {
            if let Some(ref w) = self.window {
                w.request_redraw();
            }
            let mut wake_at = self.egui_repaint_at;
            if let Some(d) = delay {
                self.next_frame_at = now + d;
                wake_at = Some(match wake_at {
                    Some(t) => t.min(self.next_frame_at),
                    None => self.next_frame_at,
                });
            }
            match wake_at {
                Some(t) => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
                None => event_loop.set_control_flow(ControlFlow::Wait),
            }
            return;
        }

        let mut wake_at = self.egui_repaint_at;
        if let Some(d) = delay {
            if now >= self.next_frame_at {
                self.next_frame_at = now + d;
                if let Some(ref w) = self.window {
                    w.request_redraw();
                }
            }
            wake_at = Some(match wake_at {
                Some(t) => t.min(self.next_frame_at),
                None => self.next_frame_at,
            });
        }

        match wake_at {
            Some(t) => event_loop.set_control_flow(ControlFlow::WaitUntil(t)),
            None => {
                // TRUE ZERO REPAINT: thread sleeps in OS WaitMessage until user interacts!
                event_loop.set_control_flow(ControlFlow::Wait);
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let preview_out = args
        .windows(2)
        .find(|w| w[0] == "--capture-preview")
        .map(|w| PathBuf::from(&w[1]));
    let preview_size = args
        .windows(3)
        .find(|w| w[0] == "--preview-size")
        .and_then(|w| Some((w[1].parse::<f64>().ok()?, w[2].parse::<f64>().ok()?)));
    let preview_graph_off = args.iter().any(|a| a == "--preview-graph-off");
    let preview_preset_popup = args.iter().any(|a| a == "--preview-preset-popup");

    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(
            w!("Utility.TacticalHeadset.026").as_ptr(),
        ));
    }

    let _guard = if preview_out.is_none() {
        match acquire_single_instance_mutex() {
            Ok(g) => g,
            Err(()) => {
                unsafe {
                    let title = HSTRING::from(APP_TITLE);
                    let msg = HSTRING::from("이미 실행 중입니다.");
                    MessageBoxW(
                        None,
                        PCWSTR(msg.as_ptr()),
                        PCWSTR(title.as_ptr()),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                return;
            }
        }
    } else {
        None
    };

    let event_loop = EventLoop::new().expect("create event loop");
    let mut host = WindowHost::new(
        preview_out,
        preview_size,
        preview_graph_off,
        preview_preset_popup,
    );
    let _ = event_loop.run_app(&mut host);
}
