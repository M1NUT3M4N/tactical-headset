"""Cycle-free Windows Core Audio endpoint helper (pure playback device detection & volume reading).

Every COM interface pointer is released deterministically on the calling thread so Python's
cyclic garbage collector never calls IUnknown::Release() across COM apartments.
Zero per-app session enumeration and zero automatic per-app endpoint switching.
"""

from __future__ import annotations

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


def is_vbcable_name(name: str) -> bool:
    low = (name or "").lower()
    return "vb-audio" in low or "cable input" in low or "cable output" in low or "cable in " in low


def is_vbcable_stereo_input(name: str) -> bool:
    low = (name or "").lower()
    if "16ch" in low or "16 ch" in low:
        return False
    return ("vb-audio" in low and "cable" in low and "output" not in low) or "cable input" in low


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


def set_endpoint_volume_scalar(endpoint_id: str, scalar: float) -> bool:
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
        ep_vol.SetMasterVolumeLevelScalar(clamped, None)
        return True
    except Exception:
        return False
    finally:
        ep_vol = None
        iface = None
        raw_dev = None
        enumerator = None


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


def find_preferred_real_headset() -> Optional[EndpointInfo]:
    current = get_default_playback_endpoint()
    if current and not current.is_vbcable:
        return current
    for ep in list_active_playback_endpoints():
        if not ep.is_vbcable:
            return ep
    return None
