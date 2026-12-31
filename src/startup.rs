use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::{null, null_mut};

use onedesk::session::Result;
use velopack::locator::{LocationContext, VelopackLocator};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegOpenKeyExW, RegSetValueExW,
};
use windows_sys::core::w;

use crate::devices::Vault;

pub const BACKGROUND_ARG: &str = "--background";
const RUN_KEY: *const u16 = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: *const u16 = w!("OneDesk.DougBadaro");

pub fn sync_installation() {
    let _ = Vault::open().and_then(|vault| sync(&vault));
}

pub fn sync(vault: &Vault) -> Result<()> {
    // An installed application's executable remains in the same 'current' path
    // after an update. A portable copy can be registered explicitly from the tray.
    if VelopackLocator::try_from(LocationContext::FromCurrentExe).is_ok() {
        if vault.startup_preference()?.unwrap_or(true) {
            register(&std::env::current_exe()?)?;
        } else {
            remove()?;
        }
    }
    Ok(())
}

pub fn is_enabled() -> io::Result<bool> {
    Ok(registered_command()?.is_some())
}

pub fn set_enabled(vault: &Vault, enabled: bool) -> Result<()> {
    let previous = registered_command()?;
    if enabled {
        register(&std::env::current_exe()?)?;
    } else {
        remove()?;
    }
    if let Err(error) = vault.save_startup_preference(enabled) {
        let _ = match previous {
            Some(command) => write_command(&command),
            None => remove(),
        };
        return Err(error);
    }
    Ok(())
}

fn command(exe: &Path) -> io::Result<Vec<u16>> {
    let command: Vec<u16> = "\""
        .encode_utf16()
        .chain(exe.as_os_str().encode_wide())
        .chain("\" ".encode_utf16())
        .chain(BACKGROUND_ARG.encode_utf16())
        .chain([0])
        .collect();
    if command.len() > 261 {
        return Err(io::Error::other(
            "O caminho do OneDesk é longo demais para a inicialização do Windows.",
        ));
    }
    Ok(command)
}

fn registered_command() -> io::Result<Option<Vec<u16>>> {
    // Run values contain at most 260 characters plus a null terminator.
    let mut value = [0u16; 261];
    let mut bytes = size_of_val(&value) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            NAME,
            RRF_RT_REG_SZ,
            null_mut(),
            value.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    match result {
        ERROR_SUCCESS => Ok(Some(value[..bytes as usize / size_of::<u16>()].to_vec())),
        ERROR_FILE_NOT_FOUND => Ok(None),
        code => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn register(exe: &Path) -> io::Result<()> {
    let command = command(exe)?;
    if registered_command()?.as_deref() == Some(command.as_slice()) {
        return Ok(());
    }
    write_command(&command)
}

fn write_command(command: &[u16]) -> io::Result<()> {
    unsafe {
        let mut key = null_mut();
        check(RegCreateKeyExW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        ))?;
        let key = Key(key);
        check(RegSetValueExW(
            key.0,
            NAME,
            0,
            REG_SZ,
            command.as_ptr().cast(),
            size_of_val(command) as u32,
        ))
    }
}

pub fn remove() -> io::Result<()> {
    unsafe {
        let mut key = null_mut();
        match RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, 0, KEY_SET_VALUE, &mut key) {
            ERROR_FILE_NOT_FOUND => return Ok(()),
            code => check(code)?,
        }
        let key = Key(key);
        match RegDeleteValueW(key.0, NAME) {
            ERROR_FILE_NOT_FOUND => Ok(()),
            code => check(code),
        }
    }
}

fn check(code: u32) -> io::Result<()> {
    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}

struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe { RegCloseKey(self.0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_command_quotes_the_executable_and_only_requests_background() {
        let value = command(Path::new(r"C:\Program Files\OneDesk\OneDesk.exe")).unwrap();
        assert_eq!(value.last(), Some(&0));
        assert_eq!(
            String::from_utf16(&value[..value.len() - 1]).unwrap(),
            r#""C:\Program Files\OneDesk\OneDesk.exe" --background"#,
        );
    }
}
