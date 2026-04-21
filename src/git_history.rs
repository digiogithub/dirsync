use chrono::{DateTime, Utc};
use git2::{Repository, Sort};
use std::collections::HashMap;
use std::path::Path;

// ── public types ────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
pub struct CommitInfo {
    pub id: String,
    pub timestamp: DateTime<Utc>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct FileHistory {
    pub commits: Vec<CommitInfo>,
    /// 0 = left repo, 1 = right repo
    pub repo_side: u8,
}

#[derive(Debug, Default)]
pub struct GitContext {
    pub left_available: bool,
    pub right_available: bool,
    /// rel_path → list of per-side histories
    pub file_history: HashMap<String, Vec<FileHistory>>,
    pub left_timeline: Vec<CommitInfo>,
    pub right_timeline: Vec<CommitInfo>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Side {
    Left,
    Right,
}

// ── public API ──────────────────────────────────────────────────────────────

pub fn load_git_context(left: &Path, right: &Path) -> GitContext {
    let mut ctx = GitContext::default();

    if let Some(repo) = try_open(left) {
        ctx.left_available = true;
        ctx.left_timeline = timeline(&repo);
        load_histories(&repo, &mut ctx.file_history, 0, left);
    }
    if let Some(repo) = try_open(right) {
        ctx.right_available = true;
        ctx.right_timeline = timeline(&repo);
        load_histories(&repo, &mut ctx.file_history, 1, right);
    }

    ctx
}

impl GitContext {
    /// Which side has the most-recent commit for this file, if determinable.
    pub fn newer_side(&self, rel_path: &str) -> Option<Side> {
        let hists = self.file_history.get(rel_path)?;

        let left_latest = hists
            .iter()
            .filter(|h| h.repo_side == 0)
            .filter_map(|h| h.commits.first())
            .map(|c| c.timestamp)
            .max();

        let right_latest = hists
            .iter()
            .filter(|h| h.repo_side == 1)
            .filter_map(|h| h.commits.first())
            .map(|c| c.timestamp)
            .max();

        match (left_latest, right_latest) {
            (Some(l), Some(r)) => {
                if l > r {
                    Some(Side::Left)
                } else if r > l {
                    Some(Side::Right)
                } else {
                    None
                }
            }
            (Some(_), None) => Some(Side::Left),
            (None, Some(_)) => Some(Side::Right),
            (None, None) => None,
        }
    }

    /// Human-readable git history summary for a file.
    pub fn history_summary(&self, rel_path: &str) -> String {
        let hists = match self.file_history.get(rel_path) {
            Some(h) => h,
            None => return "No git history available".into(),
        };
        let mut lines = Vec::new();
        for h in hists {
            let side = if h.repo_side == 0 { "LEFT " } else { "RIGHT" };
            for c in h.commits.iter().take(8) {
                lines.push(format!(
                    "[{}] {} {} – {}",
                    side,
                    c.timestamp.format("%Y-%m-%d %H:%M"),
                    &c.id[..8],
                    c.message.lines().next().unwrap_or("").trim()
                ));
            }
        }
        if lines.is_empty() {
            "No commits found for this file".into()
        } else {
            lines.join("\n")
        }
    }
}

// ── internals ───────────────────────────────────────────────────────────────

fn try_open(path: &Path) -> Option<Repository> {
    Repository::discover(path).ok()
}

fn timeline(repo: &Repository) -> Vec<CommitInfo> {
    let mut rw = match repo.revwalk() {
        Ok(r) => r,
        Err(_) => return vec![],
    };
    let _ = rw.push_head();
    let _ = rw.set_sorting(Sort::TIME);
    rw.filter_map(|o| o.ok())
        .filter_map(|o| repo.find_commit(o).ok())
        .take(500)
        .map(|c| to_info(&c))
        .collect()
}

fn load_histories(
    repo: &Repository,
    map: &mut HashMap<String, Vec<FileHistory>>,
    side: u8,
    root: &Path,
) {
    let mut rw = match repo.revwalk() {
        Ok(r) => r,
        Err(_) => return,
    };
    let _ = rw.push_head();
    let _ = rw.set_sorting(Sort::TIME);

    let commits: Vec<_> = rw
        .filter_map(|o| o.ok())
        .filter_map(|o| repo.find_commit(o).ok())
        .take(300)
        .collect();

    let mut file_commits: HashMap<String, Vec<CommitInfo>> = HashMap::new();

    for (i, commit) in commits.iter().enumerate() {
        let tree = match commit.tree() {
            Ok(t) => t,
            Err(_) => continue,
        };
        let parent_tree = if i + 1 < commits.len() {
            commits[i + 1].tree().ok()
        } else {
            None
        };

        let diff = match repo.diff_tree_to_tree(parent_tree.as_ref(), Some(&tree), None) {
            Ok(d) => d,
            Err(_) => continue,
        };

        let info = to_info(commit);

        let workdir = repo.workdir().unwrap_or(root);
        let _ = diff.foreach(
            &mut |delta, _| {
                if let Some(p) = delta.new_file().path() {
                    let key = {
                        let abs = workdir.join(p);
                        if let Ok(rel) = abs.strip_prefix(root) {
                            rel.to_string_lossy().replace('\\', "/")
                        } else {
                            p.to_string_lossy().replace('\\', "/")
                        }
                    };
                    file_commits.entry(key).or_default().push(info.clone());
                }
                true
            },
            None,
            None,
            None,
        );
    }

    for (path, commits) in file_commits {
        map.entry(path).or_default().push(FileHistory {
            commits,
            repo_side: side,
        });
    }
}

fn to_info(c: &git2::Commit) -> CommitInfo {
    let ts = c.time().seconds();
    #[allow(deprecated)]
    let dt = DateTime::<Utc>::from_timestamp(ts, 0).unwrap_or_default();
    CommitInfo {
        id: c.id().to_string(),
        timestamp: dt,
        message: c.message().unwrap_or("").to_string(),
    }
}
