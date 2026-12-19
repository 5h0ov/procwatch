//! Whether a GPU is switched off right now. Laptop graphics cards power down completely when idle
//! (NVIDIA Optimus, AMD's equivalent); Windows then keeps answering temperature queries with the
//! last value from before, which looked like a live reading (77 °C long after a game had closed).
//! The device's power state comes from Windows' own record of it, and reading it doesn't wake the
//! card.
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_Locate_DevNodeW,
    CM_GETIDLIST_FILTER_CLASS, CM_GETIDLIST_FILTER_PRESENT, CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_PowerData, DEVPROPTYPE};
use windows::Win32::System::Power::{PowerDeviceD0, CM_POWER_DATA};

/// The display adapter class (GUID_DEVCLASS_DISPLAY).
const DISPLAY_CLASS: &str = "{4d36e968-e325-11ce-bfc1-08002be10318}";

/// Present display devices' instance ids ("PCI\VEN_10DE&DEV_28A1&SUBSYS_...\...").
fn display_devices() -> Vec<String> {
    let filter: Vec<u16> = DISPLAY_CLASS.encode_utf16().chain(Some(0)).collect();
    let flags = CM_GETIDLIST_FILTER_CLASS | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    // SAFETY: a NUL-terminated filter; the buffer is sized by the first call.
    unsafe {
        if CM_Get_Device_ID_List_SizeW(&mut len, PCWSTR(filter.as_ptr()), flags) != CR_SUCCESS || len <= 1 {
            return Vec::new();
        }
        let mut buf = vec![0u16; len as usize];
        if CM_Get_Device_ID_ListW(PCWSTR(filter.as_ptr()), &mut buf, flags) != CR_SUCCESS {
            return Vec::new();
        }
        buf.split(|&c| c == 0).filter(|s| !s.is_empty()).map(String::from_utf16_lossy).collect()
    }
}

/// The instance id of the PCI display device with these ids, if exactly one matches (two cards of
/// the same model can't be told apart this way, so neither gets a power state).
pub fn device_for(vendor: u32, device: u32, subsys: u32) -> Option<String> {
    let key = format!("VEN_{vendor:04X}&DEV_{device:04X}&SUBSYS_{subsys:08X}");
    let mut hits = display_devices().into_iter().filter(|id| id.to_ascii_uppercase().contains(&key));
    let first = hits.next()?;
    hits.next().is_none().then_some(first)
}

/// Whether the device is powered on (D0). `None` when Windows doesn't say.
pub fn is_on(instance: &str) -> Option<bool> {
    let id: Vec<u16> = instance.encode_utf16().chain(Some(0)).collect();
    let mut node = 0u32;
    let mut data = CM_POWER_DATA::default();
    let mut size = std::mem::size_of::<CM_POWER_DATA>() as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: a NUL-terminated id, and a buffer of the property's documented type and size.
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        let r = CM_Get_DevNode_PropertyW(
            node,
            &DEVPKEY_Device_PowerData,
            &mut kind,
            Some(&mut data as *mut CM_POWER_DATA as *mut u8),
            &mut size,
            0,
        );
        (r == CR_SUCCESS).then_some(data.PD_MostRecentPowerState == PowerDeviceD0)
    }
}
