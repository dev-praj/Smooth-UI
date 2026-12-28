//! Explicit folder styling work. The caller runs this module on a worker thread.
use smooth_core::folder_styles::{self, Look};
use std::ffi::c_void;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Storage::FileSystem::{
    GetFileAttributesW, SetFileAttributesW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_SYSTEM, FILE_FLAGS_AND_ATTRIBUTES,
};
use windows::Win32::UI::Shell::{FOLDERID_Desktop, SHChangeNotify, KF_FLAG_DEFAULT, SHCNE_ATTRIBUTES, SHCNE_UPDATEDIR, SHCNE_UPDATEITEM, SHCNF_PATHW};

const BACKUP: &str = "desktop.ini.folderstyles-bak";
const BASELINE: &str = ".folderstyles-attributes";

#[derive(Clone, Debug)]
pub struct Folder {
    pub name: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failure {
    pub folder: String,
    pub error: String,
}

#[derive(Clone, Copy)]
pub struct Icon<'a> {
    pub look: Look,
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy)]
struct Original {
    folder: u32,
    ini: Option<u32>,
}

pub fn desktop() -> Result<PathBuf, String> {
    let path = unsafe { windows::Win32::UI::Shell::SHGetKnownFolderPath(&FOLDERID_Desktop, KF_FLAG_DEFAULT, None) }.map_err(|e| e.to_string())?;
    let path = crate::util::take(path);
    Ok(PathBuf::from(path))
}

pub fn folders() -> Result<Vec<Folder>, String> {
    let desktop = desktop()?;
    let mut folders = fs::read_dir(desktop)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_type().ok().filter(|kind| kind.is_dir()).map(|_| Folder { name: entry.file_name().to_string_lossy().into_owned(), path: entry.path() }))
        .collect::<Vec<_>>();
    folders.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.name.cmp(&b.name)));
    Ok(folders)
}

/// Writes missing embedded icons and applies each requested style independently.
pub fn apply(important: &[String], important_look: Look, other_look: Look, icons: &[Icon<'_>], icon_dir: &Path) -> Result<Vec<Failure>, String> {
    apply_matching(None, important, important_look, other_look, icons, icon_dir)
}

/// Applies only the named Desktop folders. Missing names are returned as individual failures.
pub fn apply_selected(names: &[String], important: &[String], important_look: Look, other_look: Look, icons: &[Icon<'_>], icon_dir: &Path) -> Result<Vec<Failure>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    apply_matching(Some(names), important, important_look, other_look, icons, icon_dir)
}

fn apply_matching(selected: Option<&[String]>, important: &[String], important_look: Look, other_look: Look, icons: &[Icon<'_>], icon_dir: &Path) -> Result<Vec<Failure>, String> {
    fs::create_dir_all(icon_dir).map_err(|e| e.to_string())?;
    for icon in icons {
        let path = icon_dir.join(icon.look.icon_file());
        if !path.exists() {
            let mut file = OpenOptions::new().write(true).create_new(true).open(&path).map_err(|e| e.to_string())?;
            file.write_all(icon.bytes).map_err(|e| e.to_string())?;
        }
    }
    let folders = folders().map_err(|e| e.to_string())?;
    let failed = apply_folders(&folders, selected, important, important_look, other_look, icon_dir);
    notify_directory(&desktop()?);
    Ok(failed)
}

fn apply_folders(folders: &[Folder], selected: Option<&[String]>, important: &[String], important_look: Look, other_look: Look, icon_dir: &Path) -> Vec<Failure> {
    let mut failed = Vec::new();
    let mut found = Vec::new();
    for folder in folders {
        if selected.is_some_and(|names| !names.iter().any(|name| name.to_lowercase() == folder.name.to_lowercase())) {
            continue;
        }
        found.push(folder.name.to_lowercase());
        let look = folder_styles::look_for(&folder.name, important, important_look, other_look);
        let icon = icon_dir.join(look.icon_file());
        if let Err(error) = apply_one(&folder.path, &icon) {
            failed.push(Failure { folder: folder.name.clone(), error });
        }
    }
    if let Some(names) = selected {
        for name in names {
            if !found.iter().any(|found| found == &name.to_lowercase()) {
                failed.push(Failure { folder: name.clone(), error: "Folder is no longer on the Desktop".into() });
            }
        }
    }
    failed
}

/// Restores only direct Desktop folders whose current `desktop.ini` is marked FolderStyles.
pub fn restore() -> Result<Vec<Failure>, String> {
    let folders = folders()?;
    let mut failed = Vec::new();
    let mut changed = false;
    for folder in folders {
        match restore_one(&folder.path) {
            Ok(true) => changed = true,
            Ok(false) => {}
            Err(error) => failed.push(Failure { folder: folder.name, error }),
        }
    }
    if changed {
        notify_directory(&desktop()?);
    }
    Ok(failed)
}

fn apply_one(folder: &Path, icon: &Path) -> Result<(), String> {
    let ini = folder.join("desktop.ini");
    let backup = folder.join(BACKUP);
    let baseline = folder.join(BASELINE);
    let folder_attrs = attributes(folder)?;
    let existing = if ini.exists() { Some(fs::read(&ini).map_err(|e| e.to_string())?) } else { None };
    let owned = existing.as_deref().is_some_and(|bytes| folder_styles::is_folder_styles_ini(&decode_ini(bytes)));
    if existing.is_some() && !owned && !backup.exists() {
        fs::copy(&ini, &backup).map_err(|e| e.to_string())?;
    }
    if !baseline.exists() {
        let ini_attrs = backup.exists().then(|| attributes(&backup)).transpose()?;
        let mut data = format!("folder={folder_attrs}\n");
        if let Some(value) = ini_attrs {
            data.push_str(&format!("ini={value}\n"));
        }
        fs::write(&baseline, data).map_err(|e| e.to_string())?;
        set_attributes(&baseline, FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0)?;
    }
    if ini.exists() {
        set_attributes(&ini, attributes(&ini)? & !FILE_ATTRIBUTE_READONLY.0)?;
    }
    let text = folder_styles::desktop_ini(&icon.to_string_lossy());
    let mut bytes = vec![0xff, 0xfe];
    for unit in text.encode_utf16() {
        bytes.extend_from_slice(&unit.to_le_bytes());
    }
    fs::write(&ini, bytes).map_err(|e| e.to_string())?;
    set_attributes(&ini, FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0)?;
    set_attributes(folder, folder_attrs | FILE_ATTRIBUTE_READONLY.0)?;
    notify_item(folder);
    Ok(())
}

fn restore_one(folder: &Path) -> Result<bool, String> {
    let ini = folder.join("desktop.ini");
    if !ini.exists() {
        return Ok(false);
    }
    let text = decode_ini(&fs::read(&ini).map_err(|e| e.to_string())?);
    if !folder_styles::is_folder_styles_ini(&text) {
        return Ok(false);
    }
    let backup = folder.join(BACKUP);
    let baseline_path = folder.join(BASELINE);
    let baseline = read_original(&baseline_path)?;
    set_attributes(&ini, attributes(&ini)? & !FILE_ATTRIBUTE_READONLY.0)?;
    fs::remove_file(&ini).map_err(|e| e.to_string())?;
    if backup.exists() {
        fs::rename(&backup, &ini).map_err(|e| e.to_string())?;
    }
    if let Some(original) = baseline {
        if let Some(ini_attrs) = original.ini.filter(|_| ini.exists()) {
            set_attributes(&ini, ini_attrs)?;
        }
        set_attributes(folder, original.folder)?;
        fs::remove_file(baseline_path).map_err(|e| e.to_string())?;
    } else if backup.exists() || ini.exists() {
        // Legacy script behavior: restoring its backup leaves the folder ReadOnly.
        set_attributes(folder, attributes(folder)? | FILE_ATTRIBUTE_READONLY.0)?;
    } else {
        // The legacy script had no backup, so remove only the ReadOnly bit it added.
        set_attributes(folder, attributes(folder)? & !FILE_ATTRIBUTE_READONLY.0)?;
    }
    notify_item(folder);
    Ok(true)
}

fn read_original(path: &Path) -> Result<Option<Original>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.to_string()),
    };
    let get = |key: &str| text.lines().find_map(|line| line.strip_prefix(key)?.parse::<u32>().ok());
    Ok(Some(Original { folder: get("folder=").ok_or_else(|| "Folder style backup is damaged".to_string())?, ini: get("ini=") }))
}

fn attributes(path: &Path) -> Result<u32, String> {
    let wide = wide(path);
    let value = unsafe { GetFileAttributesW(PCWSTR(wide.as_ptr())) };
    (value != u32::MAX).then_some(value).ok_or_else(|| std::io::Error::last_os_error().to_string())
}

fn set_attributes(path: &Path, value: u32) -> Result<(), String> {
    let wide = wide(path);
    let value = value & !FILE_ATTRIBUTE_DIRECTORY.0;
    unsafe { SetFileAttributesW(PCWSTR(wide.as_ptr()), FILE_FLAGS_AND_ATTRIBUTES(value)).map_err(|e| e.to_string()) }
}

fn wide(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}

fn decode_ini(bytes: &[u8]) -> String {
    if bytes.starts_with(&[0xff, 0xfe]) {
        let (words, _) = bytes[2..].as_chunks::<2>();
        String::from_utf16_lossy(&words.iter().map(|b| u16::from_le_bytes(*b)).collect::<Vec<_>>())
    } else if bytes.starts_with(&[0xfe, 0xff]) {
        let (words, _) = bytes[2..].as_chunks::<2>();
        String::from_utf16_lossy(&words.iter().map(|b| u16::from_be_bytes(*b)).collect::<Vec<_>>())
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

fn notify_item(path: &Path) {
    let wide = wide(path);
    unsafe { SHChangeNotify(SHCNE_ATTRIBUTES | SHCNE_UPDATEITEM, SHCNF_PATHW, Some(wide.as_ptr() as *const c_void), None) };
}

fn notify_directory(path: &Path) {
    let wide = wide(path);
    unsafe { SHChangeNotify(SHCNE_UPDATEDIR, SHCNF_PATHW, Some(wide.as_ptr() as *const c_void), None) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp_folder() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!("smooth-folder-styles-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        fs::create_dir(&path).unwrap();
        path
    }

    #[test]
    fn smooth_backup_restores_ini_bytes_and_folder_attributes_exactly() {
        let folder = temp_folder();
        let ini = folder.join("desktop.ini");
        let original = b"[.ShellClassInfo]\r\nIconResource=C:\\original.ico,0\r\n";
        fs::write(&ini, original).unwrap();
        set_attributes(&ini, attributes(&ini).unwrap() | FILE_ATTRIBUTE_SYSTEM.0).unwrap();
        set_attributes(&folder, attributes(&folder).unwrap() | FILE_ATTRIBUTE_HIDDEN.0).unwrap();
        let folder_attrs = attributes(&folder).unwrap();
        let ini_attrs = attributes(&ini).unwrap();

        apply_one(&folder, Path::new(r"C:\Smooth\folder-icons\Crimson-Ink.ico")).unwrap();
        assert!(folder_styles::is_folder_styles_ini(&decode_ini(&fs::read(&ini).unwrap())));
        assert!(restore_one(&folder).unwrap());
        assert_eq!(fs::read(&ini).unwrap(), original);
        assert_eq!(attributes(&ini).unwrap(), ini_attrs);
        assert_eq!(attributes(&folder).unwrap(), folder_attrs);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn legacy_restore_only_touches_marked_ini_and_follows_backup_rule() {
        let with_backup = temp_folder();
        let ini = with_backup.join("desktop.ini");
        fs::write(&ini, "[.ShellClassInfo]\nIconResource=C:\\FolderStyles\\Obsidian.ico,0\n").unwrap();
        fs::write(with_backup.join(BACKUP), "original ini").unwrap();
        set_attributes(&with_backup, attributes(&with_backup).unwrap() | FILE_ATTRIBUTE_READONLY.0).unwrap();
        assert!(restore_one(&with_backup).unwrap());
        assert_eq!(fs::read_to_string(&ini).unwrap(), "original ini");
        assert_ne!(attributes(&with_backup).unwrap() & FILE_ATTRIBUTE_READONLY.0, 0);
        fs::remove_dir_all(with_backup).unwrap();

        let without_backup = temp_folder();
        let ini = without_backup.join("desktop.ini");
        fs::write(&ini, "[.ShellClassInfo]\nIconResource=C:\\FolderStyles\\Obsidian.ico,0\n").unwrap();
        set_attributes(&without_backup, attributes(&without_backup).unwrap() | FILE_ATTRIBUTE_READONLY.0).unwrap();
        assert!(restore_one(&without_backup).unwrap());
        assert!(!ini.exists());
        assert_eq!(attributes(&without_backup).unwrap() & FILE_ATTRIBUTE_READONLY.0, 0);
        fs::remove_dir_all(without_backup).unwrap();
    }

    #[test]
    fn applying_selected_temp_folder_changes_only_its_icon() {
        let root = temp_folder();
        let first = root.join("Projects");
        let second = root.join("Downloads");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let folders = vec![Folder { name: "Projects".into(), path: first.clone() }, Folder { name: "Downloads".into(), path: second.clone() }];
        let icons_dir = root.join("icons");
        let icon = root.join("Crimson-Ink.ico");
        fs::write(&icon, b"temporary icon data").unwrap();
        let names = vec!["Projects".to_string()];
        let failures = apply_folders(&folders, Some(&names), &names, Look::CrimsonInk, Look::Obsidian, &icons_dir);
        assert!(failures.is_empty());
        let styled = decode_ini(&fs::read(first.join("desktop.ini")).unwrap());
        assert!(styled.contains("Crimson-Ink.ico"));
        assert!(!second.join("desktop.ini").exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_temp_folder_failure_does_not_stop_the_next_folder() {
        let root = temp_folder();
        let good = root.join("Good");
        fs::create_dir(&good).unwrap();
        let folders = vec![Folder { name: "Missing".into(), path: root.join("Missing") }, Folder { name: "Good".into(), path: good.clone() }];
        let failures = apply_folders(&folders, None, &[], Look::CrimsonInk, Look::Obsidian, &root);
        assert_eq!(failures.len(), 1);
        assert_eq!(failures[0].folder, "Missing");
        assert!(good.join("desktop.ini").exists());
        fs::remove_dir_all(root).unwrap();
    }
}
