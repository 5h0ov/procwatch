//! Finds Intel's IPF install folder the way Intel's client library does: the software device that
//! exposes the IPF interface records its DriverStore folder as `InstallDir` on that interface.
use std::path::PathBuf;
use windows::core::{w, GUID, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_ID_ListW, CM_Get_Device_ID_List_SizeW, CM_Get_Device_Interface_ListW,
    CM_Get_Device_Interface_List_SizeW, CM_Open_Device_Interface_Key_ExW, RegDisposition_OpenExisting,
    CM_GETIDLIST_FILTER_ENUMERATOR, CM_GETIDLIST_FILTER_PRESENT, CM_GET_DEVICE_INTERFACE_LIST_ALL_DEVICES, CR_SUCCESS,
};
use windows::Win32::System::Registry::{RegCloseKey, RegQueryValueExW, HKEY};

/// The IPF Extensible Framework software device interface.
const IPF_EF_INTERFACE: GUID = GUID::from_u128(0x9dd57132_5929_476a_8ccb_9d42b1e4abed);
const GENERIC_READ: u32 = 0x8000_0000;

/// Splits a double-NUL-terminated wide string list.
fn split_multi(buf: &[u16]) -> Vec<&[u16]> {
    buf.split(|&c| c == 0).take_while(|s| !s.is_empty()).collect()
}

/// The DriverStore folder holding `ClientApiProxy.dll`, or `None` when IPF isn't installed.
pub fn framework_dir() -> Option<PathBuf> {
    let filter = w!("SWD");
    let flags = CM_GETIDLIST_FILTER_ENUMERATOR | CM_GETIDLIST_FILTER_PRESENT;
    let mut len = 0u32;
    if unsafe { CM_Get_Device_ID_List_SizeW(&mut len, filter, flags) } != CR_SUCCESS || len == 0 {
        return None;
    }
    let mut ids = vec![0u16; len as usize];
    if unsafe { CM_Get_Device_ID_ListW(filter, &mut ids, flags) } != CR_SUCCESS {
        return None;
    }
    split_multi(&ids).into_iter().find_map(|id| {
        let id: Vec<u16> = id.iter().copied().chain([0]).collect();
        install_dir(PCWSTR(id.as_ptr()))
    })
}

/// `InstallDir` of the device's first IPF interface, if it exposes one.
fn install_dir(device: PCWSTR) -> Option<PathBuf> {
    let mut len = 0u32;
    let all = CM_GET_DEVICE_INTERFACE_LIST_ALL_DEVICES;
    if unsafe { CM_Get_Device_Interface_List_SizeW(&mut len, &IPF_EF_INTERFACE, device, all) } != CR_SUCCESS || len <= 1
    {
        return None;
    }
    let mut list = vec![0u16; len as usize];
    if unsafe { CM_Get_Device_Interface_ListW(&IPF_EF_INTERFACE, device, &mut list, all) } != CR_SUCCESS {
        return None;
    }
    let mut key = HKEY::default();
    let opened = unsafe {
        CM_Open_Device_Interface_Key_ExW(
            PCWSTR(list.as_ptr()),
            GENERIC_READ,
            RegDisposition_OpenExisting,
            &mut key,
            0,
            None,
        )
    };
    if opened != CR_SUCCESS {
        return None;
    }
    let mut buf = [0u16; 260];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let read =
        unsafe { RegQueryValueExW(key, w!("InstallDir"), None, None, Some(buf.as_mut_ptr().cast()), Some(&mut bytes)) };
    unsafe {
        let _ = RegCloseKey(key);
    }
    if read.is_err() {
        return None;
    }
    let chars = (bytes as usize / 2).min(buf.len());
    let end = buf[..chars].iter().position(|&c| c == 0).unwrap_or(chars);
    (end > 0).then(|| PathBuf::from(String::from_utf16_lossy(&buf[..end])))
}
