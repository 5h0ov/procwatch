//! The health log of an NVMe drive inside a USB case. Windows' own query stops at the case's USB
//! chip, which has a command of its own for passing NVMe's through. Only ASMedia's chips
//! (ASM236x) are asked, in the drives listed below, and only for the health log: `COMMAND` is the
//! one thing this file ever sends. Needs administrator rights, as every direct drive command does.
use std::ffi::c_void;
use windows::core::PCWSTR;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_Device_IDW, CM_Get_Device_Interface_ListW, CM_Get_Device_Interface_List_SizeW,
    CM_Get_Device_Interface_PropertyW, CM_Get_Parent, CM_Locate_DevNodeW, CM_GET_DEVICE_INTERFACE_LIST_PRESENT,
    CM_LOCATE_DEVNODE_NORMAL, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{DEVPKEY_Device_InstanceId, DEVPROPTYPE};
use windows::Win32::Storage::IscsiDisc::{
    IOCTL_SCSI_PASS_THROUGH_DIRECT, SCSI_IOCTL_DATA_IN, SCSI_PASS_THROUGH_DIRECT,
};
use windows::Win32::System::Ioctl::{GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER};
use windows::Win32::System::IO::DeviceIoControl;

/// USB vendor and product ids known to hold an ASMedia ASM236x chip that answers `COMMAND`. An
/// unknown command can make some USB drives drop off the bus, so nothing else is asked.
const ASMEDIA: &[(u16, u16)] = &[
    (0x0411, 0x039D), // Buffalo SSD-PSTA/N
    (0x04E8, 0x4001), // Samsung T7
    (0x04E8, 0x61FB), // Samsung T7 Shield
    (0x04E8, 0x61FD), // Samsung T9
    (0x0781, 0x55AE), // SanDisk Extreme
    (0x0B05, 0x1932), // Asus ROG Strix Arion
    (0x0BC2, 0xAA1A), // Seagate FireCuda Gaming SSD
    (0x1058, 0x266E), // WD Elements SE SSD
    (0x174C, 0x2362), // ASMedia's own ids: cases sold under many names
    (0x174C, 0x2364),
];

const LOG: usize = 512;

/// ASMedia's pass-through (0xE6) of NVMe "get log page" (0x02) for page 2, health: byte 3 is the
/// page and byte 7 how many 4-byte words to return, less one.
const COMMAND: [u8; 16] = {
    let mut c = [0u8; 16];
    c[0] = 0xE6;
    c[1] = 0x02;
    c[3] = 0x02;
    c[7] = (LOG / 4 - 1) as u8;
    c
};

/// Whether disk `n` is one of the drives above.
pub fn supported(n: u32) -> bool {
    usb_id(n).is_some_and(|id| ASMEDIA.contains(&id))
}

/// Disk `n`'s health log. Call only for a `supported` disk, as administrator.
pub fn read(n: u32) -> Option<[u8; LOG]> {
    #[repr(C, align(4096))]
    struct Buf([u8; LOG]);
    #[repr(C)]
    struct Request {
        spt: SCSI_PASS_THROUGH_DIRECT,
        sense: [u8; 32],
    }
    // Windows allows direct commands only on a handle opened for reading and writing, even ones
    // that write nothing.
    let h = super::disk::open_for_commands(n)?;
    let mut buf = Buf([0; LOG]);
    let mut req = Request { spt: SCSI_PASS_THROUGH_DIRECT::default(), sense: [0; 32] };
    req.spt.Length = std::mem::size_of::<SCSI_PASS_THROUGH_DIRECT>() as u16;
    req.spt.CdbLength = COMMAND.len() as u8;
    req.spt.SenseInfoLength = req.sense.len() as u8;
    req.spt.SenseInfoOffset = std::mem::offset_of!(Request, sense) as u32;
    req.spt.DataIn = SCSI_IOCTL_DATA_IN as u8;
    req.spt.DataTransferLength = LOG as u32;
    req.spt.TimeOutValue = 3;
    req.spt.DataBuffer = buf.0.as_mut_ptr().cast();
    req.spt.Cdb = COMMAND;
    let size = std::mem::size_of::<Request>() as u32;
    let p = &mut req as *mut Request as *mut c_void;
    let mut got = 0u32;
    // SAFETY: `req` is both input and output, sized as given; the data buffer outlives the call,
    // is as long as DataTransferLength and is aligned for any adapter.
    let ok = unsafe {
        DeviceIoControl(h.0, IOCTL_SCSI_PASS_THROUGH_DIRECT, Some(p), size, Some(p), size, Some(&mut got), None)
    };
    (ok.is_ok() && req.spt.ScsiStatus == 0).then_some(buf.0)
}

/// The USB vendor and product id of the device disk `n` is in: up the device tree from the disk
/// to the first "USB\VID_0781&PID_55AE\...".
fn usb_id(n: u32) -> Option<(u16, u16)> {
    let id = instance(n)?;
    let mut node = 0u32;
    // SAFETY: a NUL-terminated id, and a buffer longer than any device id (200 characters).
    unsafe {
        if CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return None;
        }
        for _ in 0..4 {
            let mut buf = [0u16; 256];
            if CM_Get_Device_IDW(node, &mut buf, 0) != CR_SUCCESS {
                return None;
            }
            let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
            if let Some(ids) = vid_pid(&String::from_utf16_lossy(&buf[..len])) {
                return Some(ids);
            }
            let mut up = 0u32;
            if CM_Get_Parent(&mut up, node, 0) != CR_SUCCESS {
                return None;
            }
            node = up;
        }
    }
    None
}

fn vid_pid(id: &str) -> Option<(u16, u16)> {
    let rest = id.strip_prefix(r"USB\VID_")?;
    let pid = rest.get(4..)?.strip_prefix("&PID_")?;
    Some((u16::from_str_radix(rest.get(..4)?, 16).ok()?, u16::from_str_radix(pid.get(..4)?, 16).ok()?))
}

/// Disk `n`'s device instance id, NUL-terminated: the present disk whose device number is `n`.
fn instance(n: u32) -> Option<Vec<u16>> {
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    let mut len = 0u32;
    let mut list;
    // SAFETY: the buffer is sized by the first call.
    unsafe {
        if CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVINTERFACE_DISK, PCWSTR::null(), flags) != CR_SUCCESS {
            return None;
        }
        list = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(&GUID_DEVINTERFACE_DISK, PCWSTR::null(), &mut list, flags) != CR_SUCCESS {
            return None;
        }
    }
    let path = list.split(|&c| c == 0).filter(|s| !s.is_empty()).find(|s| {
        super::disk::device_number(&String::from_utf16_lossy(s), IOCTL_STORAGE_GET_DEVICE_NUMBER) == Some(n)
    })?;
    let path: Vec<u16> = path.iter().copied().chain([0]).collect();
    let mut out = vec![0u16; 256];
    let mut size = (out.len() * 2) as u32;
    let mut kind = DEVPROPTYPE::default();
    // SAFETY: a NUL-terminated path and a buffer of the size given; the property is a string.
    let r = unsafe {
        CM_Get_Device_Interface_PropertyW(
            PCWSTR(path.as_ptr()),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            Some(out.as_mut_ptr().cast()),
            &mut size,
            0,
        )
    };
    (r == CR_SUCCESS).then_some(out)
}
