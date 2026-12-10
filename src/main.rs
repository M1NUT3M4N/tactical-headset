#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod audio_device;
mod config;
mod dsp;
mod engine;
mod ui;

use crate::config::APP_TITLE;
use crate::ui::{decode_embedded_icon_rgba, TacticalHeadsetApp};
use std::path::PathBuf;
use windows::core::{w, HSTRING, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};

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

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let preview_out = args
        .windows(2)
        .find(|w| w[0] == "--capture-preview")
        .map(|w| PathBuf::from(&w[1]));

    unsafe {
        let _ = SetCurrentProcessExplicitAppUserModelID(PCWSTR(w!("Utility.TacticalHeadset.017").as_ptr()));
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
                return Ok(());
            }
        }
    } else {
        None
    };

    let (rgba, w, h) = decode_embedded_icon_rgba();
    let icon = egui::IconData {
        rgba,
        width: w,
        height: h,
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(APP_TITLE)
            .with_inner_size([780.0, 490.0])
            .with_min_inner_size([620.0, 415.0])
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        APP_TITLE,
        options,
        Box::new(move |cc| Ok(Box::new(TacticalHeadsetApp::new(cc, preview_out)))),
    )
}
