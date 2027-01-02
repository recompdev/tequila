//! Read-only inspection of a running `tequila.exe` process for Discord Rich Presence.
//!
//! All offsets below are for retail build `1.0.2.1` (`b99f876b`) and are only read
//! after confirming the target process maps `larp-image-b99f876b*.dll`, or is the native
//! program (`native.rs`) and says that it was made from that build.
//! No memory is ever written to the game process.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScreenState {
    Loading,
    Frontend,
    Paused,
    MapOrMenu,
    Shop,
    Cutscene,
    InWorld,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TravelMode {
    OnFoot,
    Driving,
    Boating,
    Flying,
    Passenger,
}

impl TravelMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::OnFoot => "On foot",
            Self::Driving => "Driving",
            Self::Boating => "Boating",
            Self::Flying => "Flying",
            Self::Passenger => "Riding passenger",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameSnapshot {
    pub pid: u32,
    pub started_at: u64,
    pub telemetry_available: bool,
    pub screen: ScreenState,
    pub sys_paused: bool,
    pub on_mission: bool,
    pub travel: TravelMode,
    pub coords: Option<[f32; 3]>,
    pub region: Option<String>,
    pub parent_region: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegionDef {
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
    /// Axis-aligned bounding box: `[min_x, min_y, max_x, max_y]`.
    #[serde(default)]
    pub rect: Option<[f32; 4]>,
    /// Optional closed 2D polygon: `[[x, y], ...]`.
    #[serde(default)]
    pub polygon: Option<Vec<[f32; 2]>>,
    #[serde(default)]
    pub min_z: Option<f32>,
    #[serde(default)]
    pub max_z: Option<f32>,
}

impl RegionDef {
    fn contains(&self, x: f32, y: f32, z: f32) -> Option<f64> {
        if self.min_z.is_some_and(|min| z < min) || self.max_z.is_some_and(|max| z > max) {
            return None;
        }
        if let Some([x0, y0, x1, y1]) = self.rect {
            let (min_x, max_x) = (x0.min(x1), x0.max(x1));
            let (min_y, max_y) = (y0.min(y1), y0.max(y1));
            if x >= min_x && x <= max_x && y >= min_y && y <= max_y {
                return Some(f64::from(max_x - min_x) * f64::from(max_y - min_y));
            }
            return None;
        }
        if let Some(poly) = &self.polygon
            && poly.len() >= 3
            && point_in_polygon(x, y, poly)
        {
            return Some(polygon_area(poly));
        }
        None
    }
}

fn point_in_polygon(x: f32, y: f32, poly: &[[f32; 2]]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let [xi, yi] = poly[i];
        let [xj, yj] = poly[j];
        let crosses = (yi > y) != (yj > y);
        if crosses {
            let hit_x = xj + (y - yj) * (xi - xj) / (yi - yj);
            if x < hit_x {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}

fn polygon_area(poly: &[[f32; 2]]) -> f64 {
    let mut sum = 0.0f64;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        sum += (f64::from(poly[j][0]) + f64::from(poly[i][0]))
            * (f64::from(poly[j][1]) - f64::from(poly[i][1]));
        j = i;
    }
    (sum * 0.5).abs()
}

pub struct RegionTable {
    path: PathBuf,
    last_modified: Option<SystemTime>,
    regions: Vec<RegionDef>,
}

impl RegionTable {
    pub fn new(base: &Path) -> Self {
        let mut table = Self {
            path: base.join("discord-regions.json"),
            last_modified: None,
            regions: Vec::new(),
        };
        table.reload_if_changed();
        table
    }

    pub fn reload_if_changed(&mut self) {
        let modified = fs::metadata(&self.path).and_then(|m| m.modified()).ok();
        if modified == self.last_modified {
            return;
        }
        self.last_modified = modified;
        let Ok(text) = fs::read_to_string(&self.path) else {
            self.regions.clear();
            return;
        };
        self.regions = serde_json::from_str::<Vec<RegionDef>>(&text).unwrap_or_default();
    }

    pub fn lookup(&self, [x, y, z]: [f32; 3]) -> Option<(&str, Option<&str>)> {
        self.regions
            .iter()
            .filter_map(|region| region.contains(x, y, z).map(|area| (area, region)))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, region)| (region.name.as_str(), region.parent.as_deref()))
    }
}

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

#[cfg(windows)]
mod win {
    use std::{
        ffi::c_void,
        sync::Mutex,
        time::{Duration, Instant},
    };

    use super::{GameSnapshot, RegionTable, ScreenState, TravelMode};

    const TH32CS_SNAPPROCESS: u32 = 0x0000_0002;
    const TH32CS_SNAPMODULE: u32 = 0x0000_0008;
    const TH32CS_SNAPMODULE32: u32 = 0x0000_0010;
    const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;
    const PROCESS_QUERY_INFORMATION: u32 = 0x0400;
    const PROCESS_VM_READ: u32 = 0x0010;
    const INVALID_HANDLE_VALUE: isize = -1;

    // Build 1.0.2.1 (`b99f876b`) offsets relative to mapped image base.
    const UI_FRONTEND_ACTIVE: u64 = 0x0984_8c01;
    const USER_PAUSE: u64 = 0x0abb_e2e0;
    const MENU_PAUSE: u64 = 0x0abb_e2e1;
    const SYS_PAUSE: u64 = 0x0744_6278;
    const EXTRA_PAUSE: u64 = 0x0745_3ed0;
    const UI_MODAL_MGR: u64 = 0x09e2_4df8;
    const ON_MISSION_FLAG: u64 = 0x09e4_0e38;
    const LOCAL_PLAYER: u64 = 0x0ab5_6e38;
    const UI_HUD_MGR: u64 = 0x0999_abd8;
    const HUD_STD_STATE_VFN: u64 = 0x04df_8430;
    const HUD_PAUSE_MENU: u32 = 0x01c4_6ad2;
    const HUD_SHOP_MENU: u32 = 0x4ce0_2008;

    const CAM_GAMEPLAY_DIRECTOR: u64 = 0x099f_ece8;
    const CAM_CINEMATIC_DIRECTOR: u64 = 0x098c_1470;
    const CAM_CINEMATIC_ALT_DIRECTOR: u64 = 0x098c_1478;
    const CAM_DOMINANT_DIRECTOR: u64 = 0x098c_14e8;
    const CAM_DIR_RENDER_STATE_OFF: u64 = 0x258;
    const CAM_DIR_PAUSED_OFF: u64 = 0x25e;

    const VIEWPORT_TABLE: u64 = 0x0a94_bbb0;
    const VIEWPORT_RECORD: u64 = 0x730;
    const VIEWPORT_INDEX_0: u64 = 0x0a21_0d10;
    const VIEWPORT_INDEX_1: u64 = 0x0a21_0d14;
    const VIEWPORT_CAMERA: u64 = 0xc0;
    const VIEWPORT_CAM_POS: u64 = 0x30;

    // Vehicle / seat ECS offsets (from `crates/larp-hle/src/vehicle.rs`).
    const ENTITY_TYPE_VEHICLE: u8 = 2;
    const ENTITY_TYPE_PED: u8 = 3;
    const INVALID_HANDLE_IDX: u32 = 0x0001_ffff;
    const MODEL_TYPE_MASK: u8 = 0x07;
    const MODEL_TYPE_VEHICLE: u8 = 5;
    const VEH_MODEL_TYPE_OFF: u64 = 0x1dc;
    const VEH_TYPE_AIRCRAFT_MASK: u32 = 0x62;
    const VEH_TYPE_BOAT_MASK: u32 = 0x0e00;

    const PED_COMP_STRIDE: u64 = 0x0abb_eecc;
    const PED_COMP_MAP: u64 = 0x0abb_eed8;
    const PED_COMP_POOLS: u64 = 0x0abb_eee8;
    const PED_COMP_VEH_ALT: usize = 0x46;
    const PED_COMP_VEHICLE: usize = 0x47;
    const PED_IN_VEHICLE_BIT: u32 = 0x20;
    const PED_POOL: u64 = 0x0abb_6918;
    const ENTITY_POOL_PED: u64 = 0x0abb_e7d8;
    const GLOBAL_COMP_REGISTRY: u64 = 0x0abb_f3b0;
    const GLOBAL_COMP_REG_STRIDE: u64 = 0x238;
    const VEH_SEAT_COMP_SLOT_OFF: u64 = 0x77;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct FileTime {
        low: u32,
        high: u32,
    }

    #[repr(C)]
    struct ProcessEntry32W {
        dw_size: u32,
        cnt_usage: u32,
        th32_process_id: u32,
        th32_default_heap_id: usize,
        th32_module_id: u32,
        cnt_threads: u32,
        th32_parent_process_id: u32,
        pc_pri_class_base: i32,
        dw_flags: u32,
        sz_exe_file: [u16; 260],
    }

    #[repr(C)]
    struct ModuleEntry32W {
        dw_size: u32,
        th32_module_id: u32,
        th32_process_id: u32,
        glbl_cnt_usage: u32,
        proc_cnt_usage: u32,
        mod_base_addr: *mut u8,
        mod_base_size: u32,
        h_module: isize,
        sz_module: [u16; 256],
        sz_exe_path: [u16; 260],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> isize;
        fn Process32FirstW(snap: isize, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snap: isize, entry: *mut ProcessEntry32W) -> i32;
        fn Module32FirstW(snap: isize, entry: *mut ModuleEntry32W) -> i32;
        fn Module32NextW(snap: isize, entry: *mut ModuleEntry32W) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> isize;
        fn ReadProcessMemory(
            process: isize,
            base: *const c_void,
            buffer: *mut c_void,
            size: usize,
            read: *mut usize,
        ) -> i32;
        fn GetProcessTimes(
            process: isize,
            creation: *mut FileTime,
            exit: *mut FileTime,
            kernel: *mut FileTime,
            user: *mut FileTime,
        ) -> i32;
        fn CloseHandle(handle: isize) -> i32;
    }

    struct Handle(isize);
    impl Drop for Handle {
        fn drop(&mut self) {
            if self.0 != 0 && self.0 != INVALID_HANDLE_VALUE {
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn utf16_z_to_string(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..len])
    }

    fn filetime_to_unix_secs(ft: FileTime) -> Option<u64> {
        let ticks = (u64::from(ft.high) << 32) | u64::from(ft.low);
        const WINDOWS_TO_UNIX_EPOCH_100NS: u64 = 116_444_736_000_000_000;
        ticks
            .checked_sub(WINDOWS_TO_UNIX_EPOCH_100NS)
            .map(|ns| ns / 10_000_000)
    }

    fn ptr_ok(addr: u64) -> bool {
        (0x1_0000..=0x0000_7fff_ffff_fff0).contains(&addr)
    }

    fn find_game_pid() -> Option<u32> {
        let snap = Handle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) });
        if snap.0 == INVALID_HANDLE_VALUE || snap.0 == 0 {
            return None;
        }
        let mut entry = ProcessEntry32W {
            dw_size: std::mem::size_of::<ProcessEntry32W>() as u32,
            cnt_usage: 0,
            th32_process_id: 0,
            th32_default_heap_id: 0,
            th32_module_id: 0,
            cnt_threads: 0,
            th32_parent_process_id: 0,
            pc_pri_class_base: 0,
            dw_flags: 0,
            sz_exe_file: [0; 260],
        };
        let mut ok = unsafe { Process32FirstW(snap.0, &mut entry) };
        while ok != 0 {
            let name = utf16_z_to_string(&entry.sz_exe_file).to_ascii_lowercase();
            // (Not a `tequila.exe` that only prepares the native version, nor its program at that work.)
            let pid = entry.th32_process_id;
            if matches!(name.as_str(), "tequila.exe" | "vodka.exe" | "larp.exe")
                && !crate::native::is_native_process(pid)
                && !crate::native::is_helper_process(pid)
                && !crate::native::has_left(pid)
            {
                return Some(pid);
            }
            ok = unsafe { Process32NextW(snap.0, &mut entry) };
        }
        None
    }

    fn process_start_time(pid: u32) -> Option<u64> {
        let proc = Handle(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) });
        if proc.0 == 0 {
            return None;
        }
        let mut creation = FileTime { low: 0, high: 0 };
        let mut dummy = FileTime { low: 0, high: 0 };
        let ok = unsafe { GetProcessTimes(proc.0, &mut creation, &mut dummy, &mut dummy, &mut dummy) };
        (ok != 0).then(|| filetime_to_unix_secs(creation)).flatten()
    }

    fn find_image_base(pid: u32) -> Option<u64> {
        let snap = Handle(unsafe {
            CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid)
        });
        if snap.0 == INVALID_HANDLE_VALUE || snap.0 == 0 {
            return None;
        }
        let mut entry = ModuleEntry32W {
            dw_size: std::mem::size_of::<ModuleEntry32W>() as u32,
            th32_module_id: 0,
            th32_process_id: 0,
            glbl_cnt_usage: 0,
            proc_cnt_usage: 0,
            mod_base_addr: std::ptr::null_mut(),
            mod_base_size: 0,
            h_module: 0,
            sz_module: [0; 256],
            sz_exe_path: [0; 260],
        };
        let mut ok = unsafe { Module32FirstW(snap.0, &mut entry) };
        // The native program keeps the game's whole at its start: made from that build, the offsets
        // hold in the program itself, the first module.
        if ok != 0 && crate::native::is_native_process(pid) {
            return crate::native::is_of_known_build(pid).then_some(entry.mod_base_addr as usize as u64);
        }
        while ok != 0 {
            let name = utf16_z_to_string(&entry.sz_module).to_ascii_lowercase();
            if name.starts_with("larp-image-b99f876b") {
                return Some(entry.mod_base_addr as usize as u64);
            }
            ok = unsafe { Module32NextW(snap.0, &mut entry) };
        }
        None
    }

    struct Mem(Handle);

    impl Mem {
        fn open(pid: u32) -> Option<Self> {
            let h = Handle(unsafe { OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid) });
            (h.0 != 0).then_some(Self(h))
        }

        fn read_bytes<const N: usize>(&self, addr: u64) -> Option<[u8; N]> {
            if !ptr_ok(addr) {
                return None;
            }
            let mut buf = [0u8; N];
            let mut read = 0usize;
            let ok = unsafe {
                ReadProcessMemory(
                    self.0.0,
                    addr as usize as *const c_void,
                    buf.as_mut_ptr().cast(),
                    N,
                    &mut read,
                )
            };
            (ok != 0 && read == N).then_some(buf)
        }

        fn u8(&self, addr: u64) -> Option<u8> {
            self.read_bytes::<1>(addr).map(|b| b[0])
        }

        fn u16(&self, addr: u64) -> Option<u16> {
            self.read_bytes::<2>(addr).map(u16::from_le_bytes)
        }

        fn u32(&self, addr: u64) -> Option<u32> {
            self.read_bytes::<4>(addr).map(u32::from_le_bytes)
        }

        fn u64(&self, addr: u64) -> Option<u64> {
            self.read_bytes::<8>(addr).map(u64::from_le_bytes)
        }

        fn f32(&self, addr: u64) -> Option<f32> {
            self.read_bytes::<4>(addr).map(f32::from_le_bytes)
        }
    }

    fn hud_comp_visible(mem: &Mem, base: u64, hash: u32) -> bool {
        let Some(mgr) = mem.u64(base + UI_HUD_MGR).filter(|&p| ptr_ok(p)) else {
            return false;
        };
        let Some(entries) = mem.u64(mgr + 0x20).filter(|&p| ptr_ok(p)) else {
            return false;
        };
        let Some(count) = mem.u16(mgr + 0x28).map(usize::from) else {
            return false;
        };
        if !(1..=4096).contains(&count) {
            return false;
        }
        let (mut lo, mut hi) = (0usize, count);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let entry = entries + (mid * 16) as u64;
            let Some(entry_hash) = mem.u32(entry) else {
                return false;
            };
            match entry_hash.cmp(&hash) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Greater => hi = mid,
                std::cmp::Ordering::Equal => {
                    let Some(comp) = mem.u64(entry + 8).filter(|&p| ptr_ok(p)) else {
                        return false;
                    };
                    let Some(vtbl) = mem.u64(comp).filter(|&p| ptr_ok(p)) else {
                        return false;
                    };
                    if mem.u64(vtbl + 0x28) != Some(base + HUD_STD_STATE_VFN) {
                        return false;
                    }
                    if mem.u8(comp + 0x3a) != Some(2) || mem.u16(comp + 0x38) != Some(0) {
                        return false;
                    }
                    let vis = mem.u32(comp + 0x34).unwrap_or(1);
                    return (vis & 2) != 0 || (vis & 1) == 0;
                }
            }
        }
        false
    }

    fn director_rendering(mem: &Mem, dir: u64, dominant: u64) -> bool {
        if !ptr_ok(dir) {
            return false;
        }
        if dir == dominant {
            return true;
        }
        let render_state = mem.u32(dir + CAM_DIR_RENDER_STATE_OFF).unwrap_or(3);
        let paused = mem.u8(dir + CAM_DIR_PAUSED_OFF).unwrap_or(1);
        paused == 0 && render_state < 3
    }

    fn cinematic_active(mem: &Mem, base: u64) -> bool {
        let dominant = mem.u64(base + CAM_DOMINANT_DIRECTOR).unwrap_or(0);
        let gameplay = mem.u64(base + CAM_GAMEPLAY_DIRECTOR).unwrap_or(0);
        let cin_a = mem.u64(base + CAM_CINEMATIC_DIRECTOR).unwrap_or(0);
        let cin_b = mem.u64(base + CAM_CINEMATIC_ALT_DIRECTOR).unwrap_or(0);
        if director_rendering(mem, cin_a, dominant) || director_rendering(mem, cin_b, dominant) {
            return true;
        }
        ptr_ok(dominant) && ptr_ok(gameplay) && dominant != gameplay
    }

    fn ecs_slot_ptr(mem: &Mem, ent_idx: usize, stride: usize, map: u64, pools: u64, comp_id: usize) -> Option<u64> {
        if ent_idx >= 0x1_0000 || stride == 0 || stride > 0x400 || comp_id >= stride || !ptr_ok(map) || !ptr_ok(pools) {
            return None;
        }
        let slot = mem.u16(map + ((ent_idx * stride + comp_id) * 2) as u64)?;
        if slot == 0xffff {
            return None;
        }
        let pool_base = mem.u64(pools + (comp_id * 16) as u64).filter(|&p| ptr_ok(p))?;
        let elem_size = mem.u64(pools + (comp_id * 16 + 8) as u64)?;
        if !(1..=0x4_0000).contains(&elem_size) {
            return None;
        }
        pool_base
            .checked_add(u64::from(slot).checked_mul(elem_size)?)
            .filter(|&p| ptr_ok(p))
    }

    fn ped_comp(mem: &Mem, base: u64, ped_handle: u32, comp_id: usize) -> Option<u64> {
        if (ped_handle & 0x003e_0000) != 0x0006_0000 {
            return None;
        }
        let stride = mem.u32(base + PED_COMP_STRIDE)? as usize;
        let map = mem.u64(base + PED_COMP_MAP)?;
        let pools = mem.u64(base + PED_COMP_POOLS)?;
        ecs_slot_ptr(mem, (ped_handle & INVALID_HANDLE_IDX) as usize, stride, map, pools, comp_id)
    }

    fn ped_from_pool_ref(mem: &Mem, base: u64, ped_ref: u32) -> Option<u64> {
        let idx = ped_ref & INVALID_HANDLE_IDX;
        if idx == INVALID_HANDLE_IDX {
            return None;
        }
        let pool = mem
            .u64(base + PED_POOL)
            .filter(|&p| ptr_ok(p))
            .or_else(|| mem.u64(base + ENTITY_POOL_PED).filter(|&p| ptr_ok(p)))?;
        let storage = mem.u64(pool).filter(|&p| ptr_ok(p))?;
        let elem_size = u64::from(mem.u32(pool + 0x08)?);
        let flags_ptr = mem.u64(pool + 0x28).filter(|&p| ptr_ok(p))?;
        let occ_mask = mem.u32(pool + 0x30)?;
        if occ_mask == 0 || !(1..=0x4_0000).contains(&elem_size) {
            return None;
        }
        let flag = mem.u32(flags_ptr + u64::from(idx) * 4)?;
        if (flag & occ_mask) != occ_mask || (flag & 0x07fe_0000) != (ped_ref & 0xfffe_0000) {
            return None;
        }
        let ped = storage.checked_add(u64::from(idx).checked_mul(elem_size)?)?;
        (ptr_ok(ped) && mem.u8(ped + 0x30) == Some(ENTITY_TYPE_PED)).then_some(ped)
    }

    fn vehicle_ped_is_in(mem: &Mem, base: u64, player: u64) -> Option<u64> {
        if mem.u8(player + 0x30) != Some(ENTITY_TYPE_PED) {
            return None;
        }
        let ped_handle = mem.u32(player + 0x9c)?;
        if let Some(comp) = ped_comp(mem, base, ped_handle, PED_COMP_VEHICLE) {
            let flags = mem.u32(comp + 0x10).unwrap_or(0);
            let veh = mem.u64(comp + 0x898).unwrap_or(0);
            if flags & PED_IN_VEHICLE_BIT != 0
                && ptr_ok(veh)
                && mem.u8(veh + 0x30) == Some(ENTITY_TYPE_VEHICLE)
            {
                return Some(veh);
            }
        }
        if let Some(comp) = ped_comp(mem, base, ped_handle, PED_COMP_VEH_ALT)
            && mem.u8(comp + 0xdb2).unwrap_or(0) & 1 != 0
        {
            let veh = mem.u64(comp + 0xda0).unwrap_or(0);
            if ptr_ok(veh) && mem.u8(veh + 0x30) == Some(ENTITY_TYPE_VEHICLE) {
                return Some(veh);
            }
        }
        None
    }

    fn is_driver_of(mem: &Mem, base: u64, veh: u64, player: u64) -> bool {
        let Some(veh_handle) = mem.u32(veh + 0x9c) else {
            return false;
        };
        if (veh_handle & 0x003e_0000) != 0x0004_0000 {
            return false;
        }
        let ent_idx = (veh_handle & INVALID_HANDLE_IDX) as usize;
        let type_idx = ((veh_handle >> 17) & 0x1f) as usize;
        let reg = base + GLOBAL_COMP_REGISTRY + (type_idx as u64) * GLOBAL_COMP_REG_STRIDE;
        let Some(stride) = mem.u32(reg + 0x14).map(|v| v as usize) else {
            return false;
        };
        let Some(comp_slot) = mem.u8(reg + VEH_SEAT_COMP_SLOT_OFF).filter(|&s| s != 0xff) else {
            return false;
        };
        let (Some(map), Some(pools)) = (mem.u64(reg + 0x20), mem.u64(reg + 0x30)) else {
            return false;
        };
        let Some(seat_comp) = ecs_slot_ptr(mem, ent_idx, stride, map, pools, comp_slot as usize) else {
            return false;
        };
        let seat_mgr = seat_comp + 0x40;
        let Some(driver_seat) = mem.u8(seat_mgr).filter(|&s| s <= 0x0f) else {
            return false;
        };
        let Some(ped_ref) = mem.u32(seat_mgr + 0x44 + u64::from(driver_seat) * 4) else {
            return false;
        };
        ped_from_pool_ref(mem, base, ped_ref) == Some(player)
    }

    fn vehicle_travel_mode(mem: &Mem, base: u64, player: u64) -> TravelMode {
        let Some(veh) = vehicle_ped_is_in(mem, base, player) else {
            return TravelMode::OnFoot;
        };
        if !is_driver_of(mem, base, veh, player) {
            return TravelMode::Passenger;
        }
        let veh_aligned = veh & !0x0f;
        let model_info = mem.u64(veh_aligned + 0x20).filter(|&p| ptr_ok(p));
        let veh_type = model_info.and_then(|mi| {
            let ty = mem.u8(mi + 0x99)?;
            if ty & MODEL_TYPE_MASK != MODEL_TYPE_VEHICLE {
                return None;
            }
            mem.u32(mi + VEH_MODEL_TYPE_OFF)
        });
        match veh_type {
            Some(t) if t <= 31 && (VEH_TYPE_AIRCRAFT_MASK >> t) & 1 != 0 => TravelMode::Flying,
            Some(t) if t <= 31 && (VEH_TYPE_BOAT_MASK >> t) & 1 != 0 => TravelMode::Boating,
            _ => TravelMode::Driving,
        }
    }

    fn read_camera_coords(mem: &Mem, base: u64) -> Option<[f32; 3]> {
        let idx = mem
            .u32(base + VIEWPORT_INDEX_0)
            .filter(|&i| i < 16)
            .or_else(|| mem.u32(base + VIEWPORT_INDEX_1).filter(|&i| i < 16))?;
        let pos_addr = base + VIEWPORT_TABLE + u64::from(idx) * VIEWPORT_RECORD + VIEWPORT_CAMERA + VIEWPORT_CAM_POS;
        let x = mem.f32(pos_addr)?;
        let y = mem.f32(pos_addr + 4)?;
        let z = mem.f32(pos_addr + 8)?;
        if x.is_finite() && y.is_finite() && z.is_finite() && (x.abs() > 0.001 || y.abs() > 0.001 || z.abs() > 0.001) {
            Some([x, y, z])
        } else {
            None
        }
    }

    /// Whether a process that has run for `age` seconds is searched once more, `since` the last time in vain. The title's
    /// image is loaded early or never.
    pub(super) fn searched_again(age: u64, since: Duration) -> bool {
        age < 10 * 60 || since >= Duration::from_secs(60)
    }

    /// Where the title's image is in the game's process: it stays there as
    /// long as the process runs, and finding it lists all its modules.
    fn image_base(pid: u32, started_at: u64) -> Option<u64> {
        static FOUND: Mutex<Option<(u32, u64, u64)>> = Mutex::new(None);
        let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((of, since, base)) = *found
            && (of, since) == (pid, started_at)
        {
            return Some(base);
        }
        static MISSED: Mutex<Option<(u32, u64, Instant)>> = Mutex::new(None);
        let mut missed = MISSED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((of, since, at)) = *missed
            && (of, since) == (pid, started_at)
            && !searched_again(super::now_unix_secs().saturating_sub(started_at), at.elapsed())
        {
            return None;
        }
        let Some(base) = find_image_base(pid) else {
            *missed = Some((pid, started_at, Instant::now()));
            return None;
        };
        *found = Some((pid, started_at, base));
        Some(base)
    }

    pub fn sample(preferred_pid: Option<u32>, regions: Option<&RegionTable>) -> Option<GameSnapshot> {
        let pid = preferred_pid
            .filter(|&p| process_start_time(p).is_some() && !crate::native::has_left(p))
            .or_else(|| crate::native::game(None).filter(|game| game.left().is_none()).map(|game| game.pid))
            .or_else(find_game_pid)?;
        let started_at = process_start_time(pid).unwrap_or_else(super::now_unix_secs);
        let base_snapshot = GameSnapshot {
            pid,
            started_at,
            telemetry_available: false,
            screen: ScreenState::InWorld,
            sys_paused: false,
            on_mission: false,
            travel: TravelMode::OnFoot,
            coords: None,
            region: None,
            parent_region: None,
        };
        // Only that a game runs is asked for: its memory is left alone.
        let Some(regions) = regions else {
            return Some(base_snapshot);
        };
        let Some(base) = image_base(pid, started_at) else {
            return Some(base_snapshot);
        };
        let Some(mem) = Mem::open(pid) else {
            return Some(base_snapshot);
        };

        let frontend = mem.u8(base + UI_FRONTEND_ACTIVE).unwrap_or(0) != 0;
        let user_pause = mem.u8(base + USER_PAUSE).unwrap_or(0) != 0;
        let menu_pause = mem.u8(base + MENU_PAUSE).unwrap_or(0) != 0;
        let sys_paused = mem.u8(base + SYS_PAUSE).unwrap_or(0) != 0;
        let extra_pause = mem.u32(base + EXTRA_PAUSE).unwrap_or(0) != 0;
        let on_mission = mem.u8(base + ON_MISSION_FLAG).unwrap_or(0) != 0;
        let player = mem.u64(base + LOCAL_PLAYER).unwrap_or(0);
        let pause_menu = hud_comp_visible(&mem, base, HUD_PAUSE_MENU);
        let shop_menu = hud_comp_visible(&mem, base, HUD_SHOP_MENU);
        let modal_open = mem
            .u64(base + UI_MODAL_MGR)
            .filter(|&p| ptr_ok(p))
            .and_then(|m| mem.u32(m + 0x14))
            .unwrap_or(0)
            != 0;
        let coords = read_camera_coords(&mem, base);
        let (region, parent_region) = coords
            .and_then(|c| regions.lookup(c))
            .map_or((None, None), |(name, parent)| (Some(name.to_owned()), parent.map(str::to_owned)));

        let screen = if frontend {
            ScreenState::Frontend
        } else if !ptr_ok(player) {
            ScreenState::Loading
        } else if shop_menu {
            ScreenState::Shop
        } else if user_pause || menu_pause || pause_menu {
            ScreenState::Paused
        } else if extra_pause || modal_open {
            ScreenState::MapOrMenu
        } else if cinematic_active(&mem, base) {
            ScreenState::Cutscene
        } else {
            ScreenState::InWorld
        };

        let travel = if ptr_ok(player) {
            vehicle_travel_mode(&mem, base, player)
        } else {
            TravelMode::OnFoot
        };

        Some(GameSnapshot {
            pid,
            started_at,
            telemetry_available: true,
            screen,
            sys_paused,
            on_mission,
            travel,
            coords,
            region,
            parent_region,
        })
    }
}

#[cfg(not(windows))]
mod win {
    use super::{GameSnapshot, RegionTable};
    pub fn sample(_preferred_pid: Option<u32>, _regions: Option<&RegionTable>) -> Option<GameSnapshot> {
        None
    }
}

/// The running game, if one is. Its memory is read for what the player is
/// doing only with `regions`.
pub fn sample(preferred_pid: Option<u32>, regions: Option<&RegionTable>) -> Option<GameSnapshot> {
    win::sample(preferred_pid, regions)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn a_game_without_a_known_image_is_searched_seldom() {
        use std::time::Duration;
        assert!(win::searched_again(30, Duration::from_secs(5)));
        assert!(!win::searched_again(3600, Duration::from_secs(5)));
        assert!(win::searched_again(3600, Duration::from_secs(60)));
    }

    #[test]
    fn region_matching_prefers_smallest_enclosing_zone() {
        let mut table = RegionTable {
            path: PathBuf::new(),
            last_modified: None,
            regions: vec![
                RegionDef {
                    name: "Vice City".into(),
                    parent: None,
                    rect: Some([0.0, 0.0, 1000.0, 1000.0]),
                    polygon: None,
                    min_z: None,
                    max_z: None,
                },
                RegionDef {
                    name: "Vice Beach".into(),
                    parent: Some("Vice City".into()),
                    polygon: Some(vec![[500.0, 0.0], [900.0, 0.0], [900.0, 400.0], [500.0, 400.0]]),
                    rect: None,
                    min_z: None,
                    max_z: None,
                },
            ],
        };
        assert_eq!(table.lookup([100.0, 100.0, 10.0]), Some(("Vice City", None)));
        assert_eq!(
            table.lookup([600.0, 200.0, 10.0]),
            Some(("Vice Beach", Some("Vice City")))
        );
        assert_eq!(table.lookup([-50.0, 200.0, 10.0]), None);
        table.regions[1].min_z = Some(50.0);
        assert_eq!(table.lookup([600.0, 200.0, 10.0]), Some(("Vice City", None)));
    }
}
