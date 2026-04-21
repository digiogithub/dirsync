use crate::diff::{DiffStatus, FileDiff, MergeAction};
use crate::git_history::Side;
use anyhow::Result;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub enum Direction {
    LeftFromRight, // right → left
    RightFromLeft, // left  → right
}

// ── auto sync ───────────────────────────────────────────────────────────────

pub fn auto_sync(
    diffs: &[FileDiff],
    left_root: &Path,
    right_root: &Path,
    verbose: bool,
) -> Result<()> {
    let mut synced = 0usize;
    let mut skipped = 0usize;
    let mut conflicts = 0usize;

    for d in diffs {
        match d.status {
            DiffStatus::Identical => continue,

            DiffStatus::Conflict => {
                println!("  [!] CONFLICT (skipped): {}", d.rel_path);
                conflicts += 1;
            }

            DiffStatus::OnlyLeft => {
                let dst = right_root.join(&d.rel_path);
                copy_file(d.left_path.as_ref().unwrap(), &dst, verbose)?;
                synced += 1;
            }

            DiffStatus::OnlyRight => {
                let dst = left_root.join(&d.rel_path);
                copy_file(d.right_path.as_ref().unwrap(), &dst, verbose)?;
                synced += 1;
            }

            DiffStatus::Modified => match &d.git_newer {
                Some(Side::Left) => {
                    let dst = right_root.join(&d.rel_path);
                    if verbose {
                        println!("  [→] {} (git: left newer)", d.rel_path);
                    }
                    copy_file(d.left_path.as_ref().unwrap(), &dst, false)?;
                    synced += 1;
                }
                Some(Side::Right) => {
                    let dst = left_root.join(&d.rel_path);
                    if verbose {
                        println!("  [←] {} (git: right newer)", d.rel_path);
                    }
                    copy_file(d.right_path.as_ref().unwrap(), &dst, false)?;
                    synced += 1;
                }
                None => {
                    println!("  [?] SKIPPED (ambiguous): {}", d.rel_path);
                    skipped += 1;
                }
            },
        }
    }

    println!("\nAuto sync complete:");
    println!("  Synced    : {}", synced);
    println!("  Skipped   : {}", skipped);
    println!("  Conflicts : {}", conflicts);
    Ok(())
}

// ── force sync ──────────────────────────────────────────────────────────────

pub fn force_sync(
    diffs: &[FileDiff],
    left_root: &Path,
    right_root: &Path,
    direction: Direction,
    verbose: bool,
) -> Result<()> {
    let mut count = 0usize;

    for d in diffs {
        if d.status == DiffStatus::Identical {
            continue;
        }

        match direction {
            Direction::LeftFromRight => {
                // right wins → copy right into left; if right-only delete left
                if let Some(src) = &d.right_path {
                    copy_file(src, &left_root.join(&d.rel_path), verbose)?;
                    count += 1;
                } else if let Some(lp) = &d.left_path {
                    if verbose {
                        println!("  [DEL] {}", d.rel_path);
                    }
                    let _ = std::fs::remove_file(lp);
                    count += 1;
                }
            }
            Direction::RightFromLeft => {
                // left wins → copy left into right; if left-only delete right
                if let Some(src) = &d.left_path {
                    copy_file(src, &right_root.join(&d.rel_path), verbose)?;
                    count += 1;
                } else if let Some(rp) = &d.right_path {
                    if verbose {
                        println!("  [DEL] {}", d.rel_path);
                    }
                    let _ = std::fs::remove_file(rp);
                    count += 1;
                }
            }
        }
    }

    println!("\nForce sync complete: {} files processed", count);
    Ok(())
}

// ── apply a single queued action ─────────────────────────────────────────────

pub fn apply_action(diff: &FileDiff, left_root: &Path, right_root: &Path) -> Result<()> {
    match &diff.action {
        MergeAction::Skip => {}

        MergeAction::UseLeft => {
            if let Some(src) = &diff.left_path {
                copy_file(src, &right_root.join(&diff.rel_path), false)?;
            }
        }

        MergeAction::UseRight => {
            if let Some(src) = &diff.right_path {
                copy_file(src, &left_root.join(&diff.rel_path), false)?;
            }
        }

        MergeAction::UseMerged(content) => {
            for root in [left_root, right_root] {
                let dst = root.join(&diff.rel_path);
                if let Some(p) = dst.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&dst, content)?;
            }
        }
    }
    Ok(())
}

// ── helpers ──────────────────────────────────────────────────────────────────

fn copy_file(src: &Path, dst: &Path, verbose: bool) -> Result<()> {
    if let Some(p) = dst.parent() {
        std::fs::create_dir_all(p)?;
    }
    if verbose {
        println!("  [COPY] {} -> {}", src.display(), dst.display());
    }
    std::fs::copy(src, dst)?;
    Ok(())
}
