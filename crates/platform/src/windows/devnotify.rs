//! "A device of this kind came or went": Windows' device-interface notifications, turned into a
//! flag a reader checks each tick. Lets lists that are slow to build (GPUs) refresh at once when
//! hardware changes (a driver installing or updating removes and re-adds the GPU) instead of on a
//! fixed timer.
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::GUID;
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Register_Notification, CM_NOTIFY_ACTION, CM_NOTIFY_EVENT_DATA, CM_NOTIFY_FILTER,
    CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE, HCMNOTIFICATION,
};

/// Display adapters (GUID_DEVINTERFACE_DISPLAY_ADAPTER).
pub const DISPLAY_ADAPTER: GUID = GUID::from_u128(0x5b45201d_f2f2_4f3b_85bb_30ff1f953599);

/// A flag set whenever a device with interface `class` arrives or leaves. Register once (at first
/// use) and keep the returned flag; `take` reads and clears it.
pub struct Watch(&'static AtomicBool);

impl Watch {
    pub fn new(class: GUID) -> Self {
        let flag: &'static AtomicBool = Box::leak(Box::new(AtomicBool::new(false)));
        unsafe extern "system" fn on_change(
            _h: HCMNOTIFICATION,
            ctx: *const core::ffi::c_void,
            _action: CM_NOTIFY_ACTION,
            _data: *const CM_NOTIFY_EVENT_DATA,
            _size: u32,
        ) -> u32 {
            // SAFETY: `ctx` is the leaked flag passed at registration; it lives for the process.
            unsafe { &*(ctx as *const AtomicBool) }.store(true, Ordering::Relaxed);
            0
        }
        let mut filter = CM_NOTIFY_FILTER {
            cbSize: std::mem::size_of::<CM_NOTIFY_FILTER>() as u32,
            FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
            ..Default::default()
        };
        filter.u.DeviceInterface.ClassGuid = class;
        let mut handle = HCMNOTIFICATION::default();
        // SAFETY: a valid filter, a callback that only sets the flag, and a context that outlives
        // the registration (it's never unregistered: wanted until procwatch exits). If it fails,
        // the flag simply never sets and the reader's own timer still refreshes.
        unsafe {
            let _ = CM_Register_Notification(
                &filter,
                Some(flag as *const AtomicBool as *const _),
                Some(on_change),
                &mut handle,
            );
        }
        Self(flag)
    }

    /// Whether a device came or went since the last call.
    pub fn take(&self) -> bool {
        self.0.swap(false, Ordering::Relaxed)
    }
}
