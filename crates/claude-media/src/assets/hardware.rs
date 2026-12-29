//! What is in this PC, asked of Windows itself. Read only, a few milliseconds.

use super::cards::{Card, Maker, card};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE},
        Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE, IDXGIAdapter1,
            IDXGIFactory1, IDXGIFactory6,
        },
        Storage::FileSystem::{
            CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, GetDiskFreeSpaceExW,
            GetDriveTypeW, GetLogicalDrives, OPEN_EXISTING,
        },
        System::{
            Com::CoIncrementMTAUsage,
            IO::DeviceIoControl,
            Ioctl::{
                DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery,
                STORAGE_PROPERTY_QUERY, StorageDeviceSeekPenaltyProperty,
            },
            Power::{CallNtPowerInformation, PROCESSOR_POWER_INFORMATION, ProcessorInformation},
            Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW},
            SystemInformation::{
                GetLogicalProcessorInformationEx, GlobalMemoryStatusEx, MEMORYSTATUSEX, RelationProcessorCore,
                SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
            },
        },
    },
    core::{HSTRING, Interface, PCWSTR},
};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Cpu {
    pub name: String,
    pub cores: u32,
    /// Those of the fastest kind. The same as `cores` where all are alike.
    pub fast_cores: u32,
    pub threads: u32,
    /// The clock it is sold with, not the highest.
    pub mhz: u32,
    /// Commands the engine needs. Every processor since about 2015 has them.
    pub avx2: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// Its own memory in bytes, without what it can borrow from the PC.
    pub vram: u64,
    /// `None`: the engine does not run on it.
    pub card: Option<Card>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    pub letter: char,
    pub size: u64,
    /// What this user may still write.
    pub free: u64,
    /// `None`: Windows does not say.
    pub ssd: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Specs {
    pub cpu: Cpu,
    /// What Windows can use, in bytes: a little less than what is built in.
    pub ram: u64,
    /// The graphics cards, the fastest first as Windows sees it.
    pub gpus: Vec<Gpu>,
    /// Built-in drives only: no network, no USB sticks.
    pub drives: Vec<Drive>,
}

pub fn look() -> Specs {
    Specs { cpu: cpu(), ram: ram(), gpus: gpus(), drives: drives() }
}

fn cpu() -> Cpu {
    let (cores, fast_cores, threads) = cores();
    let name = registry(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString");
    Cpu { name, cores, fast_cores, threads, mhz: mhz(threads), avx2: avx2() }
}

/// A text below `HKEY_LOCAL_MACHINE`, or nothing.
fn registry(key: &str, name: &str) -> String {
    let mut buffer = [0_u16; 256];
    let mut size = size_of_val(&buffer) as u32;
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let to = Some(buffer.as_mut_ptr().cast());
    // SAFETY: the buffer is as long as we say and outlives the call.
    let done = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, &key, &name, RRF_RT_REG_SZ, None, to, Some(&mut size)) };
    if done.is_ok() { text(&buffer) } else { String::new() }
}

/// Windows 11 begins with 22000. 0: not known.
pub fn windows_build() -> u32 {
    let text = registry(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber");
    text.parse().unwrap_or(0)
}

/// Whether Windows says that the internet here costs by the amount, or has a limit. `false` too if it does not know.
pub fn metered() -> bool {
    use windows::Networking::Connectivity::{NetworkCostType, NetworkInformation};
    // COM may be there only because another thread uses it. When that one ended, Windows unloaded this while we were in it.
    static STAYS: std::sync::Once = std::sync::Once::new();
    // SAFETY: only counts up, and is never taken back: COM stays as long as the program.
    STAYS.call_once(|| drop(unsafe { CoIncrementMTAUsage() }));
    let cost = || NetworkInformation::GetInternetConnectionProfile()?.GetConnectionCost()?.NetworkCostType();
    cost().is_ok_and(|c| c == NetworkCostType::Fixed || c == NetworkCostType::Variable)
}

/// What this user may still write where the folder is.
pub fn free_on(folder: &std::path::Path) -> Option<u64> {
    let mut free = 0_u64;
    // SAFETY: the pointer is to our own value.
    unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok()?;
    Some(free)
}

/// The highest clock without a boost, over all threads. Not `~MHz` in the registry: that is the rate of a timer, 3072 for one of 2500.
fn mhz(threads: u32) -> u32 {
    let mut all = vec![PROCESSOR_POWER_INFORMATION::default(); threads as usize];
    let size = size_of_val(all.as_slice()) as u32;
    // SAFETY: one entry for each thread, as it asks for, and the size is that of our buffer.
    let done = unsafe { CallNtPowerInformation(ProcessorInformation, None, 0, Some(all.as_mut_ptr().cast()), size) };
    if done.is_ok() { all.iter().map(|p| p.MaxMhz).max().unwrap_or(0) } else { 0 }
}

#[cfg(target_arch = "x86_64")]
fn avx2() -> bool {
    std::arch::is_x86_feature_detected!("avx2")
}

#[cfg(not(target_arch = "x86_64"))]
fn avx2() -> bool {
    false
}

/// Cores, fast cores, threads: over all processor groups, not only that of this process.
fn cores() -> (u32, u32, u32) {
    let mut size = 0_u32;
    // SAFETY: without a buffer it only tells the size.
    let _ = unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut size) };
    // In words of 8 bytes, so that the entries stand where they have to.
    let mut buffer = vec![0_u64; (size as usize).div_ceil(8)];
    let first = buffer.as_mut_ptr().cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
    // SAFETY: the buffer has the size Windows asked for.
    if unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, Some(first), &mut size) }.is_err() {
        return (0, 0, 0);
    }
    let mut found: Vec<(u8, u32)> = Vec::new();
    let mut at = 0_usize;
    while at + 8 <= size as usize {
        // SAFETY: Windows wrote whole entries up to `size`; each tells its own length. A core has one group.
        unsafe {
            let entry = first.cast::<u8>().add(at).cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>();
            let core = &raw const (*entry).Anonymous.Processor;
            found.push(((*core).EfficiencyClass, (*core).GroupMask[0].Mask.count_ones()));
            match (*entry).Size {
                0 => break,
                long => at += long as usize,
            }
        }
    }
    let best = found.iter().map(|c| c.0).max().unwrap_or(0);
    let fast = found.iter().filter(|c| c.0 == best).count();
    (found.len() as u32, fast as u32, found.iter().map(|c| c.1).sum())
}

fn ram() -> u64 {
    let mut now = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
    // SAFETY: the length is set, as it asks for.
    unsafe { GlobalMemoryStatusEx(&mut now) }.map_or(0, |()| now.ullTotalPhys)
}

fn gpus() -> Vec<Gpu> {
    // SAFETY: plain calls into Windows; each object is released when it is dropped.
    let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else { return Vec::new() };
    let sorted = factory.cast::<IDXGIFactory6>().ok();
    let get = |i: u32| -> windows::core::Result<IDXGIAdapter1> {
        // SAFETY: as above.
        unsafe {
            match &sorted {
                Some(f) => f.EnumAdapterByGpuPreference(i, DXGI_GPU_PREFERENCE_HIGH_PERFORMANCE),
                None => factory.EnumAdapters1(i),
            }
        }
    };
    let (mut seen, mut all) = (Vec::new(), Vec::new());
    for adapter in (0..32).map_while(|i| get(i).ok()) {
        // SAFETY: as above.
        let Ok(about) = (unsafe { adapter.GetDesc1() }) else { continue };
        let id = (about.AdapterLuid.HighPart, about.AdapterLuid.LowPart);
        if about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 || seen.contains(&id) {
            continue;
        }
        seen.push(id);
        let (name, vram) = (text(&about.Description), about.DedicatedVideoMemory as u64);
        let maker = match about.VendorId {
            0x10de => Some(Maker::Nvidia),
            0x1002 | 0x1022 => Some(Maker::Amd),
            0x8086 => Some(Maker::Intel),
            _ => None,
        };
        let card = maker.and_then(|m| card(m, &name, vram as f64 / (1_u64 << 30) as f64));
        all.push(Gpu { name, vram, card });
    }
    all
}

/// `DRIVE_FIXED` of Windows.
const FIXED: u32 = 3;

fn drives() -> Vec<Drive> {
    // SAFETY: no arguments.
    let there = unsafe { GetLogicalDrives() };
    (0..26_u8).filter(|i| there & 1 << i != 0).filter_map(|i| drive(char::from(b'A' + i))).collect()
}

fn drive(letter: char) -> Option<Drive> {
    let root = HSTRING::from(format!(r"{letter}:\"));
    let (mut free, mut size) = (0_u64, 0_u64);
    // SAFETY: the pointers are to our own values.
    unsafe {
        if GetDriveTypeW(&root) != FIXED {
            return None;
        }
        GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut size), None).ok()?;
    }
    Some(Drive { letter, size, free, ssd: ssd(letter) })
}

/// Whether it has no head that has to move. Asked without the right to read the drive, so no admin rights are needed.
fn ssd(letter: char) -> Option<bool> {
    let path = HSTRING::from(format!(r"\\.\{letter}:"));
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceSeekPenaltyProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut answer = DEVICE_SEEK_PENALTY_DESCRIPTOR::default();
    let mut got = 0_u32;
    // SAFETY: the sizes are those of our own values, and the handle is closed.
    let done = unsafe {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
        let none = FILE_FLAGS_AND_ATTRIBUTES(0);
        let on: HANDLE = CreateFileW(PCWSTR(path.as_ptr()), 0, share, None, OPEN_EXISTING, none, None).ok()?;
        let done = DeviceIoControl(
            on,
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some((&raw const query).cast()),
            size_of_val(&query) as u32,
            Some((&raw mut answer).cast()),
            size_of_val(&answer) as u32,
            Some(&mut got),
            None,
        );
        let _ = CloseHandle(on);
        done
    };
    (done.is_ok() && got as usize >= size_of_val(&answer)).then_some(!answer.IncursSeekPenalty)
}

fn text(from: &[u16]) -> String {
    let end = from.iter().position(|c| *c == 0).unwrap_or(from.len());
    String::from_utf16_lossy(&from[..end]).trim().to_owned()
}
