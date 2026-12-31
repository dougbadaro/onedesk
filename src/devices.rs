use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use onedesk::internet::Invitation;
use onedesk::session::{CODE_LEN, Result};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use windows_sys::Win32::Foundation::{ERROR_SHARING_VIOLATION, LocalFree};
use windows_sys::Win32::Security::Cryptography::{
    CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
};

#[derive(Serialize, Deserialize)]
pub struct HostProfile {
    pub key: [u8; 32],
    pub code: [u8; CODE_LEN],
    // Reuse the on-disk field so invitations with control from 0.5.9 stay valid.
    #[serde(default, rename = "unattended_control")]
    control_invite: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub invitation: String,
    #[serde(default)]
    pub favorite: bool,
}

pub struct Vault(PathBuf);

impl Vault {
    pub fn open() -> Result<Self> {
        let base = std::env::var_os("LOCALAPPDATA").ok_or_else(|| {
            io::Error::other("O Windows não informou a pasta de dados do usuário")
        })?;
        let root = PathBuf::from(base).join("OneDesk.DougBadaro-data");
        fs::create_dir_all(&root)?;
        Ok(Self(root))
    }

    pub fn devices(&self) -> Result<Vec<Device>> {
        Ok(load(&self.0.join("computadores.bin"))?.unwrap_or_default())
    }

    pub fn lock_dashboard(&self) -> io::Result<File> {
        OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .share_mode(0)
            .open(self.0.join("painel.lock"))
            .map_err(|error| {
                if error.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) {
                    io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        "O painel do OneDesk já está aberto.",
                    )
                } else {
                    error
                }
            })
    }

    pub fn save_devices(&self, devices: &[Device]) -> Result<()> {
        save(&self.0.join("computadores.bin"), devices)
    }

    pub fn startup_preference(&self) -> Result<Option<bool>> {
        load(&self.0.join("iniciar-com-windows.bin"))
    }

    pub fn save_startup_preference(&self, enabled: bool) -> Result<()> {
        save(&self.0.join("iniciar-com-windows.bin"), &enabled)
    }

    pub fn profile(&self) -> Result<HostProfile> {
        let path = self.0.join("transmissor.bin");
        if let Some(mut profile) = load::<HostProfile>(&path)? {
            if !profile.control_invite {
                profile.code = random()?;
                profile.control_invite = true;
                save(&path, &profile)?;
            }
            return Ok(profile);
        }
        let profile = HostProfile {
            key: random()?,
            code: random()?,
            control_invite: true,
        };
        save(&path, &profile)?;
        Ok(profile)
    }

    pub fn reset_invitations(&self) -> Result<()> {
        let mut profile = self.profile()?;
        profile.code = random()?;
        save(&self.0.join("transmissor.bin"), &profile)
    }
}

pub fn remember(devices: &mut Vec<Device>, name: &str, invitation: &str) -> Result<()> {
    let invite = invitation.parse::<Invitation>()?;
    let existing = devices.iter().position(|device| {
        device
            .invitation
            .parse::<Invitation>()
            .is_ok_and(|value| value.endpoint_id() == invite.endpoint_id())
    });
    let name = name.trim();
    let name = if name.is_empty() {
        existing.map_or_else(
            || format!("Computador {}", invite.endpoint_id().fmt_short()),
            |index| devices[index].name.clone(),
        )
    } else {
        name.chars()
            .filter(|char| !char.is_control())
            .take(60)
            .collect()
    };
    if existing.is_none() && devices.len() >= 100 {
        return Err("A lista atingiu o limite de 100 computadores.".into());
    }
    let favorite = existing.is_some_and(|index| devices.remove(index).favorite);
    devices.push(Device {
        name,
        invitation: invitation.to_owned(),
        favorite,
    });
    Ok(())
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|err| io::Error::other(err.to_string()))?;
    Ok(bytes)
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let sealed = match fs::read(path) {
        Ok(sealed) => sealed,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let bytes = protect(&sealed, false)?;
    Ok(Some(serde_json::from_slice(&bytes)?))
}

fn save(path: &Path, data: &(impl Serialize + ?Sized)) -> Result<()> {
    let sealed = protect(&serde_json::to_vec(data)?, true)?;
    let suffix = u64::from_ne_bytes(random()?);
    let temp = path.with_extension(format!("{suffix:016x}.tmp"));
    let mut output = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = output.write_all(&sealed).and_then(|()| output.sync_all());
    drop(output);
    let result = result.and_then(|()| fs::rename(&temp, path));
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    Ok(result?)
}

fn protect(bytes: &[u8], encrypt: bool) -> io::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(io::Error::other)?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    // DPAPI uses the current Windows account. A successful call returns memory owned by LocalFree.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let bytes = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_invite_is_encrypted_and_reopening_keeps_the_device() {
        let path = std::env::temp_dir().join(format!(
            "onedesk-device-{}.bin",
            u64::from_ne_bytes(random().unwrap())
        ));
        let id = iroh::SecretKey::from_bytes(&[7; 32]).public();
        let relays: Vec<_> = iroh::RelayMode::Default.relay_map().urls();
        let invite = format!("onedesk1|{id}|{}|{}", relays[0], "ab".repeat(CODE_LEN));
        let mut devices = Vec::new();
        remember(&mut devices, "Escritório", &invite).unwrap();
        let legacy = serde_json::json!({"name": "Escritório", "invitation": invite});
        devices[0] = serde_json::from_value(legacy).unwrap();
        assert!(!devices[0].favorite);
        devices[0].favorite = true;
        remember(&mut devices, "", &invite).unwrap();
        assert_eq!(devices.len(), 1);
        save(&path, &devices).unwrap();
        let encrypted = fs::read(&path).unwrap();
        assert!(
            !encrypted
                .windows(invite.len())
                .any(|bytes| bytes == invite.as_bytes())
        );
        let loaded: Vec<Device> = load(&path).unwrap().unwrap();
        fs::remove_file(&path).unwrap();
        assert_eq!(loaded[0].name, "Escritório");
        assert_eq!(loaded[0].invitation, invite);
        assert!(loaded[0].favorite);
    }

    #[test]
    fn reopening_keeps_the_host_identity_but_revocation_changes_the_code() {
        let directory = std::env::temp_dir().join(format!(
            "onedesk-host-{}",
            u64::from_ne_bytes(random().unwrap())
        ));
        fs::create_dir(&directory).unwrap();
        let initial = Vault(directory.clone()).profile().unwrap();
        let reopened = Vault(directory.clone());
        let profile = reopened.profile().unwrap();
        assert_eq!(profile.key, initial.key);
        assert_eq!(profile.code, initial.code);
        reopened.reset_invitations().unwrap();
        let revoked = reopened.profile().unwrap();
        assert_eq!(revoked.key, initial.key);
        assert_ne!(revoked.code, initial.code);
        assert!(revoked.control_invite);
        fs::remove_file(directory.join("transmissor.bin")).unwrap();
        fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn upgrading_rotates_a_view_only_code_once_and_keeps_the_host_identity() {
        let directory = std::env::temp_dir().join(format!(
            "onedesk-control-migration-{}",
            u64::from_ne_bytes(random().unwrap())
        ));
        fs::create_dir(&directory).unwrap();
        let path = directory.join("transmissor.bin");
        let vault = Vault(directory.clone());
        for marker in [None, Some(false), Some(true)] {
            let mut old = serde_json::json!({ "key": vec![0u8; 32], "code": vec![1u8; CODE_LEN] });
            if let Some(enabled) = marker {
                old["unattended_control"] = enabled.into();
            }
            save(&path, &old).unwrap();
            let profile = vault.profile().unwrap();
            assert_eq!(profile.key, [0; 32]);
            assert!(profile.control_invite);
            assert_eq!(profile.code == [1; CODE_LEN], marker == Some(true));
            assert_eq!(vault.profile().unwrap().code, profile.code);
        }
        fs::remove_file(path).unwrap();
        fs::remove_dir(directory).unwrap();
    }
}
