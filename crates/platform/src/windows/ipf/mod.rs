//! CPU package temperature from Intel Dynamic Tuning (Innovation Platform Framework), the Intel
//! service that ships with laptop drivers. Read-only. Unavailable (non-Intel, service missing or
//! stopped) → `None`. Talks to Intel's `ClientApiProxy.dll` directly, doing what Intel's open
//! source client library (github.com/intel/ipf) does: find it, check its signature, load it, then
//! call its `ClientApiR5` C++ object.
mod cxx;
mod locate;

use cxx::{guarded_call, take_string, CxxArg, CxxString};
use std::ffi::c_void;
use std::mem::MaybeUninit;
use std::os::windows::ffi::OsStrExt;
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
};

const PACKAGE_TEMP: &str = "Platform.SOC.Thermal.PackageTemp";
/// Stop asking after this many failures in a row (service stopped, driver update) instead of
/// paying for a failing call every tick.
const GIVE_UP_AFTER: u32 = 5;
/// ClientApi interface revisions Intel's library accepts: 3 (first release) to 6 (current).
const REVISIONS: std::ops::RangeInclusive<u32> = 3..=6;
/// `IClientApiR5` vtable slot of `GetValue`, after the destructor and `GetProperties`.
const GET_VALUE_SLOT: usize = 2;

pub struct IpfReader {
    lib: HMODULE,
    obj: usize,
    destroy: *const c_void,
    failures: u32,
}

// SAFETY: the IPF client is only used from the collector thread.
unsafe impl Send for IpfReader {}

impl Drop for IpfReader {
    fn drop(&mut self) {
        unsafe {
            let _ = guarded_call(self.destroy, self.obj, 0, 0);
            let _ = FreeLibrary(self.lib);
        }
    }
}

fn symbol(lib: HMODULE, name: &[u8]) -> *const c_void {
    unsafe { GetProcAddress(lib, PCSTR(name.as_ptr())) }.map_or(std::ptr::null(), |f| f as *const c_void)
}

impl IpfReader {
    pub fn new() -> Option<Self> {
        let r = Self::open();
        if r.is_none() {
            eprintln!("procwatch: Intel Dynamic Tuning unavailable; no CPU package temperature");
        }
        r
    }

    fn open() -> Option<Self> {
        let path = locate::framework_dir()?.join("ClientApiProxy.dll");
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        // Intel's library loads only a DLL whose own Authenticode signature is valid and chains to
        // a trusted root (WinVerifyTrust, offline, no revocation check); this is the same check,
        // plus the signer must be Intel: any trusted certificate would otherwise do.
        if !super::drivers::signed_by(&wide, "Intel Corporation") {
            return None;
        }
        // Full path, and dependencies only from its own (admin-only DriverStore) folder and
        // System32, never procwatch's folder or PATH.
        let lib = unsafe {
            LoadLibraryExW(PCWSTR(wide.as_ptr()), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32)
        }
        .ok()?;
        let reader = Self::create(lib);
        if reader.is_none() {
            unsafe {
                let _ = FreeLibrary(lib);
            }
        }
        reader
    }

    fn create(lib: HMODULE) -> Option<Self> {
        let create = symbol(lib, b"ClientApiR5Create\0");
        let destroy = symbol(lib, b"ClientApiR5Destroy\0");
        let revision = symbol(lib, b"ClientApiR5Revision\0");
        if create.is_null() || destroy.is_null() || revision.is_null() {
            return None;
        }
        // A debug-CRT DLL would hand back strings from another heap. Drivers before R6 don't
        // export the build type; they are release builds.
        let build_type = symbol(lib, b"GetDllBuildType\0");
        if !build_type.is_null() && unsafe { guarded_call(build_type, 0, 0, 0) }? & (1 << 9) != 0 {
            return None;
        }
        if !REVISIONS.contains(&(unsafe { guarded_call(revision, 0, 0, 0) }? as u32)) {
            return None;
        }
        let config = CxxArg::new("{}");
        let obj = unsafe { guarded_call(create, config.as_ptr() as usize, 0, 0) }?;
        (obj != 0).then_some(Self { lib, obj, destroy, failures: 0 })
    }

    fn value(&mut self, path: &str) -> Option<String> {
        if self.failures >= GIVE_UP_AFTER {
            return None;
        }
        let arg = CxxArg::new(path);
        let mut out = MaybeUninit::<CxxString>::uninit();
        let got = unsafe {
            let vtable = *(self.obj as *const *const *const c_void);
            let get_value = *vtable.add(GET_VALUE_SLOT);
            // Member function returning a class: `this`, then the return slot, then the argument.
            guarded_call(get_value, self.obj, out.as_mut_ptr() as usize, arg.as_ptr() as usize)
        };
        if got.is_none() {
            // Thrown (unknown path, service stopped): the return slot was never filled.
            self.failures += 1;
            return None;
        }
        self.failures = 0;
        let s = unsafe { take_string(out.assume_init_ref()) };
        Some(s.trim_end_matches('\0').trim().to_string())
    }

    pub fn package_temp_c(&mut self) -> Option<f32> {
        // Tenths of a kelvin, like the ACPI counters (TjMax 3732 = 100 °C).
        super::thermal::tenths_kelvin_to_celsius(self.value(PACKAGE_TEMP)?.parse().ok()?)
    }
}
