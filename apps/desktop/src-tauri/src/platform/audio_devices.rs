use std::process::{Command, Stdio};

use serde::Serialize;

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct AudioInputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    pub is_bluetooth: bool,
}

fn looks_like_bluetooth_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    lower.contains("airpods")
        || lower.contains("bluetooth")
        || lower.contains("hands-free")
        || lower.contains("headset")
        || lower.contains("buds")
        || lower.contains("wh-1000")
        || lower.contains("wf-1000")
        || lower.contains("bose")
        || lower.contains("jabra")
}

/// Returns true when running on a macOS laptop with the lid closed (clamshell mode).
pub fn is_clamshell_closed() -> bool {
    #[cfg(target_os = "macos")]
    {
        let Ok(out) = Command::new("ioreg")
            .args(["-r", "-k", "AppleClamshellState", "-d", "4"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return false;
        };
        if !out.status.success() {
            return false;
        }
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines().any(|line| {
            line.contains("AppleClamshellState") && line.to_lowercase().contains("= yes")
        })
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Lists available OS audio input devices (microphones), flagging the system default and Bluetooth headsets.
pub fn list_audio_inputs() -> Vec<AudioInputDevice> {
    #[cfg(target_os = "macos")]
    {
        list_macos_audio_inputs()
    }
    #[cfg(target_os = "linux")]
    {
        let default_name = detect_default_microphone_name();
        let Ok(output) = Command::new("pactl")
            .args(["list", "short", "sources"])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| {
                let mut cols = line.split('\t');
                let _idx = cols.next()?;
                let name = cols.next()?.trim();
                if name.is_empty() || name.ends_with(".monitor") {
                    return None;
                }
                Some(AudioInputDevice {
                    id: name.to_owned(),
                    name: name.to_owned(),
                    is_default: default_name.as_deref() == Some(name),
                    is_bluetooth: name.contains("bluez") || looks_like_bluetooth_name(name),
                })
            })
            .collect()
    }
    #[cfg(windows)]
    {
        // Lightweight PowerShell WMI query for active audio capture endpoints without extra crates.
        let Ok(output) = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "Get-CimInstance Win32_SoundDevice | Where-Object { $_.Status -eq 'OK' } | Select-Object -ExpandProperty Name",
            ])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            return Vec::new();
        };
        if !output.status.success() {
            return Vec::new();
        }
        let mut devices = Vec::new();
        for (idx, line) in String::from_utf8_lossy(&output.stdout).lines().enumerate() {
            let name = line.trim();
            if name.is_empty() {
                continue;
            }
            devices.push(AudioInputDevice {
                id: name.to_owned(),
                name: name.to_owned(),
                is_default: idx == 0,
                is_bluetooth: looks_like_bluetooth_name(name),
            });
        }
        devices
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        Vec::new()
    }
}

#[cfg(target_os = "macos")]
pub(super) mod macos_core_audio {
    use std::ffi::{c_char, c_void, CStr};

    #[repr(C)]
    pub struct AudioObjectPropertyAddress {
        pub m_selector: u32,
        pub m_scope: u32,
        pub m_element: u32,
    }

    #[repr(C)]
    struct AudioBuffer {
        m_number_channels: u32,
        m_data_byte_size: u32,
        m_data: *mut c_void,
    }

    #[repr(C)]
    struct AudioBufferListPrefix {
        m_number_buffers: u32,
        m_first_buffer: AudioBuffer,
    }

    pub fn device_has_input_channels(id: u32) -> bool {
        let cfg_addr = AudioObjectPropertyAddress {
            m_selector: K_STREAM_CFG,
            m_scope: K_SCOPE_INPUT,
            m_element: 0,
        };
        let mut cfg_size: u32 = 0;
        let ok_size = unsafe {
            AudioObjectGetPropertyDataSize(id, &cfg_addr, 0, std::ptr::null(), &mut cfg_size)
        };
        if ok_size != 0 || (cfg_size as usize) < std::mem::size_of::<u32>() {
            return false;
        }
        // Allocate an 8-byte aligned buffer for C AudioBufferList (contains pointer fields).
        let words = (cfg_size as usize).div_ceil(std::mem::size_of::<u64>());
        let mut cfg_buf = vec![0_u64; words];
        let mut io_cfg_size = (words * std::mem::size_of::<u64>()) as u32;
        let ok_cfg = unsafe {
            AudioObjectGetPropertyData(
                id,
                &cfg_addr,
                0,
                std::ptr::null(),
                &mut io_cfg_size,
                cfg_buf.as_mut_ptr().cast(),
            )
        };
        if ok_cfg != 0 || (io_cfg_size as usize) < std::mem::size_of::<u32>() {
            return false;
        }
        let first_word = cfg_buf[0].to_ne_bytes();
        let num_buffers =
            u32::from_ne_bytes([first_word[0], first_word[1], first_word[2], first_word[3]])
                as usize;
        if num_buffers == 0 {
            return false;
        }
        let buf_offset = std::mem::offset_of!(AudioBufferListPrefix, m_first_buffer);
        let buf_stride = std::mem::size_of::<AudioBuffer>();
        let raw_bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(
                cfg_buf.as_ptr().cast::<u8>(),
                (io_cfg_size as usize).min(cfg_buf.len() * std::mem::size_of::<u64>()),
            )
        };
        let mut total_channels: u32 = 0;
        for idx in 0..num_buffers {
            let off = buf_offset.saturating_add(idx.saturating_mul(buf_stride));
            let Some(ch_bytes) = raw_bytes.get(off..off + 4) else {
                break;
            };
            let ch = u32::from_ne_bytes([ch_bytes[0], ch_bytes[1], ch_bytes[2], ch_bytes[3]]);
            total_channels = total_channels.saturating_add(ch);
        }
        total_channels > 0
    }

    #[link(name = "CoreAudio", kind = "framework")]
    extern "C" {
        pub fn AudioObjectGetPropertyDataSize(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            out_data_size: *mut u32,
        ) -> i32;
        pub fn AudioObjectGetPropertyData(
            in_object_id: u32,
            in_address: *const AudioObjectPropertyAddress,
            in_qualifier_data_size: u32,
            in_qualifier_data: *const c_void,
            io_data_size: *mut u32,
            out_data: *mut c_void,
        ) -> i32;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        pub fn CFStringGetCString(
            the_string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        pub fn CFRelease(cf: *const c_void);
    }

    pub const K_SYS: u32 = 1;
    pub const K_DEVICES: u32 = 0x6465_7623; // 'dev#'
    pub const K_DEFAULT_IN: u32 = 0x6449_6e20; // 'dIn '
    pub const K_NAME: u32 = 0x6c6e_616d; // 'lnam'
    pub const K_UID: u32 = 0x7569_6420; // 'uid '
    pub const K_STREAM_CFG: u32 = 0x736c_6179; // 'slay'
    pub const K_TRANSPORT: u32 = 0x7472_616e; // 'tran'
    pub const K_SCOPE_GLOBAL: u32 = 0x676c_6f62; // 'glob'
    pub const K_SCOPE_INPUT: u32 = 0x696e_7074; // 'inpt'
    pub const K_TRANSPORT_BT: u32 = 0x626c_7565; // 'blue'
    pub const K_TRANSPORT_BTLE: u32 = 0x626c_6561; // 'blea'
    pub const K_DEVICE_IS_RUNNING_SOMEWHERE: u32 = 0x676f_6e65; // 'gone'
    const K_UTF8: u32 = 0x0800_0100;

    pub fn any_input_device_running() -> bool {
        let dev_addr = AudioObjectPropertyAddress {
            m_selector: K_DEVICES,
            m_scope: K_SCOPE_GLOBAL,
            m_element: 0,
        };
        let mut data_size: u32 = 0;
        let size_status = unsafe {
            AudioObjectGetPropertyDataSize(K_SYS, &dev_addr, 0, std::ptr::null(), &mut data_size)
        };
        if size_status != 0 || data_size == 0 {
            return false;
        }
        let count = (data_size as usize) / std::mem::size_of::<u32>();
        if count == 0 {
            return false;
        }
        let mut ids = vec![0_u32; count];
        let mut io_size = (count * std::mem::size_of::<u32>()) as u32;
        if unsafe {
            AudioObjectGetPropertyData(
                K_SYS,
                &dev_addr,
                0,
                std::ptr::null(),
                &mut io_size,
                ids.as_mut_ptr().cast(),
            )
        } != 0
        {
            return false;
        }
        let actual = ((io_size as usize) / std::mem::size_of::<u32>()).min(ids.len());
        ids.truncate(actual);
        for id in ids {
            if !device_has_input_channels(id) {
                continue;
            }
            let run_addr = AudioObjectPropertyAddress {
                m_selector: K_DEVICE_IS_RUNNING_SOMEWHERE,
                m_scope: K_SCOPE_INPUT,
                m_element: 0,
            };
            let mut running: u32 = 0;
            let mut run_size = std::mem::size_of::<u32>() as u32;
            let ok = unsafe {
                AudioObjectGetPropertyData(
                    id,
                    &run_addr,
                    0,
                    std::ptr::null(),
                    &mut run_size,
                    (&mut running as *mut u32).cast(),
                )
            };
            if ok == 0 && running != 0 {
                return true;
            }
        }
        false
    }

    pub fn default_input_device_id() -> u32 {
        let mut default_id: u32 = 0;
        let mut def_size = std::mem::size_of::<u32>() as u32;
        let def_addr = AudioObjectPropertyAddress {
            m_selector: K_DEFAULT_IN,
            m_scope: K_SCOPE_GLOBAL,
            m_element: 0,
        };
        unsafe {
            let _ = AudioObjectGetPropertyData(
                K_SYS,
                &def_addr,
                0,
                std::ptr::null(),
                &mut def_size,
                (&mut default_id as *mut u32).cast(),
            );
        }
        default_id
    }

    pub fn read_cf_string(device_id: u32, selector: u32) -> Option<String> {
        let mut cf_str: *const c_void = std::ptr::null();
        let mut size = std::mem::size_of::<*const c_void>() as u32;
        let addr = AudioObjectPropertyAddress {
            m_selector: selector,
            m_scope: K_SCOPE_GLOBAL,
            m_element: 0,
        };
        let status = unsafe {
            AudioObjectGetPropertyData(
                device_id,
                &addr,
                0,
                std::ptr::null(),
                &mut size,
                (&mut cf_str as *mut *const c_void).cast(),
            )
        };
        if status != 0 || cf_str.is_null() {
            return None;
        }
        let mut buf = vec![0_u8; 512];
        let ok = unsafe {
            let converted =
                CFStringGetCString(cf_str, buf.as_mut_ptr().cast(), buf.len() as isize, K_UTF8);
            CFRelease(cf_str);
            converted != 0
        };
        if !ok {
            return None;
        }
        let s = unsafe { CStr::from_ptr(buf.as_ptr().cast()) }
            .to_string_lossy()
            .trim()
            .to_owned();
        (!s.is_empty()).then_some(s)
    }
}

#[cfg(target_os = "macos")]
fn list_macos_audio_inputs() -> Vec<AudioInputDevice> {
    use macos_core_audio::*;

    let default_id = default_input_device_id();
    let dev_addr = AudioObjectPropertyAddress {
        m_selector: K_DEVICES,
        m_scope: K_SCOPE_GLOBAL,
        m_element: 0,
    };
    let mut data_size: u32 = 0;
    let size_status = unsafe {
        AudioObjectGetPropertyDataSize(K_SYS, &dev_addr, 0, std::ptr::null(), &mut data_size)
    };
    if size_status != 0 || data_size == 0 {
        return Vec::new();
    }
    let count = (data_size as usize) / std::mem::size_of::<u32>();
    if count == 0 {
        return Vec::new();
    }
    let mut ids = vec![0_u32; count];
    let mut io_data_size = (count * std::mem::size_of::<u32>()) as u32;
    let list_status = unsafe {
        AudioObjectGetPropertyData(
            K_SYS,
            &dev_addr,
            0,
            std::ptr::null(),
            &mut io_data_size,
            ids.as_mut_ptr().cast(),
        )
    };
    if list_status != 0 {
        return Vec::new();
    }
    let actual_count = ((io_data_size as usize) / std::mem::size_of::<u32>()).min(ids.len());
    ids.truncate(actual_count);

    let mut out = Vec::new();
    for id in ids {
        if !device_has_input_channels(id) {
            continue;
        }

        let Some(name) = read_cf_string(id, K_NAME) else {
            continue;
        };
        let uid = read_cf_string(id, K_UID).unwrap_or_else(|| name.clone());

        let mut transport: u32 = 0;
        let mut t_size = std::mem::size_of::<u32>() as u32;
        let t_addr = AudioObjectPropertyAddress {
            m_selector: K_TRANSPORT,
            m_scope: K_SCOPE_GLOBAL,
            m_element: 0,
        };
        unsafe {
            let _ = AudioObjectGetPropertyData(
                id,
                &t_addr,
                0,
                std::ptr::null(),
                &mut t_size,
                (&mut transport as *mut u32).cast(),
            );
        }
        let is_bluetooth = transport == K_TRANSPORT_BT
            || transport == K_TRANSPORT_BTLE
            || looks_like_bluetooth_name(&name);

        out.push(AudioInputDevice {
            id: uid,
            name,
            is_default: id == default_id,
            is_bluetooth,
        });
    }
    out
}

/// Returns the current OS default input microphone device name, if available.
pub fn detect_default_microphone_name() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        detect_macos_default_microphone_name()
    }
    #[cfg(target_os = "linux")]
    {
        let output = Command::new("pactl")
            .arg("get-default-source")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        let name = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        if name.is_empty() || name.ends_with(".monitor") {
            return None;
        }
        Some(name)
    }
    #[cfg(windows)]
    {
        None
    }
}

#[cfg(target_os = "macos")]
fn detect_macos_default_microphone_name() -> Option<String> {
    let device_id = macos_core_audio::default_input_device_id();
    if device_id == 0 {
        return None;
    }
    macos_core_audio::read_cf_string(device_id, macos_core_audio::K_NAME)
}
