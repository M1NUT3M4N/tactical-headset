"""Cycle-free Windows Core Audio endpoint helper (pure playback device detection & volume reading).

Every COM interface pointer is released deterministically on the calling thread so Python's
cyclic garbage collector never calls IUnknown::Release() across COM apartments.
Zero per-app session enumeration and zero automatic per-app endpoint switching.
"""

from __future__ import annotations

import re
from ctypes import byref
from dataclasses import dataclass
from typing import List, Optional, Tuple

import comtypes
from comtypes import GUID
from pycaw.api.mmdeviceapi.depend import PROPERTYKEY
from pycaw.constants import DEVICE_STATE, EDataFlow, ERole
from pycaw.pycaw import AudioUtilities, IAudioEndpointVolume

# PKEY_Device_FriendlyName = {A45C254E-DF1C-4EFD-8020-67D146A850E0}, 14
_PKEY_FRIENDLY_NAME = PROPERTYKEY()
_PKEY_FRIENDLY_NAME.fmtid = GUID("{A45C254E-DF1C-4EFD-8020-67D146A850E0}")
_PKEY_FRIENDLY_NAME.pid = 14

STGM_READ = 0


@dataclass
class EndpointInfo:
    endpoint_id: str
    friendly_name: str
    is_vbcable: bool


def normalize_device_name(name: str) -> str:
    """Normalize whitespace/case so '스피커(Realtek USB Audio)' == '스피커 (Realtek USB Audio)'."""
    return re.sub(r"\s+", "", (name or "").strip().lower())


def is_vbcable_name(name: str) -> bool:
    low = (name or "").lower()
    return "vb-audio" in low or "cable input" in low or "cable output" in low or "cable in " in low


def is_digital_output_name(name: str) -> bool:
    low = (name or "").lower()
    return any(tok in low for tok in ("digital output", "s/pdif", "spdif", "optical", "iec958", "디지털 출력"))


def is_vbcable_stereo_input(name: str) -> bool:
    low = (name or "").lower()
    if "16ch" in low or "16 ch" in low:
        return False
    return ("vb-audio" in low and "cable" in low and "output" not in low) or "cable input" in low


def is_vbcable_stereo_output(name: str) -> bool:
    low = (name or "").lower()
    if "16ch" in low or "16 ch" in low:
        return False
    return ("vb-audio" in low and "cable" in low and "output" in low) or "cable output" in low


def _read_friendly_name(raw_dev) -> str:
    store = None
    try:
        store = raw_dev.OpenPropertyStore(STGM_READ)
        prop = store.GetValue(byref(_PKEY_FRIENDLY_NAME))
        val = prop.GetValue()
        return str(val) if val else ""
    except Exception:
        return ""
    finally:
        store = None


def list_active_playback_endpoints() -> List[EndpointInfo]:
    """Fast, cycle-free enumeration of ACTIVE Windows render endpoints."""
    results: List[EndpointInfo] = []
    enumerator = None
    collection = None
    try:
        enumerator = AudioUtilities.GetDeviceEnumerator()
        collection = enumerator.EnumAudioEndpoints(EDataFlow.eRender.value, DEVICE_STATE.ACTIVE.value)
        count = collection.GetCount()
        for i in range(count):
            raw_dev = None
            try:
                raw_dev = collection.Item(i)
                dev_id = str(raw_dev.GetId() or "")
                fname = _read_friendly_name(raw_dev) or dev_id
                results.append(EndpointInfo(dev_id, fname, is_vbcable_name(fname)))
            except Exception:
                continue
            finally:
                raw_dev = None
    except Exception:
        pass
    finally:
        collection = None
        enumerator = None
    return results


def get_default_playback_endpoint() -> Optional[EndpointInfo]:
    enumerator = None
    raw_dev = None
    try:
        enumerator = AudioUtilities.GetDeviceEnumerator()
        raw_dev = enumerator.GetDefaultAudioEndpoint(EDataFlow.eRender.value, ERole.eConsole.value)
        if not raw_dev:
            return None
        dev_id = str(raw_dev.GetId() or "")
        fname = _read_friendly_name(raw_dev) or dev_id
        return EndpointInfo(dev_id, fname, is_vbcable_name(fname))
    except Exception:
        return None
    finally:
        raw_dev = None
        enumerator = None


def get_endpoint_volume(endpoint_id: str) -> Tuple[float, float]:
    enumerator = None
    raw_dev = None
    iface = None
    ep_vol = None
    try:
        enumerator = AudioUtilities.GetDeviceEnumerator()
        raw_dev = enumerator.GetDevice(endpoint_id)
        iface = raw_dev.Activate(IAudioEndpointVolume._iid_, comtypes.CLSCTX_ALL, None)
        ep_vol = iface.QueryInterface(IAudioEndpointVolume)
        return (float(ep_vol.GetMasterVolumeLevelScalar()), float(ep_vol.GetMasterVolumeLevel()))
    except Exception:
        return (1.0, 0.0)
    finally:
        ep_vol = None
        iface = None
        raw_dev = None
        enumerator = None


def set_endpoint_volume_scalar(endpoint_id: str, scalar: float, unmute: bool = True) -> bool:
    clamped = max(0.0, min(1.0, float(scalar)))
    enumerator = None
    raw_dev = None
    iface = None
    ep_vol = None
    try:
        enumerator = AudioUtilities.GetDeviceEnumerator()
        raw_dev = enumerator.GetDevice(endpoint_id)
        iface = raw_dev.Activate(IAudioEndpointVolume._iid_, comtypes.CLSCTX_ALL, None)
        ep_vol = iface.QueryInterface(IAudioEndpointVolume)
        if unmute:
            try:
                ep_vol.SetMute(0, None)
            except Exception:
                pass
        ep_vol.SetMasterVolumeLevelScalar(clamped, None)
        return True
    except Exception:
        return False
    finally:
        ep_vol = None
        iface = None
        raw_dev = None
        enumerator = None


def list_active_capture_endpoints() -> List[EndpointInfo]:
    """Fast, cycle-free enumeration of ACTIVE Windows capture (recording) endpoints."""
    results: List[EndpointInfo] = []
    enumerator = None
    collection = None
    try:
        enumerator = AudioUtilities.GetDeviceEnumerator()
        collection = enumerator.EnumAudioEndpoints(EDataFlow.eCapture.value, DEVICE_STATE.ACTIVE.value)
        count = collection.GetCount()
        for i in range(count):
            raw_dev = None
            try:
                raw_dev = collection.Item(i)
                dev_id = str(raw_dev.GetId() or "")
                fname = _read_friendly_name(raw_dev) or dev_id
                results.append(EndpointInfo(dev_id, fname, is_vbcable_name(fname)))
            except Exception:
                continue
            finally:
                raw_dev = None
    except Exception:
        pass
    finally:
        collection = None
        enumerator = None
    return results


class EndpointVolumeWatcher:
    """Keeps a single reusable IAudioEndpointVolume COM handle open on the worker thread."""

    def __init__(self) -> None:
        self._ep_vol = None
        self._endpoint_id: str = ""

    def attach(self, endpoint_id: str) -> bool:
        self.close()
        if not endpoint_id:
            return False
        enumerator = None
        raw_dev = None
        iface = None
        try:
            enumerator = AudioUtilities.GetDeviceEnumerator()
            raw_dev = enumerator.GetDevice(endpoint_id)
            iface = raw_dev.Activate(IAudioEndpointVolume._iid_, comtypes.CLSCTX_ALL, None)
            self._ep_vol = iface.QueryInterface(IAudioEndpointVolume)
            self._endpoint_id = endpoint_id
            return True
        except Exception:
            self._ep_vol = None
            self._endpoint_id = ""
            return False
        finally:
            iface = None
            raw_dev = None
            enumerator = None

    def get_level_db(self, default: float = 0.0) -> float:
        if self._ep_vol is None:
            return default
        try:
            return float(self._ep_vol.GetMasterVolumeLevel())
        except Exception:
            return default

    def close(self) -> None:
        self._ep_vol = None
        self._endpoint_id = ""


def find_vbcable_input_endpoint() -> Optional[EndpointInfo]:
    for ep in list_active_playback_endpoints():
        if is_vbcable_stereo_input(ep.friendly_name):
            return ep
    return None


def find_vbcable_capture_endpoint() -> Optional[EndpointInfo]:
    for ep in list_active_capture_endpoints():
        if is_vbcable_stereo_output(ep.friendly_name):
            return ep
    return None


def find_playback_endpoint_by_name(target_name: str) -> Optional[EndpointInfo]:
    norm_target = normalize_device_name(target_name)
    if not norm_target:
        return None
    endpoints = [ep for ep in list_active_playback_endpoints() if not ep.is_vbcable]
    for ep in endpoints:
        if normalize_device_name(ep.friendly_name) == norm_target:
            return ep
    for ep in endpoints:
        norm_ep = normalize_device_name(ep.friendly_name)
        if norm_target in norm_ep or norm_ep in norm_target:
            return ep
    return None


def list_non_vbcable_playback_names() -> List[str]:
    """Return active non-VB-CABLE playback endpoint names (analog/headsets first, digital last)."""
    analog: List[str] = []
    digital: List[str] = []
    seen: set[str] = set()
    for ep in list_active_playback_endpoints():
        if ep.is_vbcable:
            continue
        name = (ep.friendly_name or "").strip()
        if not name:
            continue
        key = normalize_device_name(name)
        if key in seen:
            continue
        seen.add(key)
        if is_digital_output_name(name):
            digital.append(name)
        else:
            analog.append(name)
    return analog + digital


def find_preferred_real_headset(preferred_name: str = "") -> Optional[EndpointInfo]:
    if preferred_name:
        matched = find_playback_endpoint_by_name(preferred_name)
        if matched is not None:
            return matched

    current = get_default_playback_endpoint()
    if current and not current.is_vbcable:
        return current

    endpoints = [ep for ep in list_active_playback_endpoints() if not ep.is_vbcable]
    # Never fall back to an unused S/PDIF Realtek Digital Output when analog speakers/headsets exist
    for ep in endpoints:
        if not is_digital_output_name(ep.friendly_name):
            return ep
    return endpoints[0] if endpoints else None
