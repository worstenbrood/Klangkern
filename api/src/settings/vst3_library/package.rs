use std::{
    fs::{self, File, OpenOptions},
    io::{self, Cursor, Read, Seek, SeekFrom},
    path::{Component, Path, PathBuf},
};

const MAX_EXTRACTED_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ZIP_ENTRIES: usize = 1024;
const LINUX_MODULE_DIR: &str = "Contents/aarch64-linux";
const WINDOWS_MODULE_DIR: &str = "Contents/x86_64-win";

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty() && !name.starts_with('.') && name.len() <= 180
        && !name.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':'))
}

pub(super) fn prepare(root: &Path, name: &str, data: &[u8]) -> io::Result<(PathBuf, bool)> {
    if !valid_name(name) { return Err(invalid("Invalid upload filename.")); }
    let filename = Path::new(name);
    match filename.extension().and_then(|part| part.to_str()).map(str::to_ascii_lowercase).as_deref() {
        Some("zip") => unpack(root, data),
        Some("vst3") => wrap_binary(root, filename, data),
        _ => Err(invalid("Upload a VST3 binary or a ZIP containing one VST3 bundle.")),
    }
}

fn wrap_binary(root: &Path, filename: &Path, bytes: &[u8]) -> io::Result<(PathBuf, bool)> {
    let mut cursor = Cursor::new(bytes);
    let windows = match architecture(&mut cursor) {
        Some(windows) => windows,
        None => return Err(invalid("Expected a Windows x64 or native ARM64 VST3 binary.")),
    };
    let bundle = root.join(filename.with_extension("vst3"));
    let module_dir = bundle.join(if windows { WINDOWS_MODULE_DIR } else { LINUX_MODULE_DIR });
    fs::create_dir_all(&module_dir)?;
    let extension = if windows { "vst3" } else { "so" };
    fs::write(module_dir.join(filename.with_extension(extension)), bytes)?;
    Ok((bundle, windows))
}

fn unpack(root: &Path, data: &[u8]) -> io::Result<(PathBuf, bool)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data)).map_err(|_| invalid("Invalid ZIP archive."))?;
    if archive.len() > MAX_ZIP_ENTRIES { return Err(invalid("The ZIP has too many entries.")); }
    let mut bundle = None;
    let mut bundle_path = None;
    let mut standalone = None;
    let mut extracted = 0;
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|_| invalid("Unreadable ZIP entry."))?;
        let raw_name = entry.name().map_err(|_| invalid("Invalid ZIP filename."))?;
        if raw_name.split('/').any(|part| part == "..") || raw_name.contains(['\\', ':']) {
            return Err(invalid("Unsafe ZIP path."));
        }
        let path = entry.enclosed_name().ok_or_else(|| invalid("Unsafe ZIP path."))?;
        if entry.is_symlink() || entry.unix_mode().is_some_and(|mode|
            !matches!(mode & 0o170000, 0 | 0o040000 | 0o100000)) {
            return Err(invalid("The ZIP contains a link or special file."));
        }
        let parts: Vec<_> = path.components().filter_map(|part| match part {
            Component::Normal(name) => Some(name), _ => None,
        }).collect();
        let Some(bundle_index) = parts.iter().position(|part| Path::new(part).extension().is_some_and(|ext| ext == "vst3")) else {
            continue;
        };
        let name = parts[bundle_index].to_str().filter(|name| valid_name(name))
            .ok_or_else(|| invalid("Invalid VST3 bundle name."))?;
        let origin: PathBuf = parts[..=bundle_index].iter().collect();
        if bundle_path.as_ref().is_some_and(|existing| existing != &origin) {
            return Err(invalid("Upload one plug-in per ZIP."));
        }
        bundle_path = Some(origin);
        bundle = Some(name.to_string());
        let relative: PathBuf = parts[bundle_index + 1..].iter().collect();
        if relative.as_os_str().is_empty() && !entry.is_dir() {
            if standalone.is_some() || root.join(name).exists() { return Err(invalid("Duplicate ZIP path.")); }
            if entry.size() > MAX_EXTRACTED_BYTES { return Err(invalid("The ZIP is too large when extracted.")); }
            let mut binary = Vec::new();
            entry.take(MAX_EXTRACTED_BYTES + 1).read_to_end(&mut binary)?;
            if binary.len() as u64 > MAX_EXTRACTED_BYTES { return Err(invalid("The ZIP is too large when extracted.")); }
            standalone = Some(binary);
            continue;
        }
        if standalone.is_some() { return Err(invalid("Duplicate ZIP path.")); }
        let target = root.join(name).join(relative);
        if entry.is_dir() {
            fs::create_dir_all(target)?;
            continue;
        }
        if entry.size() > MAX_EXTRACTED_BYTES - extracted { return Err(invalid("The ZIP is too large when extracted.")); }
        fs::create_dir_all(target.parent().expect("target inside staging"))?;
        let mut output = OpenOptions::new().write(true).create_new(true).open(target)
            .map_err(|error| if error.kind() == io::ErrorKind::AlreadyExists { invalid("Duplicate ZIP path.") } else { error })?;
        let limit = MAX_EXTRACTED_BYTES - extracted;
        let written = io::copy(&mut entry.take(limit + 1), &mut output)?;
        if written > limit { return Err(invalid("The ZIP is too large when extracted.")); }
        extracted += written;
    }
    let name = bundle.ok_or_else(|| invalid("The ZIP contains no VST3 bundle."))?;
    if let Some(binary) = standalone { return wrap_binary(root, Path::new(&name), &binary); }
    let bundle = root.join(name);
    for (directory, extension, windows) in [(LINUX_MODULE_DIR, "so", false), (WINDOWS_MODULE_DIR, "vst3", true)] {
        let Ok(entries) = fs::read_dir(bundle.join(directory)) else { continue };
        let modules: Vec<_> = entries.collect::<io::Result<Vec<_>>>()?.into_iter()
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == extension))
            .collect();
        if let [module] = modules.as_slice() && module.file_type()?.is_file()
            && architecture(&mut File::open(module.path())?) == Some(windows) {
            return Ok((bundle, windows));
        }
    }
    Err(invalid("The ZIP needs one Windows x64 or native ARM64 VST3 module."))
}

fn architecture(file: &mut (impl Read + Seek)) -> Option<bool> {
    let mut header = [0; 64];
    file.read_exact(&mut header).ok()?;
    if &header[..4] == b"\x7fELF" && header[4..6] == [2, 1]
        && header[16..20] == [3, 0, 183, 0] {
        return Some(false);
    }
    if &header[..2] != b"MZ" { return None; }
    let offset = u32::from_le_bytes(header[60..64].try_into().ok()?);
    file.seek(SeekFrom::Start(u64::from(offset))).ok()?;
    let mut pe = [0; 26];
    file.read_exact(&mut pe).ok()?;
    (&pe[..6] == b"PE\0\0\x64\x86" && pe[23] & 0x20 != 0
        && pe[24..26] == [0x0b, 0x02]).then_some(true)
}
