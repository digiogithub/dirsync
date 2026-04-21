use anyhow::{Context, Result};
use ignore::WalkBuilder;
use ignore::gitignore::GitignoreBuilder;
use ignore::overrides::OverrideBuilder;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct FileEntry {
    pub abs_path: PathBuf,
    pub size: u64,
    pub hash: String,
    pub is_binary: bool,
}

#[derive(Debug)]
pub struct ScanResult {
    pub left_files: HashMap<String, FileEntry>,
    pub right_files: HashMap<String, FileEntry>,
}

pub fn scan_dirs(left: &Path, right: &Path, excludes: &[String]) -> Result<ScanResult> {
    let left_files = scan_single_dir(left, excludes)?;
    let right_files = scan_single_dir(right, excludes)?;
    Ok(ScanResult {
        left_files,
        right_files,
    })
}

fn scan_single_dir(root: &Path, excludes: &[String]) -> Result<HashMap<String, FileEntry>> {
    let overrides = build_overrides(root, excludes)?;
    let mut walker = WalkBuilder::new(root);
    walker
        .follow_links(false)
        .hidden(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(true)
        .parents(true)
        .require_git(false)
        .overrides(overrides);

    let mut files = HashMap::new();

    for entry in walker.build() {
        let entry = entry?;
        if !entry.file_type().is_some_and(|kind| kind.is_file()) {
            continue;
        }

        let abs_path = entry.into_path();
        let rel = abs_path.strip_prefix(root)?;
        let rel_str = rel.to_string_lossy().replace('\\', "/");

        if rel_str.starts_with(".git/") || rel_str == ".git" {
            continue;
        }

        let meta = std::fs::metadata(&abs_path)?;
        let size = meta.len();
        let (hash, is_binary) = compute_file_hash(&abs_path)?;

        files.insert(
            rel_str,
            FileEntry {
                abs_path,
                size,
                hash,
                is_binary,
            },
        );
    }

    Ok(files)
}

fn build_overrides(root: &Path, excludes: &[String]) -> Result<ignore::overrides::Override> {
    let mut builder = OverrideBuilder::new(root);
    for exclude in excludes {
        let pattern = exclude.trim();
        if pattern.is_empty() {
            continue;
        }
        builder
            .add(&format!("!{pattern}"))
            .with_context(|| format!("invalid exclude pattern: {pattern}"))?;
    }
    builder.build().context("failed to build exclude overrides")
}

#[allow(dead_code)]
fn build_gitignore(root: &Path, excludes: &[String]) -> Result<ignore::gitignore::Gitignore> {
    let mut builder = GitignoreBuilder::new(root);
    for exclude in excludes {
        let pattern = exclude.trim();
        if pattern.is_empty() {
            continue;
        }
        builder
            .add_line(None, pattern)
            .with_context(|| format!("invalid exclude pattern: {pattern}"))?;
    }
    builder.build().context("failed to build gitignore matcher")
}

fn compute_file_hash(path: &Path) -> Result<(String, bool)> {
    let data = std::fs::read(path)?;
    let check = data.len().min(8192);
    let is_binary = data[..check].contains(&0u8);

    let mut hasher = Sha256::new();
    hasher.update(&data);
    Ok((hex::encode(hasher.finalize()), is_binary))
}

#[derive(Debug, PartialEq)]
pub enum QuickCmp {
    Identical,
    Different,
}

pub fn quick_compare(l: &FileEntry, r: &FileEntry) -> QuickCmp {
    if l.hash == r.hash {
        QuickCmp::Identical
    } else {
        QuickCmp::Different
    }
}
