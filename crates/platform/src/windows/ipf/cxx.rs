//! Just enough of the MSVC C++ ABI to call Intel's client DLL: its `std::string` layout, and a
//! call wrapper that catches C++ exceptions so none can unwind into Rust (which would abort).
use std::ffi::c_void;

/// MSVC's release `std::string` (x64): 16 bytes of inline text or a heap pointer, then length and
/// capacity. Text up to 15 bytes lives inline; capacity above 15 means the pointer is in use.
#[repr(C)]
pub struct CxxString {
    buf: [u8; 16],
    size: usize,
    cap: usize,
}

const INLINE_CAP: usize = 15;

/// A `std::string` argument the DLL only reads (`const std::string&`), backed by Rust memory.
pub struct CxxArg {
    s: CxxString,
    _heap: Vec<u8>,
}

impl CxxArg {
    pub fn new(text: &str) -> Self {
        let bytes = text.as_bytes();
        let mut s = CxxString { buf: [0; 16], size: bytes.len(), cap: INLINE_CAP };
        let mut heap = Vec::new();
        if bytes.len() <= INLINE_CAP {
            s.buf[..bytes.len()].copy_from_slice(bytes);
        } else {
            // NUL-terminated like every std::string; the Vec never moves after this.
            heap.extend_from_slice(bytes);
            heap.push(0);
            s.buf[..8].copy_from_slice(&(heap.as_ptr() as usize).to_ne_bytes());
            s.cap = bytes.len();
        }
        Self { s, _heap: heap }
    }

    pub fn as_ptr(&self) -> *const CxxString {
        &self.s
    }
}

extern "C" {
    // The DLL uses the shared Universal CRT (api-ms-win-crt-heap → ucrtbase), as Rust does, so a
    // string it allocated is freed with the same `free`.
    fn free(p: *mut c_void);
}

/// Copies out a `std::string` the DLL returned by value, then frees its heap buffer as the DLL's
/// `std::string` destructor would.
///
/// # Safety
/// `s` must be a string the DLL fully constructed.
pub unsafe fn take_string(s: &CxxString) -> String {
    let heap = s.cap > INLINE_CAP;
    let ptr =
        if heap { usize::from_ne_bytes(s.buf[..8].try_into().unwrap()) as *mut u8 } else { s.buf.as_ptr() as *mut u8 };
    if ptr.is_null() || (!heap && s.size > INLINE_CAP) {
        return String::new();
    }
    let text = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(ptr, s.size) }).into_owned();
    if heap {
        // Blocks of 4 KB or more are over-allocated for 32-byte alignment and keep the real
        // allocation's address just before the text (MSVC STL `_Big_allocation_threshold`).
        let real = if s.cap + 1 >= 4096 { unsafe { *(ptr as *const *mut c_void).offset(-1) } } else { ptr.cast() };
        unsafe { free(real) };
    }
    text
}

/// Calls `f(a1, a2, a3)` (Windows x64 convention, so also a C++ member function with `this` in
/// `a1`). `Some(rax)` when it returned; `None` when it threw a C++ exception. The C++ frames it
/// leaves are unwound properly (their destructors run, locks are released); the exception object
/// itself is leaked rather than destroyed, since an `exception_ptr` may still own it. Other
/// faults (access violations) are not caught, just as C++ `catch (...)` with /EHsc doesn't.
///
/// # Safety
/// `f` must be a function taking up to three pointer-sized arguments.
#[cfg(target_arch = "x86_64")]
pub unsafe fn guarded_call(f: *const c_void, a1: usize, a2: usize, a3: usize) -> Option<usize> {
    if f.is_null() {
        return None;
    }
    let mut out = 0usize;
    (unsafe { pw_ipf_guarded_call(f, a1, a2, a3, &mut out) } == 0).then_some(out)
}

#[cfg(not(target_arch = "x86_64"))]
pub unsafe fn guarded_call(_f: *const c_void, _a1: usize, _a2: usize, _a3: usize) -> Option<usize> {
    // Intel's client DLL ships for x64 only.
    None
}

#[cfg(target_arch = "x86_64")]
extern "C" {
    fn pw_ipf_guarded_call(f: *const c_void, a1: usize, a2: usize, a3: usize, out: *mut usize) -> i32;
    static pw_ipf_guarded_landing: u8;
}

// A frame with its own exception handler: this is what a C++ `try` compiles to. On success it
// stores rax in `*out` and returns 0; after a C++ exception `catch_cxx` unwinds to the landing
// label with rax = 1. The stack stays 16-byte aligned for the callee, with its 32-byte home area.
#[cfg(target_arch = "x86_64")]
std::arch::global_asm!(
    ".text",
    ".p2align 4",
    ".def pw_ipf_guarded_call; .scl 2; .type 32; .endef",
    ".globl pw_ipf_guarded_call",
    ".globl pw_ipf_guarded_landing",
    "pw_ipf_guarded_call:",
    ".seh_proc pw_ipf_guarded_call",
    ".seh_handler {handler}, @except",
    "sub rsp, 40",
    ".seh_stackalloc 40",
    ".seh_endprologue",
    "mov rax, rcx",
    "mov rcx, rdx",
    "mov rdx, r8",
    "mov r8, r9",
    "call rax",
    // The fifth argument (`out`) sits above the return address and the caller's home area.
    "mov rcx, [rsp + 80]",
    "mov [rcx], rax",
    "xor eax, eax",
    "pw_ipf_guarded_landing:",
    "add rsp, 40",
    "ret",
    ".seh_endproc",
    handler = sym catch_cxx,
);

/// The exception code MSVC's `throw` raises ("msc" in ASCII).
#[cfg(target_arch = "x86_64")]
const CXX_EXCEPTION: u32 = 0xE06D_7363;

#[cfg(target_arch = "x86_64")]
unsafe extern "system" fn catch_cxx(
    record: *mut windows::Win32::System::Diagnostics::Debug::EXCEPTION_RECORD,
    frame: *mut c_void,
    context: *mut windows::Win32::System::Diagnostics::Debug::CONTEXT,
    dispatcher: *mut windows::Win32::System::Diagnostics::Debug::DISPATCHER_CONTEXT,
) -> windows::Win32::System::Kernel::EXCEPTION_DISPOSITION {
    use windows::Win32::System::Kernel::ExceptionContinueSearch;
    // Unwinding (including the unwind this handler starts) passes through untouched.
    const UNWINDING: u32 = 0x2 | 0x4 | 0x20 | 0x40;
    let rec = unsafe { &*record };
    if rec.ExceptionFlags & UNWINDING != 0 || rec.ExceptionCode.0 as u32 != CXX_EXCEPTION {
        return ExceptionContinueSearch;
    }
    // Runs the C++ frames' cleanup between the throw and this frame, then resumes at the landing
    // label on this frame's stack. Does not return.
    unsafe {
        windows::Win32::System::Diagnostics::Debug::RtlUnwindEx(
            Some(frame),
            Some(&pw_ipf_guarded_landing as *const u8 as *const c_void),
            Some(record),
            // The value rax holds at the landing label: "threw".
            std::ptr::without_provenance(1),
            context,
            Some((*dispatcher).HistoryTable),
        );
    }
    ExceptionContinueSearch
}
