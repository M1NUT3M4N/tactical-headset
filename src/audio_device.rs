//! Native Windows Core Audio (MMDevice / IAudioEndpointVolume) helper.
//!
//! Eliminates Realtek USB Audio Digital Output mismatches by storing & matching
//! exact Windows Endpoint IDs alongside whitespace-normalized friendly names.

use windows::core::{HSTRING, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eCapture, eConsole, eRender, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
use windows::Win32::System::Com::{
    CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ,
};

#[derive(Debug, Clone)]
pub struct EndpointInfo {
    pub endpoint_id: String,
    pub friendly_name: String,
    pub is_vbcable: bool,
}

pub fn normalize_device_name(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

pub fn is_vbcable_name(name: &str) -> bool {
    let low = name.to_lowercase();
    low.contains("vb-audio")
        || low.contains("cable input")
        || low.contains("cable output")
        || low.contains("cable in ")
}

pub fn is_digital_output_name(name: &str) -> bool {
    let low = name.to_lowercase();
    [
        "digital output",
        "s/pdif",
        "spdif",
        "optical",
        "iec958",
        "디지털 출력",
    ]
    .iter()
    .any(|tok| low.contains(tok))
}

pub fn is_vbcable_stereo_input(name: &str) -> bool {
    let low = name.to_lowercase();
    if low.contains("16ch") || low.contains("16 ch") {
        return false;
    }
    (low.contains("vb-audio") && low.contains("cable") && !low.contains("output"))
        || low.contains("cable input")
}

pub fn is_vbcable_stereo_output(name: &str) -> bool {
    let low = name.to_lowercase();
    if low.contains("16ch") || low.contains("16 ch") {
        return false;
    }
    (low.contains("vb-audio") && low.contains("cable") && low.contains("output"))
        || low.contains("cable output")
}

fn create_enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

unsafe fn read_pwstr_and_free(ptr: PWSTR) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let s = ptr.to_string().unwrap_or_default();
    CoTaskMemFree(Some(ptr.0 as *const _));
    s
}

unsafe fn read_endpoint_info(dev: &IMMDevice) -> Option<EndpointInfo> {
    let id_pwstr = dev.GetId().ok()?;
    let endpoint_id = read_pwstr_and_free(id_pwstr);
    let friendly_name = (|| -> Option<String> {
        let store = dev.OpenPropertyStore(STGM_READ).ok()?;
        let pv = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let pw = PropVariantToStringAlloc(&pv).ok()?;
        Some(read_pwstr_and_free(pw))
    })()
    .filter(|s| !s.is_empty())
    .unwrap_or_else(|| endpoint_id.clone());

    let is_vbcable = is_vbcable_name(&friendly_name);
    Some(EndpointInfo {
        endpoint_id,
        friendly_name,
        is_vbcable,
    })
}

pub fn list_active_playback_endpoints() -> Vec<EndpointInfo> {
    let mut out = Vec::new();
    let Ok(enm) = create_enumerator() else {
        return out;
    };
    unsafe {
        let Ok(col) = enm.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        let Ok(count) = col.GetCount() else {
            return out;
        };
        for i in 0..count {
            if let Ok(dev) = col.Item(i) {
                if let Some(info) = read_endpoint_info(&dev) {
                    out.push(info);
                }
            }
        }
    }
    out
}

pub fn list_active_capture_endpoints() -> Vec<EndpointInfo> {
    let mut out = Vec::new();
    let Ok(enm) = create_enumerator() else {
        return out;
    };
    unsafe {
        let Ok(col) = enm.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else {
            return out;
        };
        let Ok(count) = col.GetCount() else {
            return out;
        };
        for i in 0..count {
            if let Ok(dev) = col.Item(i) {
                if let Some(info) = read_endpoint_info(&dev) {
                    out.push(info);
                }
            }
        }
    }
    out
}

pub fn get_default_playback_endpoint() -> Option<EndpointInfo> {
    let enm = create_enumerator().ok()?;
    unsafe {
        let dev = enm.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        read_endpoint_info(&dev)
    }
}

pub fn get_device_by_id(endpoint_id: &str) -> windows::core::Result<IMMDevice> {
    let enm = create_enumerator()?;
    let h = HSTRING::from(endpoint_id);
    unsafe { enm.GetDevice(&h) }
}

pub fn find_vbcable_input_endpoint() -> Option<EndpointInfo> {
    list_active_playback_endpoints()
        .into_iter()
        .find(|ep| is_vbcable_stereo_input(&ep.friendly_name))
}

pub fn find_vbcable_capture_endpoint() -> Option<EndpointInfo> {
    list_active_capture_endpoints()
        .into_iter()
        .find(|ep| is_vbcable_stereo_output(&ep.friendly_name))
}

pub fn list_non_vbcable_playback_names() -> Vec<String> {
    let mut analog = Vec::new();
    let mut digital = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for ep in list_active_playback_endpoints() {
        if ep.is_vbcable {
            continue;
        }
        let name = ep.friendly_name.trim().to_string();
        if name.is_empty() {
            continue;
        }
        let key = normalize_device_name(&name);
        if !seen.insert(key) {
            continue;
        }
        if is_digital_output_name(&name) {
            digital.push(name);
        } else {
            analog.push(name);
        }
    }
    analog.extend(digital);
    analog
}

pub fn select_preferred_endpoint(
    preferred_name: &str,
    default_ep: Option<EndpointInfo>,
    active_all: &[EndpointInfo],
) -> Option<EndpointInfo> {
    let non_vbc: Vec<&EndpointInfo> = active_all.iter().filter(|e| !e.is_vbcable).collect();
    let norm_pref = normalize_device_name(preferred_name);

    if !norm_pref.is_empty() {
        let pref_is_dig = is_digital_output_name(preferred_name);
        if let Some(ep) = non_vbc
            .iter()
            .find(|e| normalize_device_name(&e.friendly_name) == norm_pref)
        {
            return Some((*ep).clone());
        }
        if let Some(ep) = non_vbc.iter().find(|e| {
            if !pref_is_dig && is_digital_output_name(&e.friendly_name) {
                return false;
            }
            let n = normalize_device_name(&e.friendly_name);
            n.contains(&norm_pref) || norm_pref.contains(&n)
        }) {
            return Some((*ep).clone());
        }
    }

    if let Some(def) = default_ep {
        if !def.is_vbcable {
            return Some(def);
        }
    }

    if let Some(ep) = non_vbc
        .iter()
        .find(|e| !is_digital_output_name(&e.friendly_name))
    {
        return Some((*ep).clone());
    }
    non_vbc.first().map(|e| (*e).clone())
}

pub fn find_preferred_real_headset(preferred_name: &str) -> Option<EndpointInfo> {
    let active = list_active_playback_endpoints();
    let default_ep = get_default_playback_endpoint();
    select_preferred_endpoint(preferred_name, default_ep, &active)
}

pub fn ensure_endpoint_unity_unmuted(endpoint_id: &str) {
    let Ok(dev) = get_device_by_id(endpoint_id) else {
        return;
    };
    unsafe {
        if let Ok(ep_vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
            let _ = ep_vol.SetMute(false, std::ptr::null());
            let _ = ep_vol.SetMasterVolumeLevelScalar(1.0, std::ptr::null());
        }
    }
}

pub struct EndpointVolumeWatcher {
    ep_vol: Option<IAudioEndpointVolume>,
}

impl EndpointVolumeWatcher {
    pub fn new() -> Self {
        Self { ep_vol: None }
    }

    pub fn attach(&mut self, endpoint_id: &str) {
        self.ep_vol = None;
        if endpoint_id.is_empty() {
            return;
        }
        if let Ok(dev) = get_device_by_id(endpoint_id) {
            unsafe {
                if let Ok(vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
                    self.ep_vol = Some(vol);
                }
            }
        }
    }

    pub fn get_level_db(&self, fallback: f32) -> f32 {
        let Some(ref vol) = self.ep_vol else {
            return fallback;
        };
        unsafe { vol.GetMasterVolumeLevel().unwrap_or(fallback) }
    }

    pub fn close(&mut self) {
        self.ep_vol = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_realtek_usb_audio_never_picks_digital_output_for_analog_target() {
        let eps = vec![
            EndpointInfo {
                endpoint_id: "id_vbc".into(),
                friendly_name: "CABLE Input (VB-Audio Virtual Cable)".into(),
                is_vbcable: true,
            },
            EndpointInfo {
                endpoint_id: "id_dig".into(),
                friendly_name: "Realtek Digital Output (Realtek USB Audio)".into(),
                is_vbcable: false,
            },
            EndpointInfo {
                endpoint_id: "id_spk".into(),
                friendly_name: "스피커 (Realtek USB Audio)".into(),
                is_vbcable: false,
            },
        ];

        // Space mismatch '스피커(Realtek USB Audio)' -> matches '스피커 (Realtek USB Audio)'
        let picked = select_preferred_endpoint("스피커(Realtek USB Audio)", None, &eps).unwrap();
        assert_eq!(picked.endpoint_id, "id_spk");

        // Fallback when default is VB-CABLE -> skips Realtek Digital Output and picks analog speaker
        let picked2 = select_preferred_endpoint("", Some(eps[0].clone()), &eps).unwrap();
        assert_eq!(picked2.endpoint_id, "id_spk");

        // Explicit Digital Output selection is respected
        let picked3 = select_preferred_endpoint("Realtek Digital Output (Realtek USB Audio)", None, &eps).unwrap();
        assert_eq!(picked3.endpoint_id, "id_dig");
    }
}
