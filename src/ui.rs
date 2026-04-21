//! Full-featured Ratatui TUI – kdiff3/Beyond-Compare style.

use anyhow::Result;
use crossterm::{
    ExecutableCommand,
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    terminal::{EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode},
};
use ratatui::{
    Frame, Terminal,
    backend::CrosstermBackend,
    layout::{Alignment, Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Scrollbar,
        ScrollbarOrientation, ScrollbarState, Wrap,
    },
};
use std::io::stdout;
use std::path::PathBuf;

use crate::diff::{DiffStatus, FileDiff, HunkLine, LineTag, MergeAction, attempt_merge};
use crate::merge::apply_action;

// ── app state ────────────────────────────────────────────────────────────────

#[derive(PartialEq, Clone)]
enum Panel {
    FileList,
    DiffView,
}

#[derive(PartialEq, Clone)]
enum Popup {
    None,
    Help,
    GitHistory,
    Confirm(Act),
}

#[derive(PartialEq, Clone)]
enum Act {
    ApplyAll,
    ApplyCurrent,
}

#[derive(PartialEq, Clone)]
enum Filter {
    All,
    DiffsOnly,
    ConflictsOnly,
}

struct App {
    diffs: Vec<FileDiff>,
    left_root: PathBuf,
    right_root: PathBuf,

    list_state: ListState,
    filter: Filter,

    diff_scroll: usize,
    diff_line_count: usize,

    panel: Panel,
    popup: Popup,
    status: String,
}

#[derive(Clone, Copy)]
struct Summary {
    total: usize,
    diffs: usize,
    conflicts: usize,
    pending: usize,
}

impl App {
    fn new(diffs: Vec<FileDiff>, left_root: PathBuf, right_root: PathBuf) -> Self {
        let mut a = Self {
            diffs,
            left_root,
            right_root,
            list_state: ListState::default(),
            filter: Filter::DiffsOnly,
            diff_scroll: 0,
            diff_line_count: 0,
            panel: Panel::FileList,
            popup: Popup::None,
            status: "Press ? for help".into(),
        };
        if !a.visible().is_empty() {
            a.list_state.select(Some(0));
        }
        a
    }

    fn visible(&self) -> Vec<usize> {
        self.diffs
            .iter()
            .enumerate()
            .filter(|(_, d)| match self.filter {
                Filter::All => true,
                Filter::DiffsOnly => d.status != DiffStatus::Identical,
                Filter::ConflictsOnly => d.status == DiffStatus::Conflict,
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn visible_len(&self) -> usize {
        self.diffs
            .iter()
            .filter(|d| match self.filter {
                Filter::All => true,
                Filter::DiffsOnly => d.status != DiffStatus::Identical,
                Filter::ConflictsOnly => d.status == DiffStatus::Conflict,
            })
            .count()
    }

    fn summary(&self) -> Summary {
        Summary {
            total: self.diffs.len(),
            diffs: self
                .diffs
                .iter()
                .filter(|d| d.status != DiffStatus::Identical)
                .count(),
            conflicts: self
                .diffs
                .iter()
                .filter(|d| d.status == DiffStatus::Conflict)
                .count(),
            pending: self.diffs.iter().filter(|d| d.has_pending_action()).count(),
        }
    }

    fn filter_label(&self) -> &'static str {
        match self.filter {
            Filter::All => "All",
            Filter::DiffsOnly => "Diffs",
            Filter::ConflictsOnly => "Conflicts",
        }
    }

    fn ensure_selection(&mut self) {
        let n = self.visible_len();
        match (n, self.list_state.selected()) {
            (0, _) => self.list_state.select(None),
            (_, None) => self.list_state.select(Some(0)),
            (_, Some(selected)) if selected >= n => self.list_state.select(Some(n - 1)),
            _ => {}
        }
    }

    fn sel_idx(&self) -> Option<usize> {
        let pos = self.list_state.selected()?;
        self.visible().get(pos).copied()
    }

    fn sel(&self) -> Option<&FileDiff> {
        self.sel_idx().map(|i| &self.diffs[i])
    }

    fn sel_mut(&mut self) -> Option<&mut FileDiff> {
        let i = self.sel_idx()?;
        Some(&mut self.diffs[i])
    }

    fn move_up(&mut self) {
        let n = self.visible_len();
        if n == 0 {
            return;
        }
        self.ensure_selection();
        self.list_state.scroll_up_by(1);
        self.diff_scroll = 0;
    }

    fn move_down(&mut self) {
        let n = self.visible_len();
        if n == 0 {
            return;
        }
        self.ensure_selection();
        self.list_state.scroll_down_by(1);
        self.diff_scroll = 0;
    }

    fn scroll_up(&mut self, n: usize) {
        self.diff_scroll = self.diff_scroll.saturating_sub(n);
    }
    fn scroll_down(&mut self, n: usize) {
        let max = self.diff_line_count.saturating_sub(1);
        self.diff_scroll = (self.diff_scroll + n).min(max);
    }

    fn set_action(&mut self, a: MergeAction) {
        if let Some(d) = self.sel_mut() {
            let name = d.rel_path.clone();
            d.action = a;
            self.status = format!("{}: {}", name, d.action_label());
        }
    }

    fn try_merge(&mut self) {
        let idx = match self.sel_idx() {
            Some(i) => i,
            None => return,
        };
        let d = &self.diffs[idx];
        if !d.can_merge() {
            self.status = if d.is_binary {
                "Cannot merge binary files".into()
            } else {
                "Merge needs files on both sides".into()
            };
            return;
        }
        let lp = d.left_path.clone().expect("merge requires left path");
        let rp = d.right_path.clone().expect("merge requires right path");
        let lc = std::fs::read_to_string(&lp).unwrap_or_default();
        let rc = std::fs::read_to_string(&rp).unwrap_or_default();
        let (merged, has_conf) = attempt_merge(&lc, &rc);
        self.status = if has_conf {
            "⚠ Merge has conflicts – review before applying".into()
        } else {
            "✓ Clean merge ready".into()
        };
        self.diffs[idx].action = MergeAction::UseMerged(merged);
    }

    fn apply_all(&mut self) -> Result<()> {
        let mut n = 0usize;
        for d in &self.diffs {
            if d.action != MergeAction::Skip {
                apply_action(d, &self.left_root, &self.right_root)?;
                n += 1;
            }
        }
        self.status = format!("✓ Applied {} action(s)", n);
        Ok(())
    }

    fn apply_current(&mut self) -> Result<()> {
        let idx = match self.sel_idx() {
            Some(i) => i,
            None => return Ok(()),
        };
        let d = self.diffs[idx].clone();
        apply_action(&d, &self.left_root, &self.right_root)?;
        self.status = format!("✓ Applied: {}", d.rel_path);
        Ok(())
    }

    fn cycle_filter(&mut self) {
        self.filter = match self.filter {
            Filter::All => Filter::DiffsOnly,
            Filter::DiffsOnly => Filter::ConflictsOnly,
            Filter::ConflictsOnly => Filter::All,
        };
        self.list_state.select(Some(0));
        self.ensure_selection();
        self.diff_scroll = 0;
        self.status = format!(
            "Filter: {}",
            match self.filter {
                Filter::All => "All files",
                Filter::DiffsOnly => "Diffs only",
                Filter::ConflictsOnly => "Conflicts only",
            }
        );
    }
}

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> Result<Self> {
        enable_raw_mode()?;
        stdout().execute(EnterAlternateScreen)?;
        Ok(Self)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let _ = stdout().execute(LeaveAlternateScreen);
    }
}

// ── entry point ──────────────────────────────────────────────────────────────

pub fn run_tui(diffs: Vec<FileDiff>, left_root: PathBuf, right_root: PathBuf) -> Result<()> {
    let _guard = TerminalGuard::enter()?;
    let mut terminal = Terminal::new(CrosstermBackend::new(stdout()))?;
    let mut app = App::new(diffs, left_root, right_root);

    loop {
        terminal.draw(|f| render(f, &mut app))?;

        if let Event::Key(key) = event::read()? {
            if key.kind != KeyEventKind::Press {
                continue;
            }

            // ── popup layer ─────────────────────────────────────────────────
            if app.popup != Popup::None {
                match key.code {
                    KeyCode::Esc | KeyCode::Char('q') | KeyCode::Char('?') => {
                        app.popup = Popup::None;
                    }
                    KeyCode::Enter => {
                        let act = app.popup.clone();
                        app.popup = Popup::None;
                        match act {
                            Popup::Confirm(Act::ApplyAll) => {
                                let _ = app.apply_all();
                            }
                            Popup::Confirm(Act::ApplyCurrent) => {
                                let _ = app.apply_current();
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
                continue;
            }

            // ── global ──────────────────────────────────────────────────────
            match key.code {
                KeyCode::Tab => {
                    app.panel = if app.panel == Panel::FileList {
                        Panel::DiffView
                    } else {
                        Panel::FileList
                    };
                    continue;
                }
                KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => break,
                _ => {}
            }

            // ── file list panel ─────────────────────────────────────────────
            if app.panel == Panel::FileList {
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => app.move_up(),
                    KeyCode::Down | KeyCode::Char('j') => app.move_down(),
                    KeyCode::Char('q') => break,
                    KeyCode::Char('?') => app.popup = Popup::Help,
                    KeyCode::Char('g') => app.popup = Popup::GitHistory,
                    KeyCode::Char('f') => app.cycle_filter(),
                    KeyCode::Char('l') | KeyCode::Right => app.set_action(MergeAction::UseLeft),
                    KeyCode::Char('r') | KeyCode::Left => app.set_action(MergeAction::UseRight),
                    KeyCode::Char('s') => app.set_action(MergeAction::Skip),
                    KeyCode::Char('m') => app.try_merge(),
                    KeyCode::Char('a') => app.popup = Popup::Confirm(Act::ApplyAll),
                    KeyCode::Enter => {
                        if app
                            .sel()
                            .map(|d| d.action != MergeAction::Skip)
                            .unwrap_or(false)
                        {
                            app.popup = Popup::Confirm(Act::ApplyCurrent);
                        } else {
                            app.panel = Panel::DiffView;
                        }
                    }
                    _ => {}
                }
            } else {
                // ── diff view panel ─────────────────────────────────────────
                match key.code {
                    KeyCode::Up | KeyCode::Char('k') => app.scroll_up(1),
                    KeyCode::Down | KeyCode::Char('j') => app.scroll_down(1),
                    KeyCode::PageUp => app.scroll_up(20),
                    KeyCode::PageDown => app.scroll_down(20),
                    KeyCode::Home | KeyCode::Char('g') => app.diff_scroll = 0,
                    KeyCode::End | KeyCode::Char('G') => {
                        app.diff_scroll = app.diff_line_count.saturating_sub(1);
                    }
                    KeyCode::Esc | KeyCode::Char('q') => app.panel = Panel::FileList,
                    _ => {}
                }
            }
        }
    }

    Ok(())
}

// ── render ────────────────────────────────────────────────────────────────────

fn render(f: &mut Frame, app: &mut App) {
    let area = f.area();
    let vchunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(area);

    render_title(f, vchunks[0], app);
    render_body(f, vchunks[1], app);
    render_statusbar(f, vchunks[2], app);

    match &app.popup.clone() {
        Popup::Help => popup_help(f, area),
        Popup::GitHistory => popup_git(f, area, app),
        Popup::Confirm(a) => popup_confirm(f, area, a.clone()),
        Popup::None => {}
    }
}

fn render_title(f: &mut Frame, area: Rect, app: &App) {
    let ln = app
        .left_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.left_root.display().to_string());
    let rn = app
        .right_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| app.right_root.display().to_string());
    let summary = app.summary();
    let title = format!(
        " dirsync │ ◀ {ln} │ {rn} ▶ │ total:{} diffs:{} conflicts:{} pending:{}  [?]=help [Tab]=panels ",
        summary.total, summary.diffs, summary.conflicts, summary.pending
    );
    f.render_widget(
        Paragraph::new(title).style(
            Style::default()
                .bg(Color::DarkGray)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        ),
        area,
    );
}

fn render_body(f: &mut Frame, area: Rect, app: &mut App) {
    let hchunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(28), Constraint::Percentage(72)])
        .split(area);
    render_file_list(f, hchunks[0], app);
    render_diff_panel(f, hchunks[1], app);
}

fn render_file_list(f: &mut Frame, area: Rect, app: &mut App) {
    let active = app.panel == Panel::FileList;
    let border = if active {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };
    let filter_label = app.filter_label();

    app.ensure_selection();

    let vis = app.visible();
    let items: Vec<ListItem> = vis
        .iter()
        .map(|&idx| {
            let d = &app.diffs[idx];
            let (sym, col) = status_sym(&d.status);
            let act = match &d.action {
                MergeAction::Skip => ' ',
                MergeAction::UseLeft => '→',
                MergeAction::UseRight => '←',
                MergeAction::UseMerged(_) => '⊕',
            };
            let max = (area.width as usize).saturating_sub(6);
            let name = if d.rel_path.len() > max {
                format!("…{}", &d.rel_path[d.rel_path.len() - max..])
            } else {
                d.rel_path.clone()
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    sym.to_string(),
                    Style::default().fg(col).add_modifier(Modifier::BOLD),
                ),
                Span::raw(format!("{} ", act)),
                Span::styled(name, Style::default().fg(col)),
            ]))
        })
        .collect();

    let list = List::new(items)
        .block(
            Block::default()
                .title(format!(
                    " Files [{filter_label}] ({}/{}) (f) ",
                    app.list_state.selected().map(|v| v + 1).unwrap_or(0),
                    vis.len()
                ))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(border),
        )
        .highlight_style(
            Style::default()
                .bg(Color::Blue)
                .fg(Color::White)
                .add_modifier(Modifier::BOLD),
        )
        .highlight_symbol("▶ ");

    f.render_stateful_widget(list, area, &mut app.list_state);
}

fn render_diff_panel(f: &mut Frame, area: Rect, app: &mut App) {
    let active = app.panel == Panel::DiffView;
    let border = if active {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    };

    let Some(d) = app.sel() else {
        f.render_widget(
            Paragraph::new("  No file selected").block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .border_style(border),
            ),
            area,
        );
        return;
    };
    let d = d.clone();

    let vchunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(0)])
        .split(area);

    render_diff_header(f, vchunks[0], &d, border);
    render_diff_body(f, vchunks[1], &d, app, border);
}

fn render_diff_header(f: &mut Frame, area: Rect, d: &FileDiff, border: Style) {
    let (sym, col) = status_sym(&d.status);
    let act_str = format!("[ {} ]", d.action_label().to_lowercase());
    let git_hint = match &d.git_newer {
        Some(crate::git_history::Side::Left) => " 📜git:LEFT newer",
        Some(crate::git_history::Side::Right) => " 📜git:RIGHT newer",
        None => "",
    };
    let bin = if d.is_binary { " [BIN]" } else { "" };

    let lines = vec![
        Line::from(vec![
            Span::styled(
                format!(" {sym} "),
                Style::default().fg(col).add_modifier(Modifier::BOLD),
            ),
            Span::raw(format!(" {} ", d.rel_path)),
            Span::styled(act_str, Style::default().fg(Color::Yellow)),
            Span::styled(git_hint.to_string(), Style::default().fg(Color::Magenta)),
            Span::styled(bin.to_string(), Style::default().fg(Color::Red)),
        ]),
        Line::from(Span::styled(
            format!(
                "  L:{} R:{}  │ [l]=use-left [r]=use-right [m]=merge [s]=skip [Enter]=apply [a]=apply-all",
                fmt_size(d.left_size),
                fmt_size(d.right_size)
            ),
            Style::default().fg(Color::DarkGray),
        )),
    ];

    f.render_widget(
        Paragraph::new(lines).block(
            Block::default()
                .borders(Borders::LEFT | Borders::TOP | Borders::RIGHT)
                .border_type(BorderType::Rounded)
                .border_style(border),
        ),
        area,
    );
}

fn render_diff_body(f: &mut Frame, area: Rect, d: &FileDiff, app: &mut App, border: Style) {
    let block = Block::default()
        .borders(Borders::LEFT | Borders::BOTTOM | Borders::RIGHT)
        .border_type(BorderType::Rounded)
        .border_style(border);

    if d.is_binary {
        f.render_widget(
            Paragraph::new(vec![
                Line::from(""),
                Line::from(Span::styled(
                    "  ⬛ Binary file – no diff available",
                    Style::default().fg(Color::Yellow),
                )),
                Line::from(format!(
                    "  L: {}",
                    d.left_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                )),
                Line::from(format!(
                    "  R: {}",
                    d.right_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                )),
            ])
            .block(block),
            area,
        );
        return;
    }

    match d.status {
        DiffStatus::Identical => {
            f.render_widget(
                Paragraph::new(Span::styled(
                    "  Files are identical ✓",
                    Style::default().fg(Color::DarkGray),
                ))
                .block(block),
                area,
            );
            return;
        }
        DiffStatus::OnlyLeft | DiffStatus::OnlyRight => {
            render_single(f, area, d, app, block);
            return;
        }
        _ => {}
    }

    render_side_by_side(f, area, d, app, border);
}

fn render_single(f: &mut Frame, area: Rect, d: &FileDiff, app: &mut App, block: Block) {
    let path = d.left_path.as_ref().or(d.right_path.as_ref());
    let col = if d.status == DiffStatus::OnlyLeft {
        Color::Green
    } else {
        Color::Yellow
    };
    let content = path
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    app.diff_line_count = content.lines().count();

    let lines: Vec<Line> = content
        .lines()
        .enumerate()
        .skip(app.diff_scroll)
        .take(area.height as usize)
        .map(|(i, l)| {
            Line::from(vec![
                Span::styled(
                    format!("{:4} ", i + 1),
                    Style::default().fg(Color::DarkGray),
                ),
                Span::styled(l.to_string(), Style::default().fg(col)),
            ])
        })
        .collect();

    f.render_widget(Paragraph::new(lines).block(block), area);
}

fn render_side_by_side(f: &mut Frame, area: Rect, d: &FileDiff, app: &mut App, border: Style) {
    let hchunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Percentage(50), Constraint::Percentage(50)])
        .split(area);

    app.diff_line_count = d.diff_lines.len();
    let scroll = app.diff_scroll;
    let height = area.height.saturating_sub(2) as usize;
    let visible: Vec<&HunkLine> = d.diff_lines.iter().skip(scroll).take(height).collect();

    let left_lines: Vec<Line> = visible
        .iter()
        .map(|hl| match hl.tag {
            LineTag::Delete => diff_line(
                hl.left_no,
                &hl.content,
                Color::Red,
                Color::Rgb(50, 0, 0),
                "-",
            ),
            LineTag::Equal => diff_line(hl.left_no, &hl.content, Color::White, Color::Reset, " "),
            LineTag::Insert => diff_line(None, "", Color::DarkGray, Color::Reset, " "),
        })
        .collect();

    let right_lines: Vec<Line> = visible
        .iter()
        .map(|hl| match hl.tag {
            LineTag::Insert => diff_line(
                hl.right_no,
                &hl.content,
                Color::Green,
                Color::Rgb(0, 40, 0),
                "+",
            ),
            LineTag::Equal => diff_line(hl.right_no, &hl.content, Color::White, Color::Reset, " "),
            LineTag::Delete => diff_line(None, "", Color::DarkGray, Color::Reset, " "),
        })
        .collect();

    f.render_widget(
        Paragraph::new(left_lines).block(
            Block::default()
                .title(" ◀ LEFT ")
                .borders(Borders::LEFT | Borders::TOP | Borders::BOTTOM)
                .border_type(BorderType::Rounded)
                .border_style(border.fg(Color::Green)),
        ),
        hchunks[0],
    );

    let mut sb_state = ScrollbarState::new(d.diff_lines.len()).position(scroll);
    f.render_widget(
        Paragraph::new(right_lines).block(
            Block::default()
                .title(" RIGHT ▶ ")
                .borders(Borders::RIGHT | Borders::TOP | Borders::BOTTOM)
                .border_type(BorderType::Rounded)
                .border_style(border.fg(Color::Yellow)),
        ),
        hchunks[1],
    );
    f.render_stateful_widget(
        Scrollbar::new(ScrollbarOrientation::VerticalRight),
        hchunks[1],
        &mut sb_state,
    );
}

fn diff_line<'a>(
    lineno: Option<usize>,
    content: &str,
    fg: Color,
    bg: Color,
    prefix: &str,
) -> Line<'a> {
    let no = lineno
        .map(|n| format!("{:4}", n))
        .unwrap_or_else(|| "    ".into());
    let txt = content.trim_end_matches('\n').to_string();
    Line::from(vec![
        Span::styled(no + " ", Style::default().fg(Color::DarkGray)),
        Span::styled(prefix.to_string(), Style::default().fg(fg)),
        Span::styled(txt, Style::default().fg(fg).bg(bg)),
    ])
}

fn render_statusbar(f: &mut Frame, area: Rect, app: &App) {
    let panel = if app.panel == Panel::FileList {
        "▶ FILE LIST"
    } else {
        "▶ DIFF  (Esc=back)"
    };
    let summary = app.summary();
    f.render_widget(
        Paragraph::new(format!(
            " {panel} │ visible:{} pending:{} │ {}",
            app.visible_len(),
            summary.pending,
            app.status
        ))
        .style(Style::default().bg(Color::Rgb(20, 20, 40)).fg(Color::White)),
        area,
    );
}

// ── popups ────────────────────────────────────────────────────────────────────

fn popup_help(f: &mut Frame, area: Rect) {
    let r = centered(62, 82, area);
    f.render_widget(Clear, r);
    let text = vec![
        Line::from(Span::styled(
            " KEYBOARD SHORTCUTS",
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled(
            " NAVIGATION",
            Style::default().fg(Color::Yellow),
        )),
        Line::from("  ↑/↓  k/j      Move selection in file list"),
        Line::from("  Tab           Switch: file list ↔ diff view"),
        Line::from("  Esc           Return to file list"),
        Line::from("  PgUp/PgDn     Scroll diff view (20 lines)"),
        Line::from("  Home / g      Jump to first diff line"),
        Line::from("  End  / G      Jump to last diff line"),
        Line::from(""),
        Line::from(Span::styled(" ACTIONS", Style::default().fg(Color::Yellow))),
        Line::from("  l  →          Queue: copy LEFT  → RIGHT"),
        Line::from("  r  ←          Queue: copy RIGHT → LEFT"),
        Line::from("  m             Auto-merge (text files only)"),
        Line::from("  s             Skip this file"),
        Line::from("  Enter         Apply queued action for current file"),
        Line::from("  a             Apply ALL queued actions"),
        Line::from(""),
        Line::from(Span::styled(" VIEW", Style::default().fg(Color::Yellow))),
        Line::from("  f             Cycle filter: Diffs / Conflicts / All"),
        Line::from("  g             Show git history popup"),
        Line::from("  q             Quit  (file list) / back (diff view)"),
        Line::from("  Ctrl-C        Quit immediately"),
        Line::from(""),
        Line::from(Span::styled(
            " STATUS SYMBOLS",
            Style::default().fg(Color::Yellow),
        )),
        Line::from("  ≡  Identical    ◀  Left-only    ▶  Right-only"),
        Line::from("  ≠  Modified     ⚡  Conflict"),
        Line::from("  →  Copy L→R     ←  Copy R→L     ⊕  Merged"),
        Line::from(""),
        Line::from(Span::styled(
            "  Esc / q / ?  to close this popup",
            Style::default().fg(Color::DarkGray),
        )),
    ];
    f.render_widget(
        Paragraph::new(text)
            .block(
                Block::default()
                    .title(" Help ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Double)
                    .border_style(Style::default().fg(Color::Cyan)),
            )
            .wrap(Wrap { trim: false }),
        r,
    );
}

fn popup_git(f: &mut Frame, area: Rect, app: &App) {
    let r = centered(72, 60, area);
    f.render_widget(Clear, r);

    let body = match app.sel() {
        Some(d) => d.git_summary.clone(),
        None => "No file selected".into(),
    };

    let lines: Vec<Line> = body
        .lines()
        .map(|l| {
            let col = if l.starts_with("[LEFT") {
                Color::Green
            } else if l.starts_with("[RIGHT") {
                Color::Yellow
            } else {
                Color::White
            };
            Line::from(Span::styled(l.to_string(), Style::default().fg(col)))
        })
        .collect();

    f.render_widget(
        Paragraph::new(lines)
            .block(
                Block::default()
                    .title(" Git History (Esc to close) ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Double)
                    .border_style(Style::default().fg(Color::Magenta)),
            )
            .wrap(Wrap { trim: false }),
        r,
    );
}

fn popup_confirm(f: &mut Frame, area: Rect, act: Act) {
    let r = centered(44, 22, area);
    f.render_widget(Clear, r);
    let msg = match act {
        Act::ApplyAll => {
            "Apply ALL queued actions?\n\nFiles on disk will be modified.\n\n  Enter = confirm    Esc = cancel"
        }
        Act::ApplyCurrent => {
            "Apply action for this file?\n\nFile on disk will be modified.\n\n  Enter = confirm    Esc = cancel"
        }
    };
    f.render_widget(
        Paragraph::new(msg)
            .block(
                Block::default()
                    .title(" Confirm ")
                    .borders(Borders::ALL)
                    .border_type(BorderType::Double)
                    .border_style(Style::default().fg(Color::Yellow)),
            )
            .alignment(Alignment::Center)
            .wrap(Wrap { trim: true }),
        r,
    );
}

// ── helpers ───────────────────────────────────────────────────────────────────

fn status_sym(s: &DiffStatus) -> (char, Color) {
    match s {
        DiffStatus::Identical => ('≡', Color::DarkGray),
        DiffStatus::OnlyLeft => ('◀', Color::Green),
        DiffStatus::OnlyRight => ('▶', Color::Yellow),
        DiffStatus::Modified => ('≠', Color::Cyan),
        DiffStatus::Conflict => ('⚡', Color::Red),
    }
}

fn fmt_size(s: Option<u64>) -> String {
    match s {
        None => "–".into(),
        Some(b) if b < 1024 => format!("{}B", b),
        Some(b) if b < 1 << 20 => format!("{:.1}KB", b as f64 / 1024.0),
        Some(b) => format!("{:.1}MB", b as f64 / (1 << 20) as f64),
    }
}

fn centered(px: u16, py: u16, r: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - py) / 2),
            Constraint::Percentage(py),
            Constraint::Percentage((100 - py) / 2),
        ])
        .split(r);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - px) / 2),
            Constraint::Percentage(px),
            Constraint::Percentage((100 - px) / 2),
        ])
        .split(vert[1])[1]
}
