//! Lazy per-process non-loopback network rate sampler using Microsoft-Windows-TCPIP ETW.
//! Runs ONLY while the Monitor process list is open and sorted by Network.
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::Instant;
use windows::core::{GUID, PWSTR};
use windows::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS};
use windows::Win32::System::Diagnostics::Etw::*;

const TCPIP_PROVIDER: GUID = GUID::from_u128(0x2F07E2EE_15DB_40F1_90EF_9D7BA282188A);
const TCPIP_DATA1: u32 = 0x2F07E2EE;
const ENABLE_KEYWORDS: u64 = 0x0000_0007_0000_0486;
const CAPTURE_KEYWORDS: u64 = 0x0000_0004_0000_0484;
const EVENT_IDS: [u16; 8] = [1017, 1033, 1038, 1074, 1159, 1169, 1170, 1300];
const CAPTURE_IDS: [u16; 1] = [1300];
const MAX_TCBS: usize = 16_384;
const MAX_PIDS: usize = 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProcNetState {
    Inactive,
    Waiting,
    Active,
    AccessDenied,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProcNetRate {
    pub pid: u32,
    pub down_bps: f64,
    pub up_bps: f64,
}

struct Shared {
    wanted: bool,
    tcbs: HashMap<u64, (u32, bool)>,
    totals: HashMap<u32, (u64, u64)>,
}

static SHARED: OnceLock<Arc<Mutex<Shared>>> = OnceLock::new();

fn shared() -> &'static Arc<Mutex<Shared>> {
    SHARED.get_or_init(|| Arc::new(Mutex::new(Shared { wanted: false, tcbs: HashMap::new(), totals: HashMap::new() })))
}

fn is_loopback(bytes: &[u8], off: &mut usize) -> Option<bool> {
    if *off + 2 > bytes.len() {
        return None;
    }
    let family = u16::from_le_bytes([bytes[*off], bytes[*off + 1]]);
    match family {
        2 => {
            if *off + 16 > bytes.len() {
                return None;
            }
            let b0 = bytes[*off + 4];
            *off += 16;
            Some(b0 == 127 || b0 == 0)
        }
        23 => {
            if *off + 28 > bytes.len() {
                return None;
            }
            let addr = &bytes[*off + 8..*off + 24];
            let loop_v6 = addr[..15].iter().all(|&b| b == 0) && addr[15] == 1;
            let unspec = addr.iter().all(|&b| b == 0);
            *off += 28;
            Some(loop_v6 || unspec)
        }
        _ => None,
    }
}

fn read_ptr(data: &[u8], off: usize, ptr_size: usize) -> Option<u64> {
    if ptr_size == 8 && off + 8 <= data.len() {
        Some(u64::from_le_bytes(data[off..off + 8].try_into().ok()?))
    } else if ptr_size == 4 && off + 4 <= data.len() {
        Some(u32::from_le_bytes(data[off..off + 4].try_into().ok()?) as u64)
    } else {
        None
    }
}

fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(off..off + 4)?.try_into().ok()?))
}

unsafe extern "system" fn on_event(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    let rec = unsafe { &*record };
    if rec.EventHeader.ProviderId.data1 != TCPIP_DATA1 {
        return;
    }
    let id = rec.EventHeader.EventDescriptor.Id;
    let len = rec.UserDataLength as usize;
    if rec.UserData.is_null() || len < 12 {
        return;
    }
    let data = unsafe { std::slice::from_raw_parts(rec.UserData as *const u8, len) };
    let ptr_size = if rec.EventHeader.Flags & EVENT_HEADER_FLAG_64_BIT_HEADER as u16 != 0 { 8 } else { 4 };

    let Ok(mut st) = shared().lock() else { return };
    if !st.wanted {
        return;
    }

    match id {
        1074 => {
            if let (Some(tcb), Some(bytes)) = (read_ptr(data, 0, ptr_size), read_u32(data, ptr_size)) {
                if bytes > 0 {
                    if let Some(&(pid, false)) = st.tcbs.get(&tcb) {
                        add_total(&mut st.totals, pid, bytes as u64, 0);
                    }
                }
            }
        }
        1159 => {
            if let Some(tcb) = read_ptr(data, 0, ptr_size) {
                let mut off = ptr_size;
                while off + 1 < len && (data[off] != 0 || data[off + 1] != 0) {
                    off += 2;
                }
                off += 2;
                if let Some(bytes) = read_u32(data, off) {
                    if bytes > 0 {
                        if let Some(&(pid, false)) = st.tcbs.get(&tcb) {
                            add_total(&mut st.totals, pid, 0, bytes as u64);
                        }
                    }
                }
            }
        }
        1169 | 1170 => {
            let mut off = ptr_size + 4;
            let Some(bytes) = read_u32(data, off) else { return };
            if bytes == 0 {
                return;
            }
            off += 4;
            let (Some(l1), Some(l2)) = (is_loopback(data, &mut off), is_loopback(data, &mut off)) else { return };
            if l1 || l2 {
                return;
            }
            if let Some(pid) = read_u32(data, off) {
                if pid > 0 {
                    if id == 1170 {
                        add_total(&mut st.totals, pid, bytes as u64, 0);
                    } else {
                        add_total(&mut st.totals, pid, 0, bytes as u64);
                    }
                }
            }
        }
        1300 => {
            let Some(tcb) = read_ptr(data, 0, ptr_size) else { return };
            let mut off = ptr_size;
            let (Some(l1), Some(l2)) = (is_loopback(data, &mut off), is_loopback(data, &mut off)) else { return };
            if let Some(pid) = read_u32(data, off + 4) {
                if pid > 0 {
                    if st.tcbs.len() >= MAX_TCBS && !st.tcbs.contains_key(&tcb) {
                        st.tcbs.clear();
                    }
                    st.tcbs.insert(tcb, (pid, l1 || l2));
                }
            }
        }
        1017 | 1033 => {
            let mut off = 0;
            let (Some(l1), Some(l2)) = (is_loopback(data, &mut off), is_loopback(data, &mut off)) else { return };
            let (Some(status), Some(pid), Some(tcb)) = (read_u32(data, off), read_u32(data, off + 4), read_ptr(data, off + 12, ptr_size)) else { return };
            if status == 0 && pid > 0 {
                if st.tcbs.len() >= MAX_TCBS && !st.tcbs.contains_key(&tcb) {
                    st.tcbs.clear();
                }
                st.tcbs.insert(tcb, (pid, l1 || l2));
            }
        }
        1038 => {
            let mut off = 0;
            let (Some(_), Some(_)) = (is_loopback(data, &mut off), is_loopback(data, &mut off)) else { return };
            if let Some(tcb) = read_ptr(data, off + 12, ptr_size) {
                st.tcbs.remove(&tcb);
            }
        }
        _ => {}
    }
}

fn add_total(totals: &mut HashMap<u32, (u64, u64)>, pid: u32, down: u64, up: u64) {
    if let Some(entry) = totals.get_mut(&pid) {
        entry.0 = entry.0.saturating_add(down);
        entry.1 = entry.1.saturating_add(up);
    } else if totals.len() < MAX_PIDS {
        totals.insert(pid, (down, up));
    }
}

pub struct Sampler {
    session_name: String,
    session_handle: CONTROLTRACE_HANDLE,
    trace_handle: PROCESSTRACE_HANDLE,
    reader: Option<JoinHandle<()>>,
    state: ProcNetState,
    last_sample: Option<Instant>,
    rates: HashMap<u32, (f64, f64)>,
}

impl Default for Sampler {
    fn default() -> Self {
        Self {
            session_name: format!("LumaDeck Net {}", std::process::id()),
            session_handle: CONTROLTRACE_HANDLE::default(),
            trace_handle: PROCESSTRACE_HANDLE { Value: u64::MAX },
            reader: None,
            state: ProcNetState::Inactive,
            last_sample: None,
            rates: HashMap::new(),
        }
    }
}

impl Drop for Sampler {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Sampler {
    pub fn state(&self) -> ProcNetState {
        self.state
    }

    pub fn set_wanted(&mut self, on: bool) {
        if let Ok(mut st) = shared().lock() {
            if st.wanted == on {
                return;
            }
            st.wanted = on;
            if !on {
                st.totals.clear();
                st.tcbs.clear();
            }
        }
        if !on {
            self.stop();
            self.state = ProcNetState::Inactive;
            self.rates.clear();
            self.last_sample = None;
            return;
        }
        self.start();
    }

    fn props_buf(&self) -> Vec<u8> {
        let name_units = self.session_name.len() + 1;
        let total = size_of::<EVENT_TRACE_PROPERTIES>() + name_units * 2 + 128;
        let mut buf = vec![0u8; total];
        let p = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        unsafe {
            (*p).Wnode.BufferSize = total as u32;
            (*p).Wnode.Flags = WNODE_FLAG_TRACED_GUID;
            (*p).Wnode.ClientContext = 1;
            (*p).LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
            (*p).BufferSize = 64;
            (*p).MinimumBuffers = 2;
            (*p).MaximumBuffers = 16;
            (*p).FlushTimer = 1;
            (*p).LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        }
        buf
    }

    fn enable_ids(&self, keywords: u64, ids: &[u16], control_code: u32) -> u32 {
        let mut filter_buf = vec![0u8; 4 + ids.len() * 2];
        filter_buf[0] = 1; // FilterIn
        let count_bytes = (ids.len() as u16).to_le_bytes();
        filter_buf[2] = count_bytes[0];
        filter_buf[3] = count_bytes[1];
        for (i, &id) in ids.iter().enumerate() {
            let b = id.to_le_bytes();
            filter_buf[4 + i * 2] = b[0];
            filter_buf[4 + i * 2 + 1] = b[1];
        }
        let desc = EVENT_FILTER_DESCRIPTOR {
            Ptr: filter_buf.as_ptr() as u64,
            Size: filter_buf.len() as u32,
            Type: 0x8000_0200, // EVENT_FILTER_TYPE_EVENT_ID
        };
        let params = ENABLE_TRACE_PARAMETERS {
            Version: ENABLE_TRACE_PARAMETERS_VERSION_2,
            EnableFilterDesc: &desc as *const _ as *mut _,
            FilterDescCount: 1,
            ..Default::default()
        };
        unsafe { EnableTraceEx2(self.session_handle, &TCPIP_PROVIDER, control_code, TRACE_LEVEL_INFORMATION as u8, keywords, 0, 0, Some(&params)) }.0
    }

    fn start(&mut self) {
        self.stop();
        let wide_name: Vec<u16> = self.session_name.encode_utf16().chain(std::iter::once(0)).collect();
        let mut buf = self.props_buf();
        let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        // Clean up any stale session with same name.
        unsafe {
            let _ = ControlTraceW(CONTROLTRACE_HANDLE::default(), PWSTR(wide_name.as_ptr() as *mut _), props, EVENT_TRACE_CONTROL_STOP);
        }
        buf = self.props_buf();
        let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        let mut handle = CONTROLTRACE_HANDLE::default();
        let err = unsafe { StartTraceW(&mut handle, PWSTR(wide_name.as_ptr() as *mut _), props) };
        if err == ERROR_ACCESS_DENIED {
            self.state = ProcNetState::AccessDenied;
            if let Ok(mut st) = shared().lock() {
                st.wanted = false;
            }
            return;
        }
        if err != ERROR_SUCCESS {
            self.state = ProcNetState::Unavailable;
            if let Ok(mut st) = shared().lock() {
                st.wanted = false;
            }
            return;
        }
        self.session_handle = handle;
        if self.enable_ids(ENABLE_KEYWORDS, &EVENT_IDS, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0) != 0 {
            self.stop();
            self.state = ProcNetState::Unavailable;
            return;
        }

        let mut logfile = EVENT_TRACE_LOGFILEW::default();
        let mut name_mut = wide_name.clone();
        logfile.LoggerName = PWSTR(name_mut.as_mut_ptr());
        logfile.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(on_event);
        let trace = unsafe { OpenTraceW(&mut logfile) };
        if trace.Value == u64::MAX {
            self.stop();
            self.state = ProcNetState::Unavailable;
            return;
        }
        self.trace_handle = trace;
        let trace_val = trace.Value;
        self.reader = Some(std::thread::spawn(move || unsafe {
            let h = PROCESSTRACE_HANDLE { Value: trace_val };
            let _ = ProcessTrace(&[h], None, None);
        }));
        let _ = self.enable_ids(CAPTURE_KEYWORDS, &CAPTURE_IDS, EVENT_CONTROL_CODE_CAPTURE_STATE.0);
        self.last_sample = Some(Instant::now());
        self.state = ProcNetState::Waiting;
    }

    fn stop(&mut self) {
        if self.session_handle.Value != 0 {
            let wide_name: Vec<u16> = self.session_name.encode_utf16().chain(std::iter::once(0)).collect();
            let mut buf = self.props_buf();
            let props = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
            unsafe {
                let _ = ControlTraceW(self.session_handle, PWSTR(wide_name.as_ptr() as *mut _), props, EVENT_TRACE_CONTROL_STOP);
            }
            self.session_handle = CONTROLTRACE_HANDLE::default();
        }
        if self.trace_handle.Value != u64::MAX {
            unsafe {
                let _ = CloseTrace(self.trace_handle);
            }
            self.trace_handle = PROCESSTRACE_HANDLE { Value: u64::MAX };
        }
        let _ = self.reader.take();
    }

    pub fn sample_top(&mut self, limit: usize) -> (ProcNetState, Vec<ProcNetRate>) {
        if !matches!(self.state, ProcNetState::Waiting | ProcNetState::Active) {
            return (self.state, Vec::new());
        }
        let now = Instant::now();
        let secs = self.last_sample.replace(now).map_or(0.0, |t| (now - t).as_secs_f64());
        if secs < 0.25 {
            return (self.state, self.top_from_cache(limit));
        }
        let drained = if let Ok(mut st) = shared().lock() {
            std::mem::take(&mut st.totals)
        } else {
            return (self.state, Vec::new());
        };
        self.rates.clear();
        for (pid, (down, up)) in drained {
            if down > 0 || up > 0 {
                self.rates.insert(pid, (down as f64 / secs, up as f64 / secs));
            }
        }
        self.state = ProcNetState::Active;
        (self.state, self.top_from_cache(limit))
    }

    fn top_from_cache(&self, limit: usize) -> Vec<ProcNetRate> {
        let mut out: Vec<ProcNetRate> = self
            .rates
            .iter()
            .map(|(&pid, &(down_bps, up_bps))| ProcNetRate { pid, down_bps, up_bps })
            .collect();
        out.sort_by(|a, b| (b.down_bps + b.up_bps).total_cmp(&(a.down_bps + a.up_bps)));
        out.truncate(limit);
        out
    }
}
