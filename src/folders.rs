use std::fs;
use std::path::{Path, PathBuf};

use crate::config::{ConfigError, expand_environment};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryEntry {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryListing {
    pub path: String,
    pub parent: String,
    pub entries: Vec<DirectoryEntry>,
    pub error: String,
}

pub fn home_directory() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .or_else(|| {
            let drive = std::env::var_os("HOMEDRIVE")?;
            let path = std::env::var_os("HOMEPATH")?;
            let mut combined = drive;
            combined.push(path);
            Some(PathBuf::from(combined))
        })
        .unwrap_or_else(|| PathBuf::from(r"C:\"))
}

pub fn list_directories(current: &str) -> DirectoryListing {
    let current = current.trim();
    if current.is_empty() {
        return DirectoryListing {
            path: String::new(),
            parent: String::new(),
            entries: drive_entries(),
            error: String::new(),
        };
    }

    let directory = nearest_existing_directory(current);
    let mut error = String::new();
    let mut entries = Vec::new();
    match fs::read_dir(&directory) {
        Ok(iterator) => {
            for entry in iterator.flatten() {
                let Ok(file_type) = entry.file_type() else {
                    continue;
                };
                if file_type.is_dir() {
                    entries.push(DirectoryEntry {
                        name: entry.file_name().to_string_lossy().into_owned(),
                        path: entry.path().to_string_lossy().into_owned(),
                    });
                }
            }
            entries.sort_by_key(|entry| entry.name.to_lowercase());
        }
        Err(read_error) => error = read_error.to_string(),
    }

    let parent = directory
        .parent()
        .filter(|parent| *parent != directory)
        .map_or_else(String::new, |parent| parent.to_string_lossy().into_owned());
    DirectoryListing {
        path: directory.to_string_lossy().into_owned(),
        parent,
        entries,
        error,
    }
}

pub fn nearest_existing_directory(value: &str) -> PathBuf {
    let expanded = expand_environment(value).unwrap_or_else(|ConfigError(_)| value.to_owned());
    let trimmed = expanded.trim();
    if trimmed.is_empty() {
        return home_directory();
    }
    let mut candidate = PathBuf::from(trimmed);
    if candidate.is_relative() {
        candidate = home_directory().join(candidate);
    }
    let mut current = candidate.as_path();
    loop {
        if current.is_dir() {
            return current.to_path_buf();
        }
        let Some(parent) = current.parent() else {
            return home_directory();
        };
        if parent == current {
            return PathBuf::from(if cfg!(windows) { r"C:\" } else { "/" });
        }
        current = parent;
    }
}

fn drive_entries() -> Vec<DirectoryEntry> {
    #[cfg(target_os = "windows")]
    {
        ('A'..='Z')
            .filter_map(|letter| {
                let path = format!("{letter}:\\");
                Path::new(&path).is_dir().then(|| DirectoryEntry {
                    name: path.clone(),
                    path,
                })
            })
            .collect()
    }
    #[cfg(not(target_os = "windows"))]
    {
        vec![DirectoryEntry {
            name: "/".to_owned(),
            path: "/".to_owned(),
        }]
    }
}

#[cfg(test)]
mod tests {
    use std::time::{SystemTime, UNIX_EPOCH};

    use super::*;

    #[test]
    fn lists_only_directories_and_reports_parent() {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("voidclient-folders-{}-{nonce}", std::process::id()));
        fs::create_dir_all(root.join("Beta")).unwrap();
        fs::create_dir_all(root.join("alpha")).unwrap();
        fs::write(root.join("file.txt"), b"file").unwrap();

        let listing = list_directories(&root.to_string_lossy());
        assert!(listing.error.is_empty());
        assert_eq!(
            listing
                .entries
                .iter()
                .map(|entry| entry.name.as_str())
                .collect::<Vec<_>>(),
            ["alpha", "Beta"]
        );
        assert_eq!(listing.parent, root.parent().unwrap().to_string_lossy());

        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn blank_path_lists_computer_roots() {
        let listing = list_directories("");
        assert!(listing.path.is_empty());
        assert!(!listing.entries.is_empty());
    }
}
