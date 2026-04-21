use clap::Parser;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(
    name = "dirsync",
    version,
    about = "Compare, diff and merge two directories with Git history awareness",
    long_about = "A powerful CLI tool to compare, diff and merge two source-code directories.\n\
Supports Git history from both repos (even unrelated histories) to help\n\
determine the chronological order of changes.\n\n\
MODES\n\
  Default (no flag)   Interactive TUI similar to kdiff3 / Beyond Compare\n\
  --dry-run           Show what would happen without modifying anything\n\
  --auto              Automatically sync files that have no conflicts\n\
  --force-left        Force sync: RIGHT content overwrites LEFT\n\
  --force-right       Force sync: LEFT  content overwrites RIGHT"
)]
pub struct Cli {
    /// Left (source A) directory
    pub left: PathBuf,

    /// Right (source B) directory
    pub right: PathBuf,

    /// Show what would be done without making any changes
    #[arg(long, conflicts_with_all = ["auto", "force_left", "force_right"])]
    pub dry_run: bool,

    /// Automatically sync files that can be merged without conflicts
    #[arg(long, conflicts_with_all = ["dry_run", "force_left", "force_right"])]
    pub auto: bool,

    /// Force sync: copy RIGHT files into LEFT (right wins everywhere)
    #[arg(long, conflicts_with_all = ["dry_run", "auto", "force_right"])]
    pub force_left: bool,

    /// Force sync: copy LEFT files into RIGHT (left wins everywhere)
    #[arg(long, conflicts_with_all = ["dry_run", "auto", "force_left"])]
    pub force_right: bool,

    /// Verbose output
    #[arg(short, long)]
    pub verbose: bool,

    /// Exclude path patterns (can be repeated). Example: --exclude '**/node_modules'
    #[arg(long = "exclude")]
    pub excludes: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub enum Mode {
    Interactive,
    DryRun,
    Auto,
    ForceLeft,
    ForceRight,
}

impl Cli {
    pub fn mode(&self) -> Mode {
        if self.dry_run {
            return Mode::DryRun;
        }
        if self.auto {
            return Mode::Auto;
        }
        if self.force_left {
            return Mode::ForceLeft;
        }
        if self.force_right {
            return Mode::ForceRight;
        }
        Mode::Interactive
    }
}
