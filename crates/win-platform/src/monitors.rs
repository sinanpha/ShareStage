use core_domain::MonitorInfo;
use std::mem::size_of;
use windows::core::BOOL;
use windows::Win32::Devices::Display::{
    GetDisplayConfigBufferSizes, QueryDisplayConfig, SetDisplayConfig, DISPLAYCONFIG_MODE_INFO,
    DISPLAYCONFIG_PATH_INFO, QDC_ALL_PATHS, SDC_APPLY, SDC_TOPOLOGY_EXTEND,
};
use windows::Win32::Foundation::{LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;

/// Enumerates all attached display monitors along with their effective DPI (defaulting to 96 on query failure).
pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors = Vec::new();
    let ok = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(enum_monitor_proc),
            LPARAM(&raw mut monitors as isize),
        )
    };
    if !ok.as_bool() {
        tracing::warn!("EnumDisplayMonitors returned false");
    }
    monitors
}

unsafe extern "system" fn enum_monitor_proc(
    hmonitor: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    if lparam.0 == 0 {
        return BOOL(0);
    }
    let monitors = &mut *(lparam.0 as *mut Vec<MonitorInfo>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;

    if GetMonitorInfoW(hmonitor, (&raw mut info).cast::<MONITORINFO>()).as_bool() {
        let rc = info.monitorInfo.rcMonitor;
        let width = (rc.right as i64 - rc.left as i64).max(0) as u32;
        let height = (rc.bottom as i64 - rc.top as i64).max(0) as u32;
        let is_primary = (info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY) != 0;

        let nul_pos = info
            .szDevice
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(info.szDevice.len());
        let device_name = String::from_utf16_lossy(&info.szDevice[..nul_pos]);

        let mut dpi_x: u32 = 96;
        let mut dpi_y: u32 = 96;
        let dpi = if GetDpiForMonitor(hmonitor, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y).is_ok()
            && dpi_x > 0
        {
            dpi_x
        } else {
            96
        };

        monitors.push(MonitorInfo {
            device_name,
            left: rc.left,
            top: rc.top,
            width,
            height,
            is_primary,
            dpi,
        });
    }

    BOOL(1)
}

/// Picks the target HDMI monitor, preferring `preferred_device` if non-primary, else the first non-primary monitor.
pub fn pick_hdmi_monitor<'a>(
    monitors: &'a [MonitorInfo],
    preferred_device: &str,
) -> Option<&'a MonitorInfo> {
    if !preferred_device.is_empty() {
        if let Some(preferred) = monitors
            .iter()
            .find(|m| !m.is_primary && m.device_name == preferred_device)
        {
            return Some(preferred);
        }
    }
    monitors.iter().find(|m| !m.is_primary)
}

/// How many displays are plugged in, also those Windows mirrors (Duplicate) or leaves off
/// (PC screen only), which `enumerate_monitors` does not list.
pub fn connected_display_count() -> usize {
    let (mut path_count, mut mode_count) = (0u32, 0u32);
    // SAFETY: the buffers are as long as the counts passed with them.
    let paths = unsafe {
        if GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut path_count, &mut mode_count).is_err() {
            return 0;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); path_count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); mode_count as usize];
        if QueryDisplayConfig(
            QDC_ALL_PATHS,
            &mut path_count,
            paths.as_mut_ptr(),
            &mut mode_count,
            modes.as_mut_ptr(),
            None,
        )
        .is_err()
        {
            return 0;
        }
        paths.truncate(path_count as usize);
        paths
    };
    let mut targets: Vec<_> = paths
        .iter()
        .map(|p| &p.targetInfo)
        .filter(|t| t.targetAvailable.as_bool())
        .map(|t| (t.adapterId.HighPart, t.adapterId.LowPart, t.id))
        .collect();
    targets.sort_unstable();
    targets.dedup();
    targets.len()
}

/// Switches Windows to Extend, as Win+P does. Takes up to a few seconds: not for the UI thread.
pub fn extend_displays() -> bool {
    // SAFETY: a topology switch takes no path or mode arrays.
    let status = unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) };
    if status != 0 {
        tracing::warn!(status, "extend_displays_failed");
    }
    status == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_hdmi_monitor_prefers_saved_device_else_first_non_primary() {
        let mons = vec![
            MonitorInfo {
                device_name: "DISPLAY1".into(),
                left: 0,
                top: 0,
                width: 1920,
                height: 1080,
                is_primary: true,
                dpi: 144,
            },
            MonitorInfo {
                device_name: "DISPLAY2".into(),
                left: 1920,
                top: 0,
                width: 1920,
                height: 1080,
                is_primary: false,
                dpi: 96,
            },
            MonitorInfo {
                device_name: "DISPLAY3".into(),
                left: 3840,
                top: 0,
                width: 1280,
                height: 720,
                is_primary: false,
                dpi: 96,
            },
        ];
        assert_eq!(
            pick_hdmi_monitor(&mons, "").unwrap().device_name,
            "DISPLAY2"
        );
        assert_eq!(
            pick_hdmi_monitor(&mons, "DISPLAY3").unwrap().device_name,
            "DISPLAY3"
        );
        assert_eq!(
            pick_hdmi_monitor(&mons, "MISSING").unwrap().device_name,
            "DISPLAY2"
        );
        assert_eq!(pick_hdmi_monitor(&mons[..1], ""), None);
        assert_eq!(pick_hdmi_monitor(&mons[..1], "DISPLAY1"), None);
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn enumerate_monitors_reports_valid_dimensions_and_dpi() {
        let mons = enumerate_monitors();
        for mon in &mons {
            assert!(!mon.device_name.is_empty());
            assert!(mon.width > 0);
            assert!(mon.height > 0);
            assert!(mon.dpi >= 96 || mon.dpi > 0);
        }
    }
}
