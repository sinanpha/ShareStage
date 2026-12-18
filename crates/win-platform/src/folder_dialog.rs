use std::ffi::{c_void, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows::core::{HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{ERROR_CANCELLED, HWND, RPC_E_CHANGED_MODE, S_FALSE, S_OK};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx,
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    FileOpenDialog, IFileOpenDialog, IShellItem, SHCreateItemFromParsingName, FOS_FORCEFILESYSTEM,
    FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
};

struct ComInitGuard {
    should_uninit: bool,
}

impl ComInitGuard {
    fn init_sta() -> Option<Self> {
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr == S_OK || hr == S_FALSE {
            Some(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Some(Self {
                should_uninit: false,
            })
        } else {
            tracing::warn!(hresult = ?hr, "CoInitializeEx failed before folder picker");
            None
        }
    }
}

impl Drop for ComInitGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            unsafe {
                CoUninitialize();
            }
        }
    }
}

struct CoTaskMemPwstr(PWSTR);

impl Drop for CoTaskMemPwstr {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CoTaskMemFree(Some(self.0 .0 as *const c_void));
            }
        }
    }
}

/// Opens a native Windows folder picker dialog (`IFileOpenDialog` with `FOS_PICKFOLDERS`).
/// Returns `None` if the user cancels or if the dialog cannot be shown.
pub fn pick_folder_dialog(owner: isize, initial: Option<&Path>) -> Option<PathBuf> {
    let _com = ComInitGuard::init_sta()?;

    let dialog: IFileOpenDialog =
        unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;

    let existing = unsafe { dialog.GetOptions() }.ok()?;
    unsafe { dialog.SetOptions(existing | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM) }.ok()?;

    if let Some(dir) = initial.filter(|p| !p.as_os_str().is_empty()) {
        let wide: Vec<u16> = dir
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        if let Ok(item) = unsafe {
            SHCreateItemFromParsingName::<_, _, IShellItem>(
                PCWSTR(wide.as_ptr()),
                None::<&IBindCtx>,
            )
        } {
            let _ = unsafe { dialog.SetFolder(&item) };
        }
    }

    let owner_hwnd = (owner != 0).then_some(HWND(owner as *mut c_void));
    if let Err(err) = unsafe { dialog.Show(owner_hwnd) } {
        if err.code() != HRESULT::from_win32(ERROR_CANCELLED.0) {
            tracing::warn!(error = ?err, "IFileOpenDialog::Show failed");
        }
        return None;
    }

    let item = unsafe { dialog.GetResult() }.ok()?;
    let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
    let _pwstr_guard = CoTaskMemPwstr(pwstr);

    let wide = unsafe { pwstr.as_wide() };
    if wide.is_empty() {
        return None;
    }
    Some(PathBuf::from(OsString::from_wide(wide)))
}
