//! Cross-platform private filesystem hardening:
//! - Windows: applies a protected NTFS DACL (`D:P`) granting Full Control ONLY
//!   to the current user SID + LocalSystem (`SY`) via `advapi32.dll`, and
//!   rejects symlinks/reparse points.
//! - Unix (Linux/macOS): rejects symlinks and sets `0o700` (dir) / `0o600` (file).

use kestrel_protocol::{tr, tr_format};
use std::io::Write;
use std::path::Path;

pub fn reject_symlink(path: &Path) -> Result<(), String> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => {
            return Err(tr_format!(
                "Cannot inspect {} ({e})",
                "Impossibile verificare {} ({e})",
                path.display()
            ));
        }
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(tr_format!(
                "Blocked a reparse point at {}",
                "Punto di analisi bloccato in {}",
                path.display()
            ));
        }
    }
    if meta.file_type().is_symlink() {
        return Err(tr_format!(
            "Blocked a symbolic link at {}",
            "Collegamento simbolico bloccato in {}",
            path.display()
        ));
    }
    Ok(())
}

#[cfg(windows)]
pub fn harden_private_path(path: &Path, is_dir: bool) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    reject_symlink(path)?;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut core::ffi::c_void;
        fn CloseHandle(h: *mut core::ffi::c_void) -> i32;
        fn LocalFree(hmem: *mut core::ffi::c_void) -> *mut core::ffi::c_void;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(
            process: *mut core::ffi::c_void,
            desired_access: u32,
            token: *mut *mut core::ffi::c_void,
        ) -> i32;
        fn GetTokenInformation(
            token: *mut core::ffi::c_void,
            info_class: u32,
            info: *mut core::ffi::c_void,
            info_len: u32,
            return_len: *mut u32,
        ) -> i32;
        fn ConvertSidToStringSidW(sid: *mut core::ffi::c_void, string_sid: *mut *mut u16) -> i32;
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl: *const u16,
            rev: u32,
            sd: *mut *mut core::ffi::c_void,
            sd_size: *mut u32,
        ) -> i32;
        fn GetSecurityDescriptorDacl(
            sd: *mut core::ffi::c_void,
            present: *mut i32,
            dacl: *mut *mut core::ffi::c_void,
            defaulted: *mut i32,
        ) -> i32;
        fn SetNamedSecurityInfoW(
            obj_name: *const u16,
            obj_type: u32,
            sec_info: u32,
            owner: *mut core::ffi::c_void,
            group: *mut core::ffi::c_void,
            dacl: *mut core::ffi::c_void,
            sacl: *mut core::ffi::c_void,
        ) -> u32;
    }

    const TOKEN_QUERY: u32 = 0x0008;
    const TOKEN_USER: u32 = 1;
    const SDDL_REVISION_1: u32 = 1;
    const SE_FILE_OBJECT: u32 = 1;
    const DACL_SECURITY_INFORMATION: u32 = 0x0000_0004;
    const PROTECTED_DACL_SECURITY_INFORMATION: u32 = 0x8000_0000;

    let sid_str = unsafe {
        let mut token = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(tr!(
                "OpenProcessToken failed",
                "Impossibile aprire il token del processo con OpenProcessToken"
            )
            .into());
        }
        let mut needed: u32 = 0;
        let _ = GetTokenInformation(token, TOKEN_USER, ptr::null_mut(), 0, &mut needed);
        // TOKEN_USER contains a SID pointer and requires pointer alignment.
        let mut buf = vec![0usize; (needed.max(64) as usize).div_ceil(size_of::<usize>())];
        let ok = GetTokenInformation(
            token,
            TOKEN_USER,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(buf.as_slice()) as u32,
            &mut needed,
        );
        CloseHandle(token);
        if ok == 0 {
            return Err(tr!(
                "GetTokenInformation(TokenUser) failed",
                "Impossibile leggere l’utente del token con GetTokenInformation"
            )
            .into());
        }
        let sid_ptr = *(buf.as_ptr() as *const *mut core::ffi::c_void);
        let mut wstr: *mut u16 = ptr::null_mut();
        if ConvertSidToStringSidW(sid_ptr, &mut wstr) == 0 || wstr.is_null() {
            return Err(tr!(
                "ConvertSidToStringSidW failed",
                "Impossibile convertire il SID con ConvertSidToStringSidW"
            )
            .into());
        }
        let mut len = 0usize;
        while *wstr.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16_lossy(std::slice::from_raw_parts(wstr, len));
        LocalFree(wstr.cast());
        s
    };

    let sddl = if is_dir {
        format!("D:P(A;OICI;FA;;;{sid_str})(A;OICI;FA;;;SY)")
    } else {
        format!("D:P(A;;FA;;;{sid_str})(A;;FA;;;SY)")
    };
    let sddl_w: Vec<u16> = OsStr::new(&sddl).encode_wide().chain(Some(0)).collect();
    let path_w: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();

    unsafe {
        let mut sd = ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl_w.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            ptr::null_mut(),
        ) == 0
        {
            return Err(tr!("ConvertStringSecurityDescriptorToSecurityDescriptorW failed", "Impossibile convertire il descrittore di sicurezza con ConvertStringSecurityDescriptorToSecurityDescriptorW").into());
        }
        let mut present = 0i32;
        let mut dacl = ptr::null_mut();
        let mut defaulted = 0i32;
        let got = GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted);
        if got == 0 || present == 0 || dacl.is_null() {
            LocalFree(sd);
            return Err(tr!(
                "GetSecurityDescriptorDacl failed",
                "Impossibile leggere le autorizzazioni con GetSecurityDescriptorDacl"
            )
            .into());
        }
        let err = SetNamedSecurityInfoW(
            path_w.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            dacl,
            ptr::null_mut(),
        );
        LocalFree(sd);
        if err != 0 {
            return Err(tr_format!(
                "SetNamedSecurityInfoW failed (code {err})",
                "Impossibile applicare le autorizzazioni con SetNamedSecurityInfoW (codice {err})"
            ));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn harden_private_path(path: &Path, is_dir: bool) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    reject_symlink(path)?;
    let mode = if is_dir { 0o700 } else { 0o600 };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).map_err(|e| {
        tr_format!(
            "Cannot change permissions on {} ({e})",
            "Impossibile modificare le autorizzazioni di {} ({e})",
            path.display()
        )
    })
}

pub fn write_private_file(path: &Path, contents: &[u8]) -> Result<(), String> {
    let parent = path.parent().ok_or(tr!(
        "Missing private directory",
        "Cartella privata mancante"
    ))?;
    reject_symlink(parent)?;
    std::fs::create_dir_all(parent).map_err(|e| {
        tr_format!(
            "Cannot create directory {} ({e})",
            "Impossibile creare la cartella {} ({e})",
            parent.display()
        )
    })?;
    harden_private_path(parent, true)?;
    reject_symlink(path)?;
    // Never truncate the previous settings or follow a pre-existing hard link.
    // Set permissions before writing the first byte, then replace in one rename.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let tmp = parent.join(format!(".kestrel-{}-{stamp}-{n}.tmp", std::process::id()));
    let mut file = std::fs::File::create_new(&tmp).map_err(|e| {
        tr_format!(
            "Cannot create the settings file ({e})",
            "Impossibile creare il file delle impostazioni ({e})"
        )
    })?;
    let result = (|| {
        harden_private_path(&tmp, false)?;
        file.write_all(contents)
            .and_then(|_| file.sync_all())
            .map_err(|e| {
                tr_format!(
                    "Cannot save settings to disk ({e})",
                    "Impossibile salvare le impostazioni su disco ({e})"
                )
            })?;
        drop(file);
        std::fs::rename(&tmp, path).map_err(|e| {
            tr_format!(
                "Cannot replace {} ({e})",
                "Impossibile sostituire {} ({e})",
                path.display()
            )
        })
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(tmp);
    }
    result
}
