//! Short-lived ASCII path alias for OpenSCAD builds on Windows.
//!
//! OpenSCAD's Windows command line can accept Unicode paths while its SCAD
//! resolver fails to open modules beneath such paths. A directory junction
//! gives the renderer an ASCII spelling without moving or copying project data.

use std::{
    io,
    path::{Path, PathBuf},
};

pub(crate) struct ProjectAlias {
    original: PathBuf,
    alias: Option<PathBuf>,
    scratch: Option<PathBuf>,
    wrapper: Option<PathBuf>,
}

impl ProjectAlias {
    pub(crate) fn new(project: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        {
            if project.to_string_lossy().is_ascii() {
                return Ok(Self {
                    original: project.to_path_buf(),
                    alias: None,
                    scratch: None,
                    wrapper: None,
                });
            }
            let scratch = ascii_temp_dir()?;
            let id = format!(
                "scad-alias-{}-{}",
                std::process::id(),
                NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let scratch = scratch.join(id);
            std::fs::create_dir(&scratch)?;
            let alias = scratch.join("project");
            if let Err(error) = make_junction(&alias, project) {
                let _ = std::fs::remove_dir(&scratch);
                return Err(error);
            }
            Ok(Self {
                original: project.to_path_buf(),
                alias: Some(alias),
                scratch: Some(scratch),
                wrapper: None,
            })
        }
        #[cfg(not(windows))]
        {
            Ok(Self {
                original: project.to_path_buf(),
                alias: None,
                scratch: None,
                wrapper: None,
            })
        }
    }

    pub(crate) fn project(&self) -> &Path {
        self.alias.as_deref().unwrap_or(&self.original)
    }
    pub(crate) fn active(&self) -> bool {
        self.alias.is_some()
    }

    pub(crate) fn map(&self, path: &Path) -> PathBuf {
        let Some(alias) = &self.alias else {
            return path.to_path_buf();
        };
        path.strip_prefix(&self.original)
            .map(|relative| alias.join(relative))
            .unwrap_or_else(|_| path.to_path_buf())
    }

    /// Rewrite absolute project references in generated wrappers (such as the
    /// params preflight) so OpenSCAD resolves them through the ASCII junction.
    pub(crate) fn rewrite_project_reference(&self, text: &str) -> String {
        let Some(alias) = &self.alias else {
            return text.to_owned();
        };
        let original = self.original.to_string_lossy();
        let replacement = alias.to_string_lossy();
        text.replace(original.as_ref(), replacement.as_ref())
            .replace(
                &original.replace('\\', "/"),
                &replacement.replace('\\', "/"),
            )
    }

    #[cfg(windows)]
    pub(crate) fn scratch_source(&mut self, text: &str) -> io::Result<Option<PathBuf>> {
        let Some(scratch) = &self.scratch else {
            return Ok(None);
        };
        let path = scratch.join(format!(
            "wrapper-{}.scad",
            NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        self.wrapper = Some(path.clone());
        std::fs::write(&path, self.rewrite_project_reference(text))?;
        Ok(Some(path))
    }
    #[cfg(not(windows))]
    pub(crate) fn scratch_source(&mut self, _text: &str) -> io::Result<Option<PathBuf>> {
        Ok(None)
    }

}

impl Drop for ProjectAlias {
    fn drop(&mut self) {
        if let Some(wrapper) = self.wrapper.take() {
            let _ = std::fs::remove_file(wrapper);
        }
        if let Some(alias) = self.alias.take() {
            let _ = std::fs::remove_dir(alias);
        }
        if let Some(scratch) = self.scratch.take() {
            let _ = std::fs::remove_dir(scratch);
        }
    }
}

#[cfg(windows)]
static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[cfg(windows)]
fn ascii_temp_dir() -> io::Result<PathBuf> {
    let temp = std::env::temp_dir();
    if temp.to_string_lossy().is_ascii() {
        return Ok(temp);
    }
    short_path(&temp).filter(|path| path.to_string_lossy().is_ascii()).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Unicode project path needs an ASCII temp path; Windows could not provide a short temp path"))
}

#[cfg(windows)]
fn short_path(path: &Path) -> Option<PathBuf> {
    use std::{
        os::windows::ffi::{OsStrExt, OsStringExt},
        ptr,
    };
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetShortPathNameW(input: *const u16, output: *mut u16, capacity: u32) -> u32;
    }
    let input: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let needed = unsafe { GetShortPathNameW(input.as_ptr(), ptr::null_mut(), 0) } as usize;
    if needed == 0 {
        return None;
    }
    let mut output = vec![0u16; needed + 1];
    let written =
        unsafe { GetShortPathNameW(input.as_ptr(), output.as_mut_ptr(), output.len() as u32) }
            as usize;
    (written > 0 && written < output.len())
        .then(|| PathBuf::from(std::ffi::OsString::from_wide(&output[..written])))
}

#[cfg(windows)]
fn make_junction(link: &Path, target: &Path) -> io::Result<()> {
    use std::os::raw::c_void;
    use std::{ffi::OsStr, os::windows::ffi::OsStrExt, ptr};
    type Handle = *mut c_void;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            name: *const u16,
            access: u32,
            share: u32,
            security: *mut c_void,
            creation: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn DeviceIoControl(
            handle: Handle,
            code: u32,
            input: *mut c_void,
            input_len: u32,
            output: *mut c_void,
            output_len: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }
    const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;
    const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const OPEN_EXISTING: u32 = 3;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const MAXIMUM_REPARSE_DATA_BUFFER_SIZE: usize = 16 * 1024;

    let target = std::fs::canonicalize(target)?;
    let target_text = target.to_string_lossy();
    let disk_path = target_text.strip_prefix(r"\\?\").unwrap_or(&target_text);
    if disk_path.starts_with(r"\\")
        || !disk_path
            .as_bytes()
            .get(1)
            .is_some_and(|byte| *byte == b':')
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unicode project junction supports local drive paths only",
        ));
    }
    let substitute = format!(r"\??\{}", disk_path).replace('/', "\\");
    let print = disk_path.replace('/', "\\");
    let sub: Vec<u16> = OsStr::new(&substitute).encode_wide().collect();
    let prn: Vec<u16> = OsStr::new(&print).encode_wide().collect();
    let path_bytes = (sub.len() + prn.len() + 2) * 2;
    if 16 + path_bytes > MAXIMUM_REPARSE_DATA_BUFFER_SIZE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Unicode project path is too long for a Windows junction",
        ));
    }
    let mut buffer = vec![0u8; 8 + 8 + path_bytes];
    let put16 = |b: &mut [u8], offset: usize, n: u16| {
        b[offset..offset + 2].copy_from_slice(&n.to_le_bytes())
    };
    let put32 = |b: &mut [u8], offset: usize, n: u32| {
        b[offset..offset + 4].copy_from_slice(&n.to_le_bytes())
    };
    put32(&mut buffer, 0, IO_REPARSE_TAG_MOUNT_POINT);
    put16(&mut buffer, 4, (8 + path_bytes) as u16);
    put16(&mut buffer, 8, 0);
    put16(&mut buffer, 10, (sub.len() * 2) as u16);
    put16(&mut buffer, 12, ((sub.len() + 1) * 2) as u16);
    put16(&mut buffer, 14, (prn.len() * 2) as u16);
    let mut path_units = sub;
    path_units.push(0);
    path_units.extend(prn);
    path_units.push(0);
    for (i, unit) in path_units.iter().enumerate() {
        buffer[16 + i * 2..18 + i * 2].copy_from_slice(&unit.to_le_bytes());
    }
    let link_w: Vec<u16> = link.as_os_str().encode_wide().chain(Some(0)).collect();
    std::fs::create_dir(link)?;
    // The path is null-terminated and the handle opens only the directory we created.
    let handle = unsafe {
        CreateFileW(
            link_w.as_ptr(),
            GENERIC_WRITE,
            0,
            ptr::null_mut(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        let e = io::Error::last_os_error();
        let _ = std::fs::remove_dir(link);
        return Err(e);
    }
    let mut returned = 0;
    // The synchronous call reads the reparse buffer and writes only the byte count.
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_SET_REPARSE_POINT,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
            ptr::null_mut(),
            0,
            &mut returned,
            ptr::null_mut(),
        )
    };
    let error = if ok == 0 {
        Some(io::Error::last_os_error())
    } else {
        None
    };
    unsafe {
        CloseHandle(handle);
    }
    if let Some(error) = error {
        let _ = std::fs::remove_dir(link);
        return Err(error);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn leaves_external_paths_unchanged() {
        let alias = std::mem::ManuallyDrop::new(ProjectAlias {
            original: PathBuf::from("project"),
            alias: Some(PathBuf::from("scratch/project")),
            scratch: None,
            wrapper: None,
        });
        assert_eq!(
            alias.map(Path::new("other/file.scad")),
            PathBuf::from("other/file.scad")
        );
        assert_eq!(
            alias.map(Path::new("project/parts/a.scad")),
            PathBuf::from("scratch/project/parts/a.scad")
        );
    }
}
