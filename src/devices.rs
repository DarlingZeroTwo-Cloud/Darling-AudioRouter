//! 枚举 Windows 渲染端点（扬声器 / 耳机 / VB-CABLE Input 等）。

use windows::Win32::Media::Audio::{
    IMMDevice, IMMDeviceCollection, IMMDeviceEnumerator, MMDeviceEnumerator,
    DEVICE_STATE_ACTIVE, eRender,
};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::System::Com::{
    CoInitializeEx, CoCreateInstance, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ,
    StructuredStorage::PropVariantToStringAlloc,
};
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;

#[derive(Clone, Debug)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
}

/// 列出所有处于活动状态的渲染端点（Loopback 源与虚拟声卡播放端都在这里）。
pub fn list_render_devices() -> Vec<AudioDevice> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);

        let enumerator: IMMDeviceEnumerator =
            match CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) {
                Ok(e) => e,
                Err(_) => return Vec::new(),
            };

        let collection: IMMDeviceCollection =
            match enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) {
                Ok(c) => c,
                Err(_) => return Vec::new(),
            };

        let count = collection.GetCount().unwrap_or(0);
        let mut devices = Vec::with_capacity(count as usize);
        for i in 0..count {
            let device: IMMDevice = match collection.Item(i) {
                Ok(d) => d,
                Err(_) => continue,
            };

            let id = match device.GetId() {
                Ok(id) => id,
                Err(_) => continue,
            };
            let id_str = id.to_string().unwrap_or_default();
            let name = friendly_name(&device).unwrap_or_else(|| id_str.clone());
            devices.push(AudioDevice { id: id_str, name });
        }
        devices
    }
}

unsafe fn friendly_name(device: &IMMDevice) -> Option<String> {
    let store: IPropertyStore = device.OpenPropertyStore(STGM_READ).ok()?;
    let pv = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
    let pw = PropVariantToStringAlloc(&pv).ok()?;
    pw.to_string().ok()
}
