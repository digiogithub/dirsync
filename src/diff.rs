use crate::git_history::{GitContext, Side};
use crate::scanner::{QuickCmp, ScanResult, quick_compare};
use anyhow::Result;
use similar::{ChangeTag, TextDiff};
use std::path::PathBuf;

// ── public types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub enum DiffStatus {
    Identical,
    OnlyLeft,
    OnlyRight,
    Modified,
    Conflict,
}

#[derive(Debug, Clone, PartialEq)]
pub enum LineTag {
    Equal,
    Insert,
    Delete,
}

#[derive(Debug, Clone)]
pub struct HunkLine {
    pub tag: LineTag,
    pub left_no: Option<usize>,
    pub right_no: Option<usize>,
    pub content: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum MergeAction {
    Skip,
    UseLeft,
    UseRight,
    UseMerged(String),
}

#[derive(Debug, Clone)]
pub struct FileDiff {
    pub rel_path: String,
    pub status: DiffStatus,
    pub left_path: Option<PathBuf>,
    pub right_path: Option<PathBuf>,
    pub left_size: Option<u64>,
    pub right_size: Option<u64>,
    pub is_binary: bool,
    pub diff_lines: Vec<HunkLine>,
    pub git_newer: Option<Side>,
    pub action: MergeAction,
    // cached for the TUI git-history popup
    pub git_summary: String,
}

impl FileDiff {
    pub fn can_merge(&self) -> bool {
        !self.is_binary && self.left_path.is_some() && self.right_path.is_some()
    }

    pub fn has_pending_action(&self) -> bool {
        self.action != MergeAction::Skip
    }

    pub fn action_label(&self) -> &'static str {
        match self.action {
            MergeAction::Skip => "Skip",
            MergeAction::UseLeft => "→ Copy LEFT → RIGHT",
            MergeAction::UseRight => "← Copy RIGHT → LEFT",
            MergeAction::UseMerged(_) => "⊕ Merged",
        }
    }
}

// ── compute ─────────────────────────────────────────────────────────────────

pub fn compute_diffs(scan: &ScanResult, git_ctx: &GitContext) -> Result<Vec<FileDiff>> {
    let mut keys: Vec<String> = {
        let mut s = std::collections::HashSet::new();
        s.extend(scan.left_files.keys().cloned());
        s.extend(scan.right_files.keys().cloned());
        s.into_iter().collect()
    };
    keys.sort();

    let mut out = Vec::with_capacity(keys.len());

    for key in keys {
        let l = scan.left_files.get(&key);
        let r = scan.right_files.get(&key);

        let git_newer = git_ctx.newer_side(&key);
        let git_summary = git_ctx.history_summary(&key);
        let is_binary =
            l.map(|e| e.is_binary).unwrap_or(false) | r.map(|e| e.is_binary).unwrap_or(false);

        let fd = match (l, r) {
            (Some(le), None) => FileDiff {
                rel_path: key.clone(),
                status: DiffStatus::OnlyLeft,
                left_path: Some(le.abs_path.clone()),
                right_path: None,
                left_size: Some(le.size),
                right_size: None,
                is_binary: le.is_binary,
                diff_lines: vec![],
                git_newer,
                git_summary,
                action: MergeAction::Skip,
            },
            (None, Some(re)) => FileDiff {
                rel_path: key.clone(),
                status: DiffStatus::OnlyRight,
                left_path: None,
                right_path: Some(re.abs_path.clone()),
                left_size: None,
                right_size: Some(re.size),
                is_binary: re.is_binary,
                diff_lines: vec![],
                git_newer,
                git_summary,
                action: MergeAction::Skip,
            },
            (Some(le), Some(re)) => {
                if quick_compare(le, re) == QuickCmp::Identical {
                    FileDiff {
                        rel_path: key.clone(),
                        status: DiffStatus::Identical,
                        left_path: Some(le.abs_path.clone()),
                        right_path: Some(re.abs_path.clone()),
                        left_size: Some(le.size),
                        right_size: Some(re.size),
                        is_binary,
                        diff_lines: vec![],
                        git_newer,
                        git_summary,
                        action: MergeAction::Skip,
                    }
                } else {
                    let diff_lines = if is_binary {
                        vec![]
                    } else {
                        text_diff(&le.abs_path, &re.abs_path).unwrap_or_default()
                    };
                    let status = classify_status(&git_newer, git_ctx, &key);
                    FileDiff {
                        rel_path: key.clone(),
                        status,
                        left_path: Some(le.abs_path.clone()),
                        right_path: Some(re.abs_path.clone()),
                        left_size: Some(le.size),
                        right_size: Some(re.size),
                        is_binary,
                        diff_lines,
                        git_newer,
                        git_summary,
                        action: MergeAction::Skip,
                    }
                }
            }
            (None, None) => unreachable!(),
        };
        out.push(fd);
    }

    Ok(out)
}

fn classify_status(git_newer: &Option<Side>, ctx: &GitContext, path: &str) -> DiffStatus {
    let has_l = ctx
        .file_history
        .get(path)
        .map(|h| h.iter().any(|e| e.repo_side == 0 && !e.commits.is_empty()))
        .unwrap_or(false);
    let has_r = ctx
        .file_history
        .get(path)
        .map(|h| h.iter().any(|e| e.repo_side == 1 && !e.commits.is_empty()))
        .unwrap_or(false);

    if has_l && has_r && git_newer.is_none() {
        DiffStatus::Conflict
    } else {
        DiffStatus::Modified
    }
}

// ── text diff helpers ────────────────────────────────────────────────────────

pub fn text_diff(lp: &PathBuf, rp: &PathBuf) -> Result<Vec<HunkLine>> {
    let lc = std::fs::read_to_string(lp).unwrap_or_default();
    let rc = std::fs::read_to_string(rp).unwrap_or_default();
    Ok(text_diff_strings(&lc, &rc))
}

pub fn text_diff_strings(left: &str, right: &str) -> Vec<HunkLine> {
    let diff = TextDiff::from_lines(left, right);
    let mut out = Vec::new();
    let mut ln = 0usize;
    let mut rn = 0usize;

    for change in diff.iter_all_changes() {
        let (tag, l_no, r_no) = match change.tag() {
            ChangeTag::Equal => {
                ln += 1;
                rn += 1;
                (LineTag::Equal, Some(ln), Some(rn))
            }
            ChangeTag::Delete => {
                ln += 1;
                (LineTag::Delete, Some(ln), None)
            }
            ChangeTag::Insert => {
                rn += 1;
                (LineTag::Insert, None, Some(rn))
            }
        };
        out.push(HunkLine {
            tag,
            left_no: l_no,
            right_no: r_no,
            content: change.to_string(),
        });
    }
    out
}

/// Attempt an auto-merge.  Returns (merged_text, has_conflict_markers).
pub fn attempt_merge(left: &str, right: &str) -> (String, bool) {
    let diff = TextDiff::from_lines(left, right);
    let mut result = String::new();
    let mut left_buf = String::new();
    let mut right_buf = String::new();
    let mut in_conf = false;
    let mut conflicts = false;

    for change in diff.iter_all_changes() {
        match change.tag() {
            ChangeTag::Equal => {
                if in_conf {
                    // flush conflict or auto-resolve if one side is empty
                    if left_buf.is_empty() {
                        result.push_str(&right_buf);
                    } else if right_buf.is_empty() {
                        result.push_str(&left_buf);
                    } else {
                        result.push_str("<<<<<<< LEFT\n");
                        result.push_str(&left_buf);
                        result.push_str("=======\n");
                        result.push_str(&right_buf);
                        result.push_str(">>>>>>> RIGHT\n");
                        conflicts = true;
                    }
                    left_buf.clear();
                    right_buf.clear();
                    in_conf = false;
                }
                result.push_str(change.as_str().unwrap_or(""));
            }
            ChangeTag::Delete => {
                in_conf = true;
                left_buf.push_str(change.as_str().unwrap_or(""));
            }
            ChangeTag::Insert => {
                in_conf = true;
                right_buf.push_str(change.as_str().unwrap_or(""));
            }
        }
    }

    // flush tail
    if in_conf {
        if left_buf.is_empty() {
            result.push_str(&right_buf);
        } else if right_buf.is_empty() {
            result.push_str(&left_buf);
        } else {
            result.push_str("<<<<<<< LEFT\n");
            result.push_str(&left_buf);
            result.push_str("=======\n");
            result.push_str(&right_buf);
            result.push_str(">>>>>>> RIGHT\n");
            conflicts = true;
        }
    }

    (result, conflicts)
}
