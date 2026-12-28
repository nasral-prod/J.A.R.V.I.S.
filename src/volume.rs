//! РўРѕС‡РЅРѕРµ СѓРїСЂР°РІР»РµРЅРёРµ СЃРёСЃС‚РµРјРЅРѕР№ РіСЂРѕРјРєРѕСЃС‚СЊСЋ Windows С‡РµСЂРµР· Core Audio (IAudioEndpointVolume).

use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoInitializeEx, CoCreateInstance,
};

fn endpoint() -> Option<IAudioEndpointVolume> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let ep: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        Some(ep)
    }
}

/// РўРµРєСѓС‰Р°СЏ РіСЂРѕРјРєРѕСЃС‚СЊ (0вЂ“100) Рё С„Р»Р°Рі В«Р·РІСѓРє РІС‹РєР»СЋС‡РµРЅВ».
pub fn get() -> Option<(u8, bool)> {
    let ep = endpoint()?;
    unsafe {
        let level = ep.GetMasterVolumeLevelScalar().ok()?;
        let muted = ep.GetMute().ok()?.as_bool();
        Some(((level * 100.0).round().clamp(0.0, 100.0) as u8, muted))
    }
}

pub fn set_percent(percent: u8) -> bool {
    let Some(ep) = endpoint() else {
        return false;
    };
    let level = (percent.min(100) as f32) / 100.0;
    unsafe {
        if ep
            .SetMasterVolumeLevelScalar(level, std::ptr::null())
            .is_err()
        {
            return false;
        }
        // РџСЂРё РёР·РјРµРЅРµРЅРёРё РіСЂРѕРјРєРѕСЃС‚Рё СЃРЅРёРјР°РµРј mute, РµСЃР»Рё РѕРЅ Р±С‹Р» РІРєР»СЋС‡С‘РЅ.
        let _ = ep.SetMute(false, std::ptr::null());
    }
    true
}

pub fn set_muted(mute: bool) -> bool {
    let Some(ep) = endpoint() else {
        return false;
    };
    unsafe { ep.SetMute(mute, std::ptr::null()).is_ok() }
}

/// РњРµРЅСЏРµС‚ РіСЂРѕРјРєРѕСЃС‚СЊ РЅР° `delta` РїСЂРѕС†РµРЅС‚РЅС‹С… РїСѓРЅРєС‚РѕРІ, РІРѕР·РІСЂР°С‰Р°РµС‚ РЅРѕРІРѕРµ Р·РЅР°С‡РµРЅРёРµ.
pub fn step(delta: i16) -> Option<u8> {
    let (current, _) = get()?;
    let next = (current as i16 + delta).clamp(0, 100) as u8;
    if set_percent(next) {
        Some(next)
    } else {
        None
    }
}

