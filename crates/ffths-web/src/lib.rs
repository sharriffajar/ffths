//! Tiny zero-dependency `wasm32-unknown-unknown` bridge for the FF-Theseus
//! Interactive Hull Visualizer.

use std::slice;

use ffths_core::cli::json_escape;
use ffths_core::{
    audit_ffmpeg_args, detect_eliminated_runtimes, ALL_PLANKS, PLANK_COUNT,
    TOTAL_FFMPEG_MAP_COMPONENTS,
};

#[no_mangle]
pub extern "C" fn ffths_web_alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len);
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// # Safety
/// `ptr` must have been allocated by `ffths_web_alloc(len)` and not freed yet.
#[no_mangle]
pub unsafe extern "C" fn ffths_web_dealloc(ptr: *mut u8, len: usize) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let _ = Vec::from_raw_parts(ptr, 0, len);
    }
}

#[no_mangle]
pub extern "C" fn ffths_web_plank_count() -> u32 {
    PLANK_COUNT as u32
}

fn split_command_args(cmd: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    let mut chars = cmd.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) if ch == '\\' => {
                if let Some(next) = chars.next() {
                    cur.push(next);
                }
            }
            Some(_) => cur.push(ch),
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !cur.is_empty() {
                    args.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if !cur.is_empty() {
        args.push(cur);
    }
    args
}

/// Returns a 64-bit bitmask (bit i = 1 if plank i is intercepted by the UTF-8 ffmpeg
/// command string passed in `[ptr..ptr+len]`).
///
/// # Safety
/// `ptr` must be valid for reads of `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn ffths_web_audit_mask(ptr: *const u8, len: usize) -> u64 {
    if ptr.is_null() || len == 0 {
        return 0;
    }
    let bytes = unsafe { slice::from_raw_parts(ptr, len) };
    let Ok(cmd) = std::str::from_utf8(bytes) else {
        return 0;
    };
    let args = split_command_args(cmd);
    let report = audit_ffmpeg_args(&args);
    let mut mask = 0u64;
    for (i, plank) in ALL_PLANKS.iter().enumerate() {
        if i < 64 && report.has_plank(plank.id) {
            mask |= 1u64 << i;
        }
    }
    mask
}

/// Given a 64-bit bitmask of planks switched to Rust, write a JSON summary into `out_ptr`
/// (up to `out_cap` bytes) and return the number of bytes written.
///
/// # Safety
/// `out_ptr` must be valid for writes of `out_cap` bytes.
#[no_mangle]
pub unsafe extern "C" fn ffths_web_score_json(
    mask: u64,
    out_ptr: *mut u8,
    out_cap: usize,
) -> usize {
    if out_ptr.is_null() || out_cap == 0 {
        return 0;
    }
    let mut active = Vec::new();
    for (i, plank) in ALL_PLANKS.iter().enumerate() {
        if i < 64 && (mask & (1u64 << i)) != 0 {
            active.push(plank);
        }
    }
    let runtimes = detect_eliminated_runtimes(&active);
    let pct = (active.len() as f64 / TOTAL_FFMPEG_MAP_COMPONENTS as f64) * 100.0;
    let mut json = format!(
        "{{\"rust_planks\":{},\"total_map\":{},\"pct\":{:.1},\"runtimes\":[",
        active.len(),
        TOTAL_FFMPEG_MAP_COMPONENTS,
        pct
    );
    for (i, rt) in runtimes.iter().enumerate() {
        if i > 0 {
            json.push(',');
        }
        json.push('"');
        json.push_str(&json_escape(rt));
        json.push('"');
    }
    json.push_str("]}");

    let bytes = json.as_bytes();
    if bytes.len() > out_cap {
        return 0;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out_ptr, bytes.len());
    }
    bytes.len()
}
