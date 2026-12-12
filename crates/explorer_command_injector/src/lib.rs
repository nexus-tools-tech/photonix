#![cfg(target_os = "windows")]

use std::{
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
    sync::atomic::{AtomicPtr, Ordering},
};

use windows::{
    Win32::{
        Foundation::{
            BOOL, CLASS_E_CLASSNOTAVAILABLE, E_FAIL, E_INVALIDARG, E_NOTIMPL,
            ERROR_INSUFFICIENT_BUFFER, GetLastError, HINSTANCE, HMODULE, MAX_PATH,
        },
        Globalization::u_strlen,
        System::{
            Com::{CoTaskMemFree, IBindCtx, IClassFactory, IClassFactory_Impl},
            LibraryLoader::GetModuleFileNameW,
            SystemServices::DLL_PROCESS_ATTACH,
        },
        UI::Shell::{
            ECF_DEFAULT, ECS_ENABLED, IEnumExplorerCommand, IExplorerCommand,
            IExplorerCommand_Impl, IShellItem, IShellItemArray, SHStrDupW, SIGDN_FILESYSPATH,
        },
    },
    core::{GUID, HRESULT, HSTRING, Interface, Result, implement},
};

static DLL_INSTANCE: AtomicPtr<core::ffi::c_void> = AtomicPtr::new(std::ptr::null_mut());

#[no_mangle]
extern "system" fn DllMain(
    hinstdll: HINSTANCE,
    fdwreason: u32,
    _lpvreserved: *mut core::ffi::c_void,
) -> bool {
    if fdwreason == DLL_PROCESS_ATTACH {
        DLL_INSTANCE.store(hinstdll.0, Ordering::Release);
    }
    true
}

#[implement(IExplorerCommand)]
struct ExplorerCommandInjector;

#[allow(non_snake_case)]
impl IExplorerCommand_Impl for ExplorerCommandInjector_Impl {
    fn GetTitle(&self, psiitemarray: Option<&IShellItemArray>) -> Result<windows_core::PWSTR> {
        let title = if should_use_open_title(psiitemarray) {
            HSTRING::from("Open with Photonix")
        } else {
            HSTRING::from("Edit with Photonix")
        };

        unsafe { SHStrDupW(&title) }
    }

    fn GetIcon(&self, _: Option<&IShellItemArray>) -> Result<windows_core::PWSTR> {
        let Some(exe) = get_photonix_exe_path() else {
            return Err(E_FAIL.into());
        };
        let icon_location = format_icon_location(&exe);
        unsafe { SHStrDupW(&HSTRING::from(icon_location)) }
    }

    fn GetToolTip(&self, _: Option<&IShellItemArray>) -> Result<windows_core::PWSTR> {
        Err(E_NOTIMPL.into())
    }

    fn GetCanonicalName(&self) -> Result<windows_core::GUID> {
        Ok(MODULE_ID)
    }

    fn GetState(&self, _: Option<&IShellItemArray>, _: BOOL) -> Result<u32> {
        Ok(ECS_ENABLED.0 as _)
    }

    fn Invoke(&self, psiitemarray: Option<&IShellItemArray>, _: Option<&IBindCtx>) -> Result<()> {
        let Some(exe) = get_photonix_exe_path() else {
            return Err(E_FAIL.into());
        };

        let (item_count, file_args) = match psiitemarray {
            Some(items) => {
                let count = unsafe { items.GetCount()? };
                let mut paths = Vec::new();
                for idx in 0..count {
                    let item = unsafe { items.GetItemAt(idx)? };
                    if let Some(path) = shell_item_fs_path(&item) {
                        paths.push(path);
                    }
                }
                (count, paths)
            }
            None => (0, Vec::new()),
        };

        if !file_args.is_empty() {
            let mut cmd = std::process::Command::new(&exe);
            for arg in file_args {
                cmd.arg(arg);
            }
            cmd.spawn().map_err(|_| E_INVALIDARG)?;
        } else if item_count == 0 {
            // Directory\Background invocations may provide an empty/absent selection array.
            std::process::Command::new(&exe)
                .spawn()
                .map_err(|_| E_INVALIDARG)?;
        }

        Ok(())
    }

    fn GetFlags(&self) -> Result<u32> {
        Ok(ECF_DEFAULT.0 as _)
    }

    fn EnumSubCommands(&self) -> Result<IEnumExplorerCommand> {
        Err(E_NOTIMPL.into())
    }
}

#[implement(IClassFactory)]
struct ExplorerCommandInjectorFactory;

impl IClassFactory_Impl for ExplorerCommandInjectorFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Option<&windows_core::IUnknown>,
        riid: *const windows_core::GUID,
        ppvobject: *mut *mut core::ffi::c_void,
    ) -> Result<()> {
        if ppvobject.is_null() || riid.is_null() {
            return Err(windows::Win32::Foundation::E_POINTER.into());
        }

        unsafe {
            *ppvobject = std::ptr::null_mut();
        }

        if punkouter.is_none() {
            let factory: IExplorerCommand = ExplorerCommandInjector {}.into();
            unsafe { factory.query(riid, ppvobject).ok() }
        } else {
            Err(E_INVALIDARG.into())
        }
    }

    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

const MODULE_ID: GUID = GUID::from_u128(0xae6071cf_bf0f_4ad0_a94b_59aa85815c9e);

#[no_mangle]
extern "system" fn DllGetClassObject(
    class_id: *const GUID,
    iid: *const GUID,
    out: *mut *mut std::ffi::c_void,
) -> HRESULT {
    if out.is_null() || class_id.is_null() || iid.is_null() {
        return E_INVALIDARG;
    }

    unsafe {
        *out = std::ptr::null_mut();
    }
    let class_id = unsafe { *class_id };
    if class_id == MODULE_ID {
        let instance: IClassFactory = ExplorerCommandInjectorFactory {}.into();
        unsafe { instance.query(iid, out) }
    } else {
        CLASS_E_CLASSNOTAVAILABLE
    }
}

fn get_photonix_exe_path() -> Option<String> {
    // 1. Check relative to DLL location (e.g. <install_dir>/appx/dll -> <install_dir>/photonix.exe)
    if let Some(dll_folder) = get_dll_folder() {
        let candidate = dll_folder.join("photonix.exe");
        if candidate.exists() {
            return Some(candidate.to_string_lossy().into_owned());
        }
        if let Some(parent) = dll_folder.parent() {
            let candidate = parent.join("photonix.exe");
            if candidate.exists() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }

    // 2. Check LocalAppData default install directory
    if let Some(local_appdata) = std::env::var_os("LOCALAPPDATA") {
        let candidate = PathBuf::from(&local_appdata).join("Photonix").join("photonix.exe");
        if candidate.exists() {
            return Some(candidate.to_string_lossy().into_owned());
        }
        // 3. Check MSIX AppExecutionAlias
        let alias = PathBuf::from(&local_appdata).join("Microsoft").join("WindowsApps").join("photonix.exe");
        if alias.exists() {
            return Some(alias.to_string_lossy().into_owned());
        }
    }

    None
}

fn should_use_open_title(psiitemarray: Option<&IShellItemArray>) -> bool {
    let Some(items) = psiitemarray else {
        return true;
    };
    let Ok(count) = (unsafe { items.GetCount() }) else {
        return true;
    };
    if count == 0 {
        return true;
    }
    let Ok(item) = (unsafe { items.GetItemAt(0) }) else {
        return false;
    };
    shell_item_fs_path(&item).is_some_and(|path| Path::new(&path).is_dir())
}

fn shell_item_fs_path(item: &IShellItem) -> Option<String> {
    let pwstr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH).ok()? };
    let path_str = unsafe { pwstr.to_string().ok() };
    unsafe { CoTaskMemFree(Some(pwstr.0.cast())) };
    path_str
}

fn format_icon_location(exe_path: &str) -> String {
    format!("{exe_path},0")
}

fn get_dll_folder() -> Option<PathBuf> {
    let mut buf = vec![0u16; MAX_PATH as usize];
    let module = HMODULE(DLL_INSTANCE.load(Ordering::Acquire));
    unsafe { GetModuleFileNameW(module, &mut buf) };

    while unsafe { GetLastError() } == ERROR_INSUFFICIENT_BUFFER {
        buf = vec![0u16; buf.len() * 2];
        unsafe { GetModuleFileNameW(module, &mut buf) };
    }
    let len = unsafe { u_strlen(buf.as_ptr()) };
    let path: PathBuf = std::ffi::OsString::from_wide(&buf[..len as usize])
        .into_string()
        .ok()?
        .into();
    path.parent().map(|p| p.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_name_is_non_zero_module_id() {
        assert_ne!(MODULE_ID, GUID::zeroed());
        let cmd: IExplorerCommand = ExplorerCommandInjector {}.into();
        let canonical = unsafe { cmd.GetCanonicalName() }.expect("canonical name");
        assert_eq!(canonical, MODULE_ID);
    }

    #[test]
    fn empty_selection_defaults_to_open_title() {
        assert!(should_use_open_title(None));
    }

    #[test]
    fn icon_location_appends_resource_index() {
        assert_eq!(
            format_icon_location(r"C:\Program Files\Photonix\photonix.exe"),
            r"C:\Program Files\Photonix\photonix.exe,0"
        );
    }
}
