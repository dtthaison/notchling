#![cfg_attr(test, allow(dead_code))]

use std::ffi::{c_char, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use notchling_engine::vault::store::KeychainError;

use crate::remembered::{ChoiceItem, Found};
use crate::remembered_trust::{self as trust, Acl, Foreign, Me};

type Ref = *const c_void;
type Status = i32;

const NOT_FOUND: Status = -25300;
const UTF8: u32 = 0x0800_0100;
const SIGNING_INFORMATION: u32 = 1 << 1;

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFRelease(value: Ref);
    fn CFArrayGetCount(array: Ref) -> isize;
    fn CFArrayGetValueAtIndex(array: Ref, index: isize) -> Ref;
    fn CFDataGetBytePtr(data: Ref) -> *const u8;
    fn CFDataGetLength(data: Ref) -> isize;
    fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
    fn CFStringGetLength(string: Ref) -> isize;
    fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
    fn CFStringGetCString(string: Ref, into: *mut c_char, size: isize, encoding: u32) -> u8;
}

#[link(name = "Security", kind = "framework")]
extern "C" {
    static kSecCodeInfoTeamIdentifier: Ref;
    fn SecCodeCopySelf(flags: u32, code: *mut Ref) -> Status;
    fn SecCodeCopySigningInformation(code: Ref, flags: u32, information: *mut Ref) -> Status;
    fn SecTrustedApplicationCreateFromPath(path: *const c_char, app: *mut Ref) -> Status;
    fn SecTrustedApplicationCopyData(app: Ref, data: *mut Ref) -> Status;
    fn SecKeychainOpen(path: *const c_char, keychain: *mut Ref) -> Status;
    fn SecKeychainFindGenericPassword(
        keychain: Ref,
        service_length: u32,
        service: *const u8,
        account_length: u32,
        account: *const u8,
        password_length: *mut u32,
        password: *mut *mut c_void,
        item: *mut Ref,
    ) -> Status;
    fn SecKeychainAddGenericPassword(
        keychain: Ref,
        service_length: u32,
        service: *const u8,
        account_length: u32,
        account: *const u8,
        password_length: u32,
        password: *const u8,
        item: *mut Ref,
    ) -> Status;
    fn SecKeychainItemCopyAccess(item: Ref, access: *mut Ref) -> Status;
    fn SecKeychainItemCopyContent(
        item: Ref,
        class: *mut u32,
        attributes: *mut c_void,
        length: *mut u32,
        data: *mut *mut c_void,
    ) -> Status;
    fn SecKeychainItemFreeContent(attributes: *mut c_void, data: *mut c_void) -> Status;
    fn SecKeychainItemDelete(item: Ref) -> Status;
    fn SecAccessCopyACLList(access: Ref, list: *mut Ref) -> Status;
    fn SecACLCopyAuthorizations(acl: Ref) -> Ref;
    fn SecACLCopyContents(
        acl: Ref,
        apps: *mut Ref,
        description: *mut Ref,
        prompt: *mut u16,
    ) -> Status;
}

struct Owned(Ref);

impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}

fn error(status: Status) -> KeychainError {
    match status {
        -128 | -25293 | -25308 => KeychainError::Denied,
        code => KeychainError::Other(code, format!("OSStatus {code}")),
    }
}

fn check(status: Status) -> Result<(), KeychainError> {
    match status {
        0 => Ok(()),
        other => Err(error(other)),
    }
}

fn copy(make: impl FnOnce(*mut Ref) -> Status) -> Result<Owned, KeychainError> {
    let mut made: Ref = null();
    let status = make(&mut made);
    let made = Owned(made);
    check(status)?;
    if made.0.is_null() {
        return Err(error(NOT_FOUND));
    }
    Ok(made)
}

fn items(array: Ref) -> impl Iterator<Item = Ref> {
    let count = if array.is_null() {
        0
    } else {
        unsafe { CFArrayGetCount(array) }
    };
    (0..count).map(move |i| unsafe { CFArrayGetValueAtIndex(array, i) })
}

fn text(string: Ref) -> String {
    if string.is_null() {
        return String::new();
    }
    let size =
        unsafe { CFStringGetMaximumSizeForEncoding(CFStringGetLength(string), UTF8) } as usize + 1;
    let mut buffer = vec![0u8; size];
    let read =
        unsafe { CFStringGetCString(string, buffer.as_mut_ptr().cast(), size as isize, UTF8) != 0 };
    match CStr::from_bytes_until_nul(&buffer) {
        Ok(text) if read => text.to_string_lossy().into_owned(),
        _ => String::new(),
    }
}

fn bytes(data: Ref) -> Vec<u8> {
    if data.is_null() {
        return Vec::new();
    }
    let (start, length) = unsafe { (CFDataGetBytePtr(data), CFDataGetLength(data)) };
    if start.is_null() || length <= 0 {
        return Vec::new();
    }
    unsafe { std::slice::from_raw_parts(start, length as usize) }.to_vec()
}

fn app_path(app: Ref) -> Result<String, KeychainError> {
    let data = copy(|out| unsafe { SecTrustedApplicationCopyData(app, out) })?;
    let mut raw = bytes(data.0);
    if let Some(end) = raw.iter().position(|b| *b == 0) {
        raw.truncate(end);
    }
    Ok(String::from_utf8_lossy(&raw).into_owned())
}

fn acls_of(access: Ref) -> Result<Vec<Acl>, KeychainError> {
    let list = copy(|out| unsafe { SecAccessCopyACLList(access, out) })?;
    let mut all = Vec::new();
    for acl in items(list.0) {
        let authorizations = Owned(unsafe { SecACLCopyAuthorizations(acl) });
        let (mut apps, mut description, mut prompt): (Ref, Ref, u16) = (null(), null(), 0);
        let status = unsafe { SecACLCopyContents(acl, &mut apps, &mut description, &mut prompt) };
        let (apps, description) = (Owned(apps), Owned(description));
        check(status)?;
        let apps = match apps.0.is_null() {
            true => None,
            false => Some(items(apps.0).map(app_path).collect::<Result<_, _>>()?),
        };
        all.push(Acl {
            authorizations: items(authorizations.0).map(text).collect(),
            apps,
            description: text(description.0),
        });
    }
    Ok(all)
}

fn trusted_app(path: Option<&CStr>) -> Result<Owned, KeychainError> {
    let path = path.map_or(null(), CStr::as_ptr);
    copy(|out| unsafe { SecTrustedApplicationCreateFromPath(path, out) })
}

fn own_team() -> Option<String> {
    let code = copy(|out| unsafe { SecCodeCopySelf(0, out) }).ok()?;
    let info =
        copy(|out| unsafe { SecCodeCopySigningInformation(code.0, SIGNING_INFORMATION, out) })
            .ok()?;
    let team = text(unsafe { CFDictionaryGetValue(info.0, kSecCodeInfoTeamIdentifier) });
    (!team.is_empty()).then_some(team)
}

pub fn signed_by_a_team() -> bool {
    own_team().is_some()
}

fn me() -> Me {
    let mut paths = Vec::new();
    if let Ok(path) = trusted_app(None).and_then(|app| app_path(app.0)) {
        paths.push(path);
    }
    if let Ok(exe) = std::env::current_exe() {
        paths.extend(exe.ancestors().take(4).filter_map(|p| {
            let bundle = p.extension().is_some_and(|e| e == "app");
            (bundle || p == exe).then(|| p.to_string_lossy().into_owned())
        }));
    }
    Me {
        paths,
        team: own_team(),
    }
}

pub fn account_home() -> Option<PathBuf> {
    let mut buffer = vec![0u8; 16 * 1024];
    let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
    let mut found: *mut libc::passwd = null_mut();
    let status = unsafe {
        libc::getpwuid_r(
            libc::getuid(),
            &mut entry,
            buffer.as_mut_ptr().cast(),
            buffer.len(),
            &mut found,
        )
    };
    if status != 0 || found.is_null() || entry.pw_dir.is_null() {
        return None;
    }
    let home = unsafe { CStr::from_ptr(entry.pw_dir) };
    let home = PathBuf::from(home.to_str().ok()?);
    home.is_absolute().then_some(home)
}

pub fn login_keychain(home: &Path) -> PathBuf {
    home.join("Library/Keychains/login.keychain-db")
}

pub struct SecurityItem {
    keychain: PathBuf,
    service: CString,
    account: CString,
}

pub struct Verdict {
    pub refused: Option<Foreign>,
    pub partitions: Vec<Option<String>>,
}

impl SecurityItem {
    pub fn new(home: &Path, service: &str, account: &str) -> SecurityItem {
        SecurityItem {
            keychain: login_keychain(home),
            service: CString::new(service).unwrap_or_default(),
            account: CString::new(account).unwrap_or_default(),
        }
    }

    fn open(&self) -> Result<Owned, KeychainError> {
        let path = CString::new(self.keychain.as_os_str().as_encoded_bytes())
            .map_err(|_| error(NOT_FOUND))?;
        copy(|out| unsafe { SecKeychainOpen(path.as_ptr(), out) })
    }

    fn find(&self) -> Result<Option<Owned>, KeychainError> {
        let keychain = self.open()?;
        let (service, account) = (self.service.as_bytes(), self.account.as_bytes());
        let mut item: Ref = null();
        let status = unsafe {
            SecKeychainFindGenericPassword(
                keychain.0,
                service.len() as u32,
                service.as_ptr(),
                account.len() as u32,
                account.as_ptr(),
                null_mut(),
                null_mut(),
                &mut item,
            )
        };
        let item = Owned(item);
        match status {
            NOT_FOUND => Ok(None),
            status => check(status).map(|()| Some(item)),
        }
    }

    pub fn verdict(&self) -> Result<Option<Verdict>, KeychainError> {
        let Some(item) = self.find()? else {
            return Ok(None);
        };
        verdict_of(&item).map(Some)
    }
}

fn verdict_of(item: &Owned) -> Result<Verdict, KeychainError> {
    let access = copy(|out| unsafe { SecKeychainItemCopyAccess(item.0, out) })?;
    let acls = acls_of(access.0)?;
    Ok(Verdict {
        refused: trust::refusal(&acls, &me()),
        partitions: trust::partitions_in(&acls),
    })
}

impl ChoiceItem for SecurityItem {
    fn read(&self) -> Result<Found, KeychainError> {
        let Some(item) = self.find()? else {
            return Ok(Found::Absent);
        };
        if verdict_of(&item)?.refused.is_some() {
            return Ok(Found::Foreign);
        }
        let (mut length, mut data): (u32, *mut c_void) = (0, null_mut());
        check(unsafe {
            SecKeychainItemCopyContent(item.0, null_mut(), null_mut(), &mut length, &mut data)
        })?;
        if data.is_null() {
            return Ok(Found::Data(Vec::new()));
        }
        let copied =
            unsafe { std::slice::from_raw_parts(data.cast::<u8>(), length as usize) }.to_vec();
        unsafe { SecKeychainItemFreeContent(null_mut(), data) };
        Ok(Found::Data(copied))
    }

    fn write(&self, data: &[u8]) -> Result<(), KeychainError> {
        let keychain = self.open()?;
        let (service, account) = (self.service.as_bytes(), self.account.as_bytes());
        check(unsafe {
            SecKeychainAddGenericPassword(
                keychain.0,
                service.len() as u32,
                service.as_ptr(),
                account.len() as u32,
                account.as_ptr(),
                data.len() as u32,
                data.as_ptr(),
                null_mut(),
            )
        })
    }

    fn delete(&self) -> Result<(), KeychainError> {
        match self.find()? {
            None => Ok(()),
            Some(item) => check(unsafe { SecKeychainItemDelete(item.0) }),
        }
    }
}

#[cfg(test)]
#[path = "remembered_access_tests.rs"]
mod tests;
