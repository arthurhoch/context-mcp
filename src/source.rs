use std::{
    io::{self, Read},
    path::Path,
    time::SystemTime,
};

use cap_fs_ext::{DirExt, FollowSymlinks, OpenOptionsFollowExt};
use cap_std::{
    ambient_authority,
    fs::{Dir, Metadata, OpenOptions},
};
use sha2::{Digest, Sha256};

use crate::{
    config::{Project, Source, SourceKind},
    error::{Error, Result},
    policy::{contains_secret, digest, digest_hex, plain_text},
};

pub const MAX_FILE: usize = 1_048_576;
const MAX_PATH: usize = 512;
const MAX_FILES: usize = 20_000;
const MAX_VISITED: usize = 100_000;

pub struct Candidate<'a> {
    pub source: &'a Source,
    pub path: String,
    size: u64,
    modified: SystemTime,
}

impl Candidate<'_> {
    pub fn size_for_scan(&self) -> u64 {
        if self.size <= MAX_FILE as u64 {
            self.size
        } else {
            0
        }
    }
}

pub struct SourceTree<'a> {
    dirs: Vec<(&'a Source, Dir)>,
}

pub struct TextFile {
    pub text: String,
    pub hash: String,
}

impl<'a> SourceTree<'a> {
    pub fn open(project: &'a Project) -> Result<Self> {
        let dirs = project
            .sources
            .values()
            .map(|source| Ok((source, open_root(source)?)))
            .collect::<Result<_>>()?;
        Ok(Self { dirs })
    }

    pub fn scan(&self) -> Result<(Vec<Candidate<'a>>, String)> {
        let mut files = Vec::new();
        let mut visited = 0;
        for (source, dir) in &self.dirs {
            walk(source, dir, "", &mut files, &mut visited)?;
        }
        files.sort_unstable_by(|a, b| (&a.source.id, &a.path).cmp(&(&b.source.id, &b.path)));
        let mut hash = Sha256::new();
        for file in &files {
            hash.update(file.source.id.as_bytes());
            hash.update([0]);
            hash.update(file.path.as_bytes());
            hash.update([0]);
            hash.update(file.size.to_be_bytes());
            if let Ok(age) = file.modified.duration_since(SystemTime::UNIX_EPOCH) {
                hash.update([1]);
                hash.update(age.as_nanos().to_be_bytes());
            } else if let Ok(age) = SystemTime::UNIX_EPOCH.duration_since(file.modified) {
                hash.update([0]);
                hash.update(age.as_nanos().to_be_bytes());
            }
        }
        Ok((files, digest_hex(&hash.finalize())))
    }

    pub fn read(&self, candidate: &Candidate<'_>) -> Result<Option<TextFile>> {
        let dir = self
            .dirs
            .iter()
            .find(|(source, _)| source.id == candidate.source.id)
            .map(|(_, dir)| dir)
            .ok_or_else(source_changed)?;
        load_file(
            dir,
            &candidate.path,
            Some((candidate.size, candidate.modified)),
        )
    }
}

pub fn read_evidence(source: &Source, path: &str) -> Result<TextFile> {
    if relative_path(path)? != path || !eligible(source, path) {
        return Err(blocked());
    }
    load_file(&open_root(source)?, path, None)?.ok_or_else(blocked)
}

pub fn relative_path(path: &str) -> Result<String> {
    let path = path.replace('\\', "/");
    if path.len() > MAX_PATH || path.split('/').any(|part| !valid_component(part)) {
        return Err(Error::new(
            "PATH_DENIED",
            "Use a relative file path inside the configured source.",
        ));
    }
    Ok(path)
}

fn valid_component(part: &str) -> bool {
    if part.is_empty()
        || matches!(part, "." | "..")
        || part.ends_with(['.', ' '])
        || part.chars().any(|c| {
            c.is_control() || matches!(c, ':' | '\\' | '/' | '?' | '*' | '"' | '<' | '>' | '|')
        })
    {
        return false;
    }
    let device = part
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    !matches!(device.as_str(), "con" | "nul" | "aux" | "prn")
        && !["com", "lpt"].iter().any(|prefix| {
            device.strip_prefix(prefix).is_some_and(|digit| {
                matches!(
                    digit,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        })
}

pub fn blocked_directory(name: &str, kind: SourceKind) -> bool {
    let name = name.to_ascii_lowercase();
    name.starts_with('.')
        || matches!(
            name.as_str(),
            "target"
                | "node_modules"
                | "dist"
                | "build"
                | "out"
                | "bin"
                | "obj"
                | "coverage"
                | "vendor"
                | "secrets"
                | "credentials"
        )
        || (!matches!(kind, SourceKind::Logs) && matches!(name.as_str(), "log" | "logs"))
}

pub fn eligible(source: &Source, path: &str) -> bool {
    let (directories, name) = path.rsplit_once('/').unwrap_or(("", path));
    if path.len() > MAX_PATH
        || !valid_component(name)
        || (!directories.is_empty()
            && directories
                .split('/')
                .any(|part| !valid_component(part) || blocked_directory(part, source.kind)))
        || !source.include.is_match(path)
        || source.exclude.is_match(path)
    {
        return false;
    }
    let name = name.to_ascii_lowercase();
    if name.starts_with('.')
        || name.starts_with("id_rsa")
        || name.starts_with("id_ed25519")
        || [
            "secret",
            "credential",
            "private-key",
            "private_key",
            "keystore",
            "password",
            "token",
        ]
        .iter()
        .any(|term| name.contains(term))
    {
        return false;
    }
    if matches!(source.kind, SourceKind::Logs) {
        return name.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(ext, "log" | "txt" | "jsonl" | "ndjson" | "out" | "err")
        });
    }
    let Some((_, ext)) = name.rsplit_once('.') else {
        return matches!(
            name.as_str(),
            "makefile" | "dockerfile" | "license" | "readme"
        );
    };
    matches!(
        ext,
        "md" | "mdx"
            | "txt"
            | "rst"
            | "adoc"
            | "rs"
            | "java"
            | "kt"
            | "kts"
            | "gradle"
            | "js"
            | "mjs"
            | "cjs"
            | "jsx"
            | "ts"
            | "tsx"
            | "html"
            | "css"
            | "scss"
            | "sass"
            | "ps1"
            | "psm1"
            | "psd1"
            | "sh"
            | "bash"
            | "zsh"
            | "bat"
            | "cmd"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cs"
            | "go"
            | "py"
            | "rb"
            | "lua"
            | "sql"
            | "json"
            | "yaml"
            | "yml"
            | "toml"
            | "xml"
            | "ini"
            | "cfg"
            | "conf"
            | "properties"
    )
}

fn open_root(source: &Source) -> Result<Dir> {
    let root = &source.root;
    if root
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| blocked_directory(name, source.kind))
    {
        return Err(blocked());
    }
    let volume = root
        .ancestors()
        .last()
        .ok_or_else(|| Error::new("SOURCE_UNAVAILABLE", "Invalid source root."))?;
    let relative = root.strip_prefix(volume).map_err(|_| blocked())?;
    let mut dir = Dir::open_ambient_dir(volume, ambient_authority()).map_err(source_io)?;
    for component in relative.components() {
        dir = dir
            .open_dir_nofollow(Path::new(component.as_os_str()))
            .map_err(source_io)?;
    }
    Ok(dir)
}

fn walk<'a>(
    source: &'a Source,
    dir: &Dir,
    parent: &str,
    files: &mut Vec<Candidate<'a>>,
    visited: &mut usize,
) -> Result<()> {
    for entry in dir.entries().map_err(source_io)? {
        *visited += 1;
        if *visited > MAX_VISITED {
            return Err(Error::new(
                "INDEX_LIMIT",
                "Directory scan exceeded 100000 entries. Narrow the configured roots or filters.",
            ));
        }
        let entry = entry.map_err(source_io)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid_component(&name) {
            continue;
        }
        let path = if parent.is_empty() {
            name.clone()
        } else {
            format!("{parent}/{name}")
        };
        if path.len() > MAX_PATH || source.exclude.is_match(&path) {
            continue;
        }
        let entry_type = entry.file_type().map_err(source_io)?;
        if entry_type.is_dir() && !blocked_directory(&name, source.kind) {
            let subdir = dir.open_dir_nofollow(&name).map_err(source_io)?;
            walk(source, &subdir, &path, files, visited)?;
        } else if entry_type.is_file() && eligible(source, &path) {
            let metadata = dir.symlink_metadata(&name).map_err(source_io)?;
            if metadata.is_file() {
                files.push(Candidate {
                    source,
                    path,
                    size: metadata.len(),
                    modified: modified(&metadata)?,
                });
                if files.len() > MAX_FILES {
                    return Err(Error::new(
                        "INDEX_LIMIT",
                        "Project exceeds 20000 candidate files. Narrow the configured sources.",
                    ));
                }
            }
        }
    }
    Ok(())
}

fn load_file(
    root: &Dir,
    path: &str,
    expected: Option<(u64, SystemTime)>,
) -> Result<Option<TextFile>> {
    let parts: Vec<_> = path.split('/').collect();
    let Some((name, parents)) = parts.split_last() else {
        return Err(blocked());
    };
    let mut dir = root.try_clone().map_err(source_io)?;
    for part in parents {
        #[cfg(windows)]
        if expected.is_none() {
            require_actual_name(&dir, part)?;
        }
        let metadata = dir.symlink_metadata(part).map_err(source_io)?;
        if !metadata.is_dir() {
            return Err(blocked());
        }
        dir = dir.open_dir_nofollow(part).map_err(source_io)?;
    }
    #[cfg(windows)]
    if expected.is_none() {
        require_actual_name(&dir, name)?;
    }
    let metadata = dir.symlink_metadata(name).map_err(source_io)?;
    if !metadata.is_file() {
        return Err(blocked());
    }
    if expected.is_some_and(|(size, time)| {
        size != metadata.len() || modified(&metadata).ok() != Some(time)
    }) {
        return Err(source_changed());
    }
    if metadata.len() > MAX_FILE as u64 {
        return Ok(None);
    }
    let mut options = OpenOptions::new();
    options.read(true).follow(FollowSymlinks::No);
    #[cfg(unix)]
    {
        use cap_std::fs::OpenOptionsExt;
        // A regular file can be replaced by a FIFO before open.
        options.custom_flags(libc::O_NONBLOCK);
    }
    let mut file = dir.open_with(name, &options).map_err(source_io)?;
    let before = file.metadata().map_err(source_io)?;
    if !before.is_file() {
        return Err(blocked());
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(MAX_FILE as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(source_io)?;
    let after = file.metadata().map_err(source_io)?;
    if bytes.len() as u64 != metadata.len()
        || metadata.len() != after.len()
        || modified(&metadata)? != modified(&before)?
        || modified(&before)? != modified(&after)?
    {
        return Err(source_changed());
    }
    if bytes.len() > MAX_FILE {
        return Ok(None);
    }
    let Some(text) = decode(&bytes) else {
        return Ok(None);
    };
    if !plain_text(&text) || contains_secret(&text) {
        return Ok(None);
    }
    Ok(Some(TextFile {
        text,
        hash: digest(&bytes),
    }))
}

#[cfg(windows)]
fn require_actual_name(dir: &Dir, name: &str) -> Result<()> {
    // An NTFS short-name alias can bypass filename and directory exclusion rules.
    for (index, entry) in dir.entries().map_err(source_io)?.enumerate() {
        if index == MAX_VISITED {
            return Err(Error::new(
                "SOURCE_UNAVAILABLE",
                "Directory exceeds the entry scan limit.",
            ));
        }
        if entry.map_err(source_io)?.file_name() == std::ffi::OsStr::new(name) {
            return Ok(());
        }
    }
    Err(Error::new(
        "SOURCE_MISSING",
        "Use the exact filename and casing from the source.",
    ))
}

fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(bom @ ([0xff, 0xfe] | [0xfe, 0xff])) = bytes.get(..2) {
        let (pairs, remainder) = bytes[2..].as_chunks::<2>();
        if !remainder.is_empty() {
            return None;
        }
        let words: Vec<_> = pairs
            .iter()
            .map(|&pair| {
                if bom[0] == 0xff {
                    u16::from_le_bytes(pair)
                } else {
                    u16::from_be_bytes(pair)
                }
            })
            .collect();
        return String::from_utf16(&words).ok();
    }
    String::from_utf8(
        bytes
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(bytes)
            .to_vec(),
    )
    .ok()
}

fn modified(metadata: &Metadata) -> Result<SystemTime> {
    Ok(metadata.modified().map_err(source_io)?.into_std())
}

fn source_io(error: io::Error) -> Error {
    let code = if error.kind() == io::ErrorKind::NotFound {
        "SOURCE_MISSING"
    } else {
        "SOURCE_UNAVAILABLE"
    };
    Error::new(
        code,
        "Cannot read the configured source. Check that it still exists and is accessible.",
    )
}

fn blocked() -> Error {
    Error::new(
        "PATH_DENIED",
        "The path or its content is excluded, unsupported, or outside the allowed source.",
    )
}

pub fn source_changed() -> Error {
    Error::new(
        "SOURCE_CHANGED",
        "Source changed during the scan. Run indexing again.",
    )
}
