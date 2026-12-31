//! Only load the optional, independently installed system runtime. Never
//! consult PATH, the current directory, project files, or network locations.
use super::{Crop, Request, abi};
use anyhow::{Context, Result, ensure};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Component, PathBuf},
    ptr::NonNull,
    sync::Mutex,
};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::{
            Com::CoTaskMemFree,
            LibraryLoader::{
                GetProcAddress, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
                LoadLibraryExW,
            },
        },
        UI::Shell::{FOLDERID_ProgramFilesX64, KF_FLAG_DEFAULT, SHGetKnownFolderPath},
    },
    core::{HSTRING, s},
};

fn path() -> Result<PathBuf> {
    // Get the trusted system location from the shell, not an overridable
    // ProgramFiles variable. Release the shell-allocated string immediately.
    let root = unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_ProgramFilesX64, KF_FLAG_DEFAULT, None)?;
        let s = OsString::from_wide(p.as_wide());
        CoTaskMemFree(Some(p.0.cast()));
        PathBuf::from(s)
    };
    let ndi = root.join("NDI");
    let canonical = root.canonicalize()?.join("NDI");
    for v in [6, 5] {
        let installed = ndi.join(format!("NDI {v} Runtime"));
        let hint = std::env::var_os(format!("NDI_RUNTIME_DIR_V{v}")).map(PathBuf::from);
        for folder in [hint, Some(installed.join(format!("v{v}"))), Some(installed)]
            .into_iter()
            .flatten()
        {
            if !folder.starts_with(&ndi) || folder.components().any(|c| c == Component::ParentDir) {
                continue;
            }
            let file = folder.join("Processing.NDI.Lib.x64.dll");
            if let Ok(p) = file.canonicalize()
                && p.starts_with(&canonical)
                && p.file_name() == file.file_name()
                && p.is_file()
            {
                return Ok(p);
            }
        }
    }
    anyhow::bail!(
        "Install the official NDI 6 Runtime for Windows x64 under Program Files, then restart FreeShow."
    )
}
struct Module(HMODULE);
impl Drop for Module {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}

// NDIlib_destroy is process-wide. The sender, finder and receiver can
// overlap on different workers. Serialize initialization and final release.
static RUNTIME: Mutex<Option<Loaded>> = Mutex::new(None);
struct Loaded {
    _module: Module,
    api: NonNull<abi::Api>,
    shutdown: abi::Shutdown,
    users: usize,
}
// The handle is a process-wide Windows DLL, not a COM object. Its table is
// immutable until FreeLibrary. Individual SDK instances stay on their workers.
unsafe impl Send for Loaded {}
impl Drop for Loaded {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}
pub(super) struct Runtime(NonNull<abi::Api>);
impl Runtime {
    pub fn api(&self) -> &abi::Api {
        // A live Runtime holds one slot in Loaded::users.
        unsafe { self.0.as_ref() }
    }
    pub fn acquire() -> Result<Self> {
        let mut shared = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(runtime) = shared.as_mut() {
            runtime.users += 1;
            return Ok(Self(runtime.api));
        }
        ensure!(cfg!(target_arch = "x86_64"), "NDI requires Windows x64");
        let path = path()?;
        let file = HSTRING::from(path.as_os_str());
        // All pointers are resolved from one known version of the C ABI.
        // Keep the module loaded through destruction of the last sender.
        unsafe {
            let library = Module(
                LoadLibraryExW(
                    &file,
                    None,
                    LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                )
                .context("Load the installed NDI x64 runtime")?,
            );
            let proc = GetProcAddress(library.0, s!("NDIlib_v5_load"))
                .context("Incompatible NDI runtime")?;
            type Load = unsafe extern "C" fn() -> *const abi::Api;
            let load: Load = std::mem::transmute(proc);
            let table = NonNull::new(load().cast_mut()).context("Missing NDI interface")?;
            let api = table.as_ref();
            let (Some(init), Some(shutdown)) = (api.init, api.shutdown) else {
                anyhow::bail!("Incomplete NDI runtime")
            };
            ensure!(init(), "Cannot initialize the NDI runtime on this computer");
            *shared = Some(Loaded {
                _module: library,
                api: table,
                shutdown,
                users: 1,
            });
            Ok(Self(table))
        }
    }
}
impl Drop for Runtime {
    fn drop(&mut self) {
        let mut shared = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(runtime) = shared.as_mut() {
            runtime.users -= 1;
            if runtime.users == 0 {
                drop(shared.take());
            }
        }
    }
}
pub(super) struct Sender {
    instance: abi::Handle,
    destroy: abi::Destroy,
    count: abi::Count,
    send: abi::SendFrame,
    _runtime: Runtime,
}
impl Sender {
    pub fn new(request: &Request) -> Result<Self> {
        let runtime = Runtime::acquire()?;
        let api = runtime.api();
        let (Some(create), Some(destroy), Some(count), Some(send)) =
            (api.create, api.destroy, api.count, api.send)
        else {
            anyhow::bail!("Incomplete NDI sender interface");
        };
        let instance = abi::options(request, |options| unsafe { create(options) })?;
        ensure!(
            !instance.is_null(),
            "Cannot create this NDI source. Check its name and network settings."
        );
        Ok(Self {
            instance,
            destroy,
            count,
            send,
            _runtime: runtime,
        })
    }
    pub fn receivers(&self) -> u32 {
        unsafe { (self.count)(self.instance, 0).max(0) as u32 }
    }
    pub fn send(&self, crop: Crop, buffer: &mut [u8], fps: u32) -> Result<()> {
        // send_send_video_v2 is synchronous. Never use the async entry point
        // with this single reusable buffer.
        abi::frame(crop, buffer, fps, |frame| unsafe {
            (self.send)(self.instance, frame)
        })
    }
}
impl Drop for Sender {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.instance);
        }
    }
}
