//! Laptop fan speeds. Windows has no fan API, so each laptop maker's own firmware interface is
//! tried in turn; none is chosen by brand name, only by whether the interface exists on this PC.
//!
//! - HP (Victus, OMEN): the BIOS WMI interface OMEN Gaming Hub uses. Only the read-only "fan
//!   count" and "fan level" queries are ever sent. Windows allows it to administrators only.
use procwatch_core::hardware::{Sensor, SensorKind};
use std::mem::ManuallyDrop;
use windows::core::{IUnknown, Interface, BSTR, PCWSTR};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, EOAC_NONE,
    RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayCreateVector, SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_ARRAY, VT_I4, VT_UI1, VT_UNKNOWN,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_E_ACCESS_DENIED, WBEM_FLAG_RETURN_WBEM_COMPLETE,
};

/// What a fan source can say.
pub enum Fans {
    /// Speeds in RPM, labelled.
    Read(Vec<Sensor>),
    /// The interface is here, but Windows only lets administrators use it.
    NeedsAdmin,
    /// Not on this PC.
    Absent,
}

pub struct FanReader {
    hp: Option<HpBios>,
    /// The answer when there is nothing to read (absent, or needs admin): asked once, since
    /// neither changes while procwatch runs.
    settled: Option<bool>,
}

// The WMI connection is opened lazily on the collector thread (COM multithreaded apartment, where
// these objects may be used from any thread) and only ever used there.
unsafe impl Send for FanReader {}

impl FanReader {
    pub fn new() -> Self {
        Self { hp: None, settled: None }
    }

    pub fn sample(&mut self) -> Fans {
        match self.settled {
            Some(true) => return Fans::NeedsAdmin,
            Some(false) => return Fans::Absent,
            None => {}
        }
        if self.hp.is_none() {
            match HpBios::open() {
                Ok(h) => self.hp = Some(h),
                Err(e) => {
                    self.settled = Some(e == Why::Denied);
                    return self.sample();
                }
            }
        }
        let hp = self.hp.as_ref().unwrap();
        match hp.levels() {
            Ok(v) => Fans::Read(v),
            Err(e) => {
                self.hp = None;
                self.settled = Some(e == Why::Denied);
                self.sample()
            }
        }
    }
}

#[derive(PartialEq)]
enum Why {
    Denied,
    Absent,
}

fn why(e: windows::core::Error) -> Why {
    if e.code().0 == WBEM_E_ACCESS_DENIED.0 || e.code() == windows::Win32::Foundation::E_ACCESSDENIED {
        Why::Denied
    } else {
        Why::Absent
    }
}

struct HpBios {
    svc: IWbemServices,
    /// The BIOS object's path, e.g. `hpqBIntM.InstanceName="ACPI\\PNP0C14\\0_0"`.
    path: BSTR,
    /// The method's parameter and request classes, looked up once: each reading only fills in
    /// copies of them (the lookups cost more than the query itself).
    params_class: IWbemClassObject,
    request_class: IWbemClassObject,
    /// Per fan: sensor id, name, and top speed from the BIOS's fan curve (if it has one).
    fans: Vec<(&'static str, &'static str, Option<f32>)>,
}

/// HP's request: signature "SECU", the gaming-laptop command set, a query type, 4 data bytes.
/// Every query here only reads (OmenMon's list: github.com/OmenMon/OmenMon, Hardware/BiosCtl.cs).
const SIGN: [u8; 4] = *b"SECU";
const COMMAND: i32 = 0x20008;
const FAN_COUNT: i32 = 0x10;
const FAN_TYPE: i32 = 0x2C;
const FAN_LEVEL: i32 = 0x2D;
const FAN_TABLE: i32 = 0x2F;

/// A fan's id and name from its type nibble (OmenMon's FanType). Fan 1 is the CPU fan and fan 2
/// the GPU fan when the BIOS leaves the type out (some models report fan 2 as "none").
fn fan_name(kind: u8, index: usize) -> (&'static str, &'static str) {
    use procwatch_core::hardware::{FAN_CPU, FAN_GPU};
    match (kind, index) {
        (1, _) | (0, 0) => (FAN_CPU, "CPU fan"),
        (2, _) | (0, 1) => (FAN_GPU, "GPU fan"),
        (3, _) => ("fan:exhaust", "Exhaust fan"),
        (4, _) => ("fan:pump", "Pump"),
        (5, _) => ("fan:intake", "Intake fan"),
        _ => (if index == 0 { "fan:1" } else { "fan:2" }, if index == 0 { "Fan 1" } else { "Fan 2" }),
    }
}

/// Each fan's fastest step in the BIOS's own fan curve, when the curve is really there: a count
/// matching the fans, 1–14 steps, and a sensible top speed. Many models return an
/// empty table; then the dial learns the fastest speed seen instead.
fn table_max(t: &[u8], fans: usize) -> Vec<Option<f32>> {
    let (count, steps) = (t.first().copied().unwrap_or(0) as usize, t.get(1).copied().unwrap_or(0) as usize);
    if count != fans || !(1..=14).contains(&steps) || t.len() < 2 + 3 * steps {
        return vec![None; fans];
    }
    (0..fans)
        .map(|f| {
            let top = (0..steps).map(|s| t[2 + 3 * s + f]).max().unwrap_or(0) as f32 * 100.0;
            (1000.0..=10_000.0).contains(&top).then_some(top)
        })
        .collect()
}

impl HpBios {
    fn open() -> Result<Self, Why> {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let loc: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).map_err(why)?;
            let svc = loc
                .ConnectServer(
                    &BSTR::from(r"ROOT\WMI"),
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    &BSTR::new(),
                    None,
                )
                .map_err(why)?;
            CoSetProxyBlanket(
                &svc,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .map_err(why)?;
            // The class must exist (only on HP machines with this BIOS interface).
            let mut bios = None;
            svc.GetObject(&BSTR::from("hpqBIntM"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut bios), None)
                .map_err(why)?;
            let bios: IWbemClassObject = bios.ok_or(Why::Absent)?;
            let mut in_sig = None;
            bios.GetMethod(windows::core::w!("hpqBIOSInt128"), 0, &mut in_sig, std::ptr::null_mut()).map_err(why)?;
            let mut request = None;
            svc.GetObject(&BSTR::from("hpqBDataIn"), WBEM_FLAG_RETURN_WBEM_COMPLETE, None, Some(&mut request), None)
                .map_err(why)?;
            let path = BSTR::from(r#"hpqBIntM.InstanceName="ACPI\\PNP0C14\\0_0""#);
            let mut me = Self {
                svc,
                path,
                params_class: in_sig.ok_or(Why::Absent)?,
                request_class: request.ok_or(Why::Absent)?,
                fans: Vec::new(),
            };
            let count = me.ask(FAN_COUNT).map_err(why)?;
            let n = (*count.first().ok_or(Why::Absent)? as usize).min(2);
            if n == 0 {
                return Err(Why::Absent);
            }
            // Names and top speeds are asked once; older BIOSes without them still give speeds.
            let kinds = me.ask(FAN_TYPE).ok().and_then(|d| d.first().copied()).unwrap_or(0);
            let tops = me.ask(FAN_TABLE).map(|t| table_max(&t, n)).unwrap_or_else(|_| vec![None; n]);
            me.fans = (0..n)
                .map(|i| {
                    let (id, name) = fan_name((kinds >> (4 * i)) & 0x0F, i);
                    (id, name, tops[i])
                })
                .collect();
            Ok(me)
        }
    }

    fn levels(&self) -> Result<Vec<Sensor>, Why> {
        let data = unsafe { self.ask(FAN_LEVEL) }.map_err(why)?;
        Ok(data
            .iter()
            .zip(&self.fans)
            .map(|(&level, &(id, name, max))| Sensor {
                id: id.into(),
                label: name.into(),
                source: "HP BIOS",
                kind: SensorKind::Rpm,
                // The BIOS counts in hundreds of RPM.
                value: Some(level as f32 * 100.0),
                max,
                // Not a tachometer count: the speed the laptop's cooling profile has set, so it
                // holds still within a temperature band. Said where it's shown.
                note: Some(
                    "The speed this laptop's cooling profile sets for the fan, as its firmware \
                     reports it: in steps of 100 RPM, changing when temperatures move it to another \
                     step. The same figure the maker's own tools show.",
                ),
            })
            .collect())
    }

    /// One read-only query; returns the reply's data bytes.
    unsafe fn ask(&self, kind: i32) -> windows::core::Result<Vec<u8>> {
        unsafe {
            let params = self.params_class.SpawnInstance(0)?;
            let req = self.request_class.SpawnInstance(0)?;
            req.Put(windows::core::w!("Sign"), 0, &bytes(&SIGN), 0)?;
            req.Put(windows::core::w!("Command"), 0, &int(COMMAND), 0)?;
            req.Put(windows::core::w!("CommandType"), 0, &int(kind), 0)?;
            req.Put(windows::core::w!("Size"), 0, &int(4), 0)?;
            req.Put(windows::core::w!("hpqBData"), 0, &bytes(&[0; 4]), 0)?;
            params.Put(windows::core::w!("InData"), 0, &object(req.cast()?), 0)?;
            let mut out = None;
            self.svc.ExecMethod(
                &self.path,
                &BSTR::from("hpqBIOSInt128"),
                WBEM_FLAG_RETURN_WBEM_COMPLETE,
                None,
                &params,
                Some(&mut out),
                None,
            )?;
            let mut v = VARIANT::default();
            out.ok_or_else(missing)?.Get(windows::core::w!("OutData"), 0, &mut v, None, None)?;
            let reply: IWbemClassObject = IUnknown::try_from(&v)?.cast()?;
            let mut code = VARIANT::default();
            reply.Get(windows::core::w!("rwReturnCode"), 0, &mut code, None, None)?;
            if i32::try_from(&code).unwrap_or(-1) != 0 {
                return Err(windows::Win32::Foundation::E_FAIL.into());
            }
            let mut data = VARIANT::default();
            reply.Get(windows::core::w!("Data"), 0, &mut data, None, None)?;
            Ok(read_bytes(&data))
        }
    }
}

/// A WMI call that succeeded but handed back nothing.
fn missing() -> windows::core::Error {
    windows::Win32::Foundation::E_FAIL.into()
}

fn variant(vt: VARENUM, value: VARIANT_0_0_0) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: value,
            }),
        },
    }
}

fn int(v: i32) -> VARIANT {
    variant(VT_I4, VARIANT_0_0_0 { lVal: v })
}

/// An embedded object (the request inside the method's parameters). The VARIANT owns it.
fn object(o: IUnknown) -> VARIANT {
    variant(VT_UNKNOWN, VARIANT_0_0_0 { punkVal: ManuallyDrop::new(Some(o)) })
}

/// A byte array; the VARIANT owns (and frees) it.
fn bytes(b: &[u8]) -> VARIANT {
    unsafe {
        let sa = SafeArrayCreateVector(VT_UI1, 0, b.len() as u32);
        let mut p = std::ptr::null_mut();
        if !sa.is_null() && SafeArrayAccessData(sa, &mut p).is_ok() {
            std::ptr::copy_nonoverlapping(b.as_ptr(), p as *mut u8, b.len());
            let _ = SafeArrayUnaccessData(sa);
        }
        variant(VARENUM(VT_ARRAY.0 | VT_UI1.0), VARIANT_0_0_0 { parray: sa })
    }
}

fn read_bytes(v: &VARIANT) -> Vec<u8> {
    unsafe {
        let inner = &v.Anonymous.Anonymous;
        if inner.vt.0 != VT_ARRAY.0 | VT_UI1.0 {
            return Vec::new();
        }
        let sa: *mut SAFEARRAY = inner.Anonymous.parray;
        let Ok(hi) = SafeArrayGetUBound(sa, 1) else { return Vec::new() };
        let mut p = std::ptr::null_mut();
        if SafeArrayAccessData(sa, &mut p).is_err() {
            return Vec::new();
        }
        let out = std::slice::from_raw_parts(p as *const u8, (hi + 1).max(0) as usize).to_vec();
        let _ = SafeArrayUnaccessData(sa);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::table_max;

    // Some HP laptop BIOSes answer the fan-table query with this almost empty reply. Read as a
    // table it would claim one fan with a 2,400 RPM top, pinning a 5,000 RPM fan's dial at red.
    #[test]
    fn empty_fan_table_gives_no_maximum() {
        let mut reply = vec![0u8; 128];
        reply[..3].copy_from_slice(&[1, 12, 24]);
        assert_eq!(table_max(&reply, 2), vec![None, None]);
    }

    // A real table: 2 fans, 3 steps of (fan 1, fan 2, temperature). Catches reading the wrong
    // offsets or units (hundreds of RPM), which would give each dial the wrong top.
    #[test]
    fn real_table_gives_each_fans_top() {
        let t = [2, 3, 20, 22, 50, 40, 42, 70, 55, 57, 85];
        assert_eq!(table_max(&t, 2), vec![Some(5500.0), Some(5700.0)]);
    }
}
