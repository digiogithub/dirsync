mod cli;
mod diff;
mod git_history;
mod merge;
mod scanner;
mod ui;

use anyhow::Result;
use clap::Parser;
use cli::{Cli, Mode};

fn main() -> Result<()> {
    let cli = Cli::parse();

    if !cli.left.exists() {
        anyhow::bail!("Left directory does not exist: {}", cli.left.display());
    }
    if !cli.right.exists() {
        anyhow::bail!("Right directory does not exist: {}", cli.right.display());
    }

    eprintln!("🔍 Scanning directories...");
    let scan = scanner::scan_dirs(&cli.left, &cli.right, &cli.excludes)?;

    eprintln!("📜 Loading git history...");
    let git_ctx = git_history::load_git_context(&cli.left, &cli.right);

    eprintln!("🔀 Computing differences...");
    let diffs = diff::compute_diffs(&scan, &git_ctx)?;

    match cli.mode() {
        Mode::DryRun => {
            println!("\n=== DRY RUN MODE ===\n");
            dry_run_report(&diffs);
        }
        Mode::Auto => {
            println!("\n=== AUTO SYNC MODE ===\n");
            merge::auto_sync(&diffs, &cli.left, &cli.right, cli.verbose)?;
        }
        Mode::ForceLeft => {
            println!("\n=== FORCE SYNC: RIGHT -> LEFT ===\n");
            merge::force_sync(
                &diffs,
                &cli.left,
                &cli.right,
                merge::Direction::LeftFromRight,
                cli.verbose,
            )?;
        }
        Mode::ForceRight => {
            println!("\n=== FORCE SYNC: LEFT -> RIGHT ===\n");
            merge::force_sync(
                &diffs,
                &cli.left,
                &cli.right,
                merge::Direction::RightFromLeft,
                cli.verbose,
            )?;
        }
        Mode::Interactive => {
            ui::run_tui(diffs, cli.left.clone(), cli.right.clone())?;
        }
    }

    Ok(())
}

fn dry_run_report(diffs: &[diff::FileDiff]) {
    let mut only_left = 0usize;
    let mut only_right = 0usize;
    let mut modified = 0usize;
    let mut identical = 0usize;
    let mut conflicts = 0usize;

    for d in diffs {
        match d.status {
            diff::DiffStatus::OnlyLeft => only_left += 1,
            diff::DiffStatus::OnlyRight => only_right += 1,
            diff::DiffStatus::Modified => modified += 1,
            diff::DiffStatus::Identical => identical += 1,
            diff::DiffStatus::Conflict => conflicts += 1,
        }
    }

    println!("Summary:");
    println!("  Identical files  : {}", identical);
    println!("  Only in LEFT     : {}", only_left);
    println!("  Only in RIGHT    : {}", only_right);
    println!("  Modified         : {}", modified);
    println!("  Conflicts        : {}", conflicts);
    println!();

    for d in diffs {
        match d.status {
            diff::DiffStatus::Identical => {}
            diff::DiffStatus::OnlyLeft => println!("  [LEFT ONLY ] {}", d.rel_path),
            diff::DiffStatus::OnlyRight => println!("  [RIGHT ONLY] {}", d.rel_path),
            diff::DiffStatus::Modified => println!("  [MODIFIED  ] {}", d.rel_path),
            diff::DiffStatus::Conflict => println!("  [CONFLICT  ] {}", d.rel_path),
        }
    }
}
