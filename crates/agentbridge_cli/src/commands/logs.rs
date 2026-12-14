// Copyright AGNTCY Contributors (https://github.com/agntcy)
// Copyright A2A Contributors (https://github.com/a2aproject)
// SPDX-License-Identifier: Apache-2.0

//! `agentbridge logs`: follow the logs of running agents on this host.
//!
//! Agents are picked by `--name` (a name or DID, repeatable) and/or
//! `--label` (every one of them), or all local agents when neither is given.
//! Each line is printed with its agent's name in front, one color per agent.
//! A log is shown from its start, then followed; agents that start later and
//! match are picked up, and an agent that stops is marked as stopped. Only
//! listeners with a local lease are found: an agent announced with
//! `--dir-announce` writes none.
//!
//! Lines wider than the terminal are wrapped, so they don't run under the
//! next agent's prefix; a continuation repeats the line's box border and list
//! indent. `--wrap` sets the width, or turns wrapping off with 0.
//!
//! `--output jsonl` prints one JSON object per line instead, for scripts:
//! `{"agent","pid","line"}` for a log line (terminal escapes removed),
//! `{"agent","pid","note"}` for a note, and `{"agent","pid","stopped":true}`
//! when an agent stops.

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;
use std::fs::File;
use std::io::{IsTerminal, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use agentbridge::local_registry::{LocalAdapterRecord, LocalAdapterRegistry};
use unicode_width::UnicodeWidthChar;

/// Which agents to follow, and whether to keep following.
pub struct LogsOptions<'a> {
    pub names: &'a [String],
    pub labels: &'a [(String, String)],
    pub follow: bool,
    /// Columns to wrap lines at, prefix included (0: don't wrap). Unset, the
    /// terminal's width when printing to one, else no wrapping.
    pub wrap: Option<usize>,
    /// One JSON object per line instead of colored, prefixed text.
    pub jsonl: bool,
}

/// How lines are printed: as JSON objects, or as text behind a prefix
/// `width` wide, colored or not, wrapped at `cols` (0: not wrapped).
#[derive(Clone, Copy)]
struct View {
    jsonl: bool,
    color: bool,
    width: usize,
    cols: usize,
}

/// How often the logs are read, and the leases looked at again.
const POLL: Duration = Duration::from_millis(250);
const RESCAN: Duration = Duration::from_secs(1);

/// ANSI colors given to agents in the order they're first seen.
const COLORS: &[&str] = &["32", "36", "35", "33", "34", "31", "92", "96", "95", "93"];

pub fn run(opts: &LogsOptions<'_>) -> anyhow::Result<()> {
    quiet_broken_pipe(follow(opts))
}

/// A reader that went away (`logs | head`) ends it quietly.
fn quiet_broken_pipe(result: anyhow::Result<()>) -> anyhow::Result<()> {
    match result {
        Err(e)
            if e.downcast_ref::<std::io::Error>()
                .is_some_and(|e| e.kind() == std::io::ErrorKind::BrokenPipe) =>
        {
            Ok(())
        }
        other => other,
    }
}

fn follow(opts: &LogsOptions<'_>) -> anyhow::Result<()> {
    let terminal = std::io::stdout().is_terminal();
    // An empty NO_COLOR counts as unset (https://no-color.org).
    let color = terminal && std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    let mut pace = Pace {
        rescan: RESCAN,
        between: &mut || {
            std::thread::sleep(POLL);
            true
        },
    };
    follow_in(
        opts,
        &LocalAdapterRegistry::from_env(),
        &mut std::io::stdout().lock(),
        Screen { terminal, color },
        &mut pace,
    )
}

/// Where the output goes: a terminal or not, and whether color is wanted.
#[derive(Clone, Copy)]
struct Screen {
    terminal: bool,
    color: bool,
}

/// How often the leases are looked at again, and what happens between two
/// reads of the logs (a pause; `false` ends following).
struct Pace<'a> {
    rescan: Duration,
    between: &'a mut dyn FnMut() -> bool,
}

/// [`follow`] on `registry`'s leases, printing to `out`.
fn follow_in(
    opts: &LogsOptions<'_>,
    registry: &LocalAdapterRegistry,
    out: &mut impl Write,
    screen: Screen,
    pace: &mut Pace<'_>,
) -> anyhow::Result<()> {
    let log_dir = super::log::dir(registry.dir());
    let color = !opts.jsonl && screen.color;
    let cols = || {
        if opts.jsonl {
            0
        } else {
            columns(opts.wrap, screen.terminal)
        }
    };
    let mut followed: BTreeMap<(String, u32), Follower> = BTreeMap::new();
    let mut seen = 0usize;
    let mut waiting_said = false;
    let mut last_scan: Option<Instant> = None;

    loop {
        if last_scan.is_none_or(|t| t.elapsed() >= pace.rescan) {
            last_scan = Some(Instant::now());
            let live = select(
                registry
                    .list_live()
                    .map_err(|e| anyhow::anyhow!("local discovery failed: {e}"))?,
                opts.names,
                opts.labels,
            );
            // One width for the whole batch, so the bars line up.
            let w = live
                .iter()
                .map(|r| r.name.len())
                .max()
                .unwrap_or(0)
                .max(width_of(&followed));
            for record in &live {
                let key = (record.name.clone(), record.pid);
                if let Entry::Vacant(slot) = followed.entry(key) {
                    let follower = Follower::new(record, COLORS[seen % COLORS.len()], &log_dir);
                    seen += 1;
                    if let Some(note) = &follower.note {
                        let view = View {
                            jsonl: opts.jsonl,
                            color,
                            width: w,
                            cols: 0,
                        };
                        follower.note(out, view, note)?;
                    }
                    slot.insert(follower);
                }
            }
            // An agent whose lease went away stopped: show the rest of its
            // log, then say so.
            let gone: Vec<_> = followed
                .keys()
                .filter(|(name, pid)| !live.iter().any(|r| &r.name == name && r.pid == *pid))
                .cloned()
                .collect();
            for key in gone {
                if let Some(mut f) = followed.remove(&key) {
                    let view = View {
                        jsonl: opts.jsonl,
                        color,
                        width: w,
                        cols: cols(),
                    };
                    f.drain(out, view, true)?;
                    f.stopped(out, view)?;
                }
            }
            if followed.is_empty() && !waiting_said {
                if !opts.follow {
                    anyhow::bail!("{}", nothing_matches(opts));
                }
                eprintln!("[agentbridge] {}; waiting for one to start", nothing_matches(opts));
                waiting_said = true;
            }
        }

        // Read each round, so a resized terminal is followed.
        let view = View {
            jsonl: opts.jsonl,
            color,
            width: width_of(&followed),
            cols: cols(),
        };
        for f in followed.values_mut() {
            f.drain(out, view, !opts.follow)?;
        }
        out.flush()?;
        if !opts.follow || !(pace.between)() {
            return Ok(());
        }
    }
}

fn nothing_matches(opts: &LogsOptions<'_>) -> String {
    let mut what = Vec::new();
    if !opts.names.is_empty() {
        what.push(format!("named {}", opts.names.join(" or ")));
    }
    if !opts.labels.is_empty() {
        let labels: Vec<String> = opts.labels.iter().map(|(k, v)| format!("{k}={v}")).collect();
        what.push(format!("with the labels {}", labels.join(",")));
    }
    if what.is_empty() {
        "no agentbridge agent is running on this host".to_string()
    } else {
        format!("no running agent {}", what.join(" and "))
    }
}

/// The live leases to follow: every `--label`, and one of the `--name`s
/// (an agent name, its SLIM channel, or its DID) when any are given.
fn select(
    live: Vec<LocalAdapterRecord>,
    names: &[String],
    labels: &[(String, String)],
) -> Vec<LocalAdapterRecord> {
    live.into_iter()
        .filter(|r| agentbridge::labels::matches(&r.labels, labels))
        .filter(|r| {
            names.is_empty()
                || names.iter().any(|q| {
                    agentbridge::member_source::parse_peer_did(q).map_or_else(
                        || agentbridge::member_source::matches_local_alias(&r.name, q),
                        |did| did == r.did,
                    )
                })
        })
        .collect()
}

fn width_of(followed: &BTreeMap<(String, u32), Follower>) -> usize {
    followed.keys().map(|(name, _)| name.len()).max().unwrap_or(0)
}

/// The log a lease names, if it is a file directly in `log_dir`, where
/// `register` writes them. A lease is written by the agent's side, so its
/// path isn't taken on trust.
fn safe_log_path(log_dir: &Path, raw: &str) -> Option<PathBuf> {
    let path = Path::new(raw);
    if path.parent() != Some(log_dir) || path.extension().is_none_or(|e| e != "log") {
        return None;
    }
    let name = path.file_name()?;
    if name == "." || name == ".." {
        return None;
    }
    // Neither the log folder nor the lease folder holding it may be a
    // symlink.
    for dir in [Some(log_dir), log_dir.parent()].into_iter().flatten() {
        std::fs::symlink_metadata(dir).ok().filter(|m| m.is_dir())?;
    }
    Some(log_dir.join(name))
}

/// `path` opened for reading if it is a regular file in the log folder of
/// a lease folder of ours: the lease folder, the log folder and the file
/// are each opened without following a symlink, from the one before, and
/// the file must not be a FIFO or device, which could block or never end.
/// Checked on every open, since whoever can write next to the lease folder
/// can swap either folder for a symlink in between.
#[cfg(unix)]
fn open_regular(path: &Path) -> std::io::Result<File> {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;

    let invalid = |what: &str| std::io::Error::new(std::io::ErrorKind::InvalidInput, what.to_string());
    let log_dir = path.parent().ok_or_else(|| invalid("not a file in a folder"))?;
    let (Some(lease_dir), Some(logs), Some(name)) =
        (log_dir.parent(), log_dir.file_name(), path.file_name())
    else {
        return Err(invalid("not a file in a log folder"));
    };
    let c = |s: &std::ffi::OsStr| CString::new(s.as_bytes()).map_err(|_| invalid("bad name"));
    let (lease_dir, logs, name) = (c(lease_dir.as_os_str())?, c(logs)?, c(name)?);
    // `name` opened under `at` (or as a path), not following a symlink.
    let open = |at: Option<&File>, name: &CString, flags: libc::c_int| -> std::io::Result<File> {
        let flags = flags | libc::O_RDONLY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `name` is NUL-terminated and `at` an open directory; the
        // result is checked.
        let fd = unsafe {
            match at {
                Some(dir) => libc::openat(dir.as_raw_fd(), name.as_ptr(), flags),
                None => libc::open(name.as_ptr(), flags),
            }
        };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        // SAFETY: `fd` is a fresh descriptor nothing else owns.
        Ok(unsafe { File::from_raw_fd(fd) })
    };
    // SAFETY: geteuid has no preconditions and cannot fail.
    let me = unsafe { libc::geteuid() };
    let ours = |dir: File| -> std::io::Result<File> {
        if dir.metadata()?.uid() != me {
            return Err(invalid("the log folder belongs to another user"));
        }
        Ok(dir)
    };
    let lease_dir = ours(open(None, &lease_dir, libc::O_DIRECTORY)?)?;
    let log_dir = ours(open(Some(&lease_dir), &logs, libc::O_DIRECTORY)?)?;
    let file = open(Some(&log_dir), &name, libc::O_NONBLOCK)?;
    if !file.metadata()?.is_file() {
        return Err(invalid("not a regular file"));
    }
    Ok(file)
}

#[cfg(not(unix))]
fn open_regular(path: &Path) -> std::io::Result<File> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    File::open(path)
}

/// One agent's log and how far it has been read.
struct Follower {
    name: String,
    pid: u32,
    color: &'static str,
    path: Option<PathBuf>,
    /// Said once when the agent is picked up: why there is no log to read.
    note: Option<String>,
    offset: u64,
    /// The end of the log that isn't a whole line yet.
    partial: Vec<u8>,
    /// The log couldn't be read, and that was said.
    failing: bool,
}

impl Follower {
    fn new(record: &LocalAdapterRecord, color: &'static str, log_dir: &Path) -> Self {
        let path = safe_log_path(log_dir, &record.log);
        let note = if record.log.is_empty() {
            Some(
                "(no log: it was started by an agentbridge that doesn't write one, or not on Unix)"
                    .to_string(),
            )
        } else if path.is_none() {
            Some(format!(
                "(not reading the log at {}: it isn't a file in {})",
                record.log,
                log_dir.display()
            ))
        } else {
            None
        };
        Self {
            name: record.name.clone(),
            pid: record.pid,
            color,
            path,
            note,
            offset: 0,
            partial: Vec::new(),
            failing: false,
        }
    }

    fn prefix(&self, color: bool, width: usize) -> String {
        prefix(&self.name, self.color, color, width)
    }

    /// Print a note about this agent rather than a line of its log.
    fn note(&self, out: &mut impl Write, view: View, note: &str) -> std::io::Result<()> {
        if view.jsonl {
            let note = serde_json::json!({"agent": self.name, "pid": self.pid, "note": note});
            writeln!(out, "{note}")
        } else {
            writeln!(out, "{} {note}", self.prefix(view.color, view.width))
        }
    }

    /// Say that this agent stopped.
    fn stopped(&self, out: &mut impl Write, view: View) -> std::io::Result<()> {
        if view.jsonl {
            let stopped = serde_json::json!({"agent": self.name, "pid": self.pid, "stopped": true});
            writeln!(out, "{stopped}")
        } else {
            writeln!(out, "{} stopped", self.prefix(view.color, view.width))
        }
    }

    /// Append what was written to the log since the last read to `partial`.
    /// A log that got shorter was started over, and is read from its start.
    fn read_new(&mut self, path: &Path) -> std::io::Result<()> {
        let mut file = open_regular(path)?;
        let len = file.metadata()?.len();
        if len < self.offset {
            self.offset = 0;
            self.partial.clear();
        }
        file.seek(SeekFrom::Start(self.offset))?;
        // No further than the length seen, for a log that keeps growing.
        let mut new = Vec::new();
        file.take(len - self.offset).read_to_end(&mut new)?;
        self.offset += new.len() as u64;
        self.partial.extend_from_slice(&new);
        Ok(())
    }

    /// Print the whole lines written since the last read, as `view` says;
    /// with `last`, also what's left after the final newline. A log that
    /// can't be read is said once, and the other agents' logs are followed on.
    fn drain(&mut self, out: &mut impl Write, view: View, last: bool) -> std::io::Result<()> {
        if let Some(path) = self.path.clone() {
            match self.read_new(&path) {
                Ok(()) => self.failing = false,
                Err(e) if !self.failing => {
                    let note = format!("(cannot read the log {}: {e})", path.display());
                    self.note(out, view, &note)?;
                    self.failing = true;
                }
                Err(_) => {}
            }
        }
        let prefix = self.prefix(view.color, view.width);
        // The prefix is the name, a space, the bar and a space.
        let room = view.cols.saturating_sub(view.width + 3);
        for line in take_lines(&mut self.partial, last) {
            let line = String::from_utf8_lossy(&line);
            if view.jsonl {
                let line =
                    serde_json::json!({"agent": self.name, "pid": self.pid, "line": plain(&line)});
                writeln!(out, "{line}")?;
                continue;
            }
            for piece in wrap_line(&line, room) {
                writeln!(out, "{prefix} {piece}")?;
            }
        }
        Ok(())
    }
}

/// `name` padded to `width`, colored and followed by a bar.
fn prefix(name: &str, code: &str, color: bool, width: usize) -> String {
    if color {
        format!("\x1b[{code}m{name:<width$} │\x1b[0m")
    } else {
        format!("{name:<width$} │")
    }
}

/// The whole lines at the front of `buf`, leaving a trailing partial line
/// there unless `all`.
fn take_lines(buf: &mut Vec<u8>, all: bool) -> Vec<Vec<u8>> {
    let mut lines = Vec::new();
    let mut start = 0;
    while let Some(at) = buf[start..].iter().position(|&b| b == b'\n') {
        let mut end = start + at;
        if end > start && buf[end - 1] == b'\r' {
            end -= 1;
        }
        lines.push(buf[start..end].to_vec());
        start += at + 1;
    }
    buf.drain(..start);
    if all && !buf.is_empty() {
        lines.push(std::mem::take(buf));
    }
    lines
}

/// Narrowest text column wrapping is done for; narrower than this, lines are
/// printed whole.
const MIN_WRAP: usize = 20;

/// Columns to wrap at, prefix included; 0 for none. `--wrap` decides, else
/// the terminal's width when printing to one.
fn columns(wrap: Option<usize>, terminal: bool) -> usize {
    wrap.unwrap_or_else(|| {
        if terminal {
            terminal_columns().unwrap_or(0)
        } else {
            0
        }
    })
}

#[cfg(unix)]
fn terminal_columns() -> Option<usize> {
    let mut ws = libc::winsize {
        ws_row: 0,
        ws_col: 0,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    // SAFETY: TIOCGWINSZ only fills in the winsize it is given.
    let ok = unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) } == 0;
    (ok && ws.ws_col > 0).then_some(usize::from(ws.ws_col))
}

#[cfg(not(unix))]
fn terminal_columns() -> Option<usize> {
    None
}

/// A piece of a log line: a terminal escape sequence, which takes no room,
/// or one character.
enum Token<'a> {
    Escape(&'a str),
    Char(char),
}

/// The tokens of `s` with their byte offsets, read as they're asked for.
struct Tokens<'a> {
    s: &'a str,
    i: usize,
}

fn tokens(s: &str) -> Tokens<'_> {
    Tokens { s, i: 0 }
}

impl<'a> Iterator for Tokens<'a> {
    type Item = (usize, Token<'a>);

    fn next(&mut self) -> Option<Self::Item> {
        let (s, i) = (self.s, self.i);
        let bytes = s.as_bytes();
        if i >= s.len() {
            return None;
        }
        if bytes[i] == 0x1b {
            let end = escape_end(s, i);
            self.i = end;
            Some((i, Token::Escape(&s[i..end])))
        } else {
            let c = s[i..].chars().next().unwrap_or_default();
            self.i = i + c.len_utf8();
            Some((i, Token::Char(c)))
        }
    }
}

/// Where the escape sequence starting at `s[i]` (an ESC) ends: CSI up to
/// its final byte, OSC up to BEL or ST, DCS/SOS/PM/APC up to ST, an nF
/// sequence such as `ESC ( B` up to its final byte, else ESC and one
/// character. One that isn't terminated runs to the end of `s`.
fn escape_end(s: &str, i: usize) -> usize {
    let bytes = s.as_bytes();
    let n = bytes.len();
    // The end of a string terminated by ST (`ESC \`), or with `bel` by BEL.
    let until_st = |mut end: usize, bel: bool| {
        while end < n {
            if bel && bytes[end] == 0x07 {
                return end + 1;
            }
            if bytes[end] == 0x1b && bytes.get(end + 1) == Some(&b'\\') {
                return end + 2;
            }
            end += 1;
        }
        n
    };
    let end = i + 1;
    match bytes.get(end).copied() {
        Some(b'[') => {
            // CSI: parameters, then a final byte in 0x40..=0x7e.
            let mut end = end + 1;
            while end < n && !(0x40..=0x7e).contains(&bytes[end]) {
                end += 1;
            }
            (end + 1).min(n)
        }
        Some(b']') => until_st(end + 1, true),
        Some(b'P' | b'X' | b'^' | b'_') => until_st(end + 1, false),
        Some(0x20..=0x2f) => {
            // nF: intermediates in 0x20..=0x2f, then a final byte.
            let mut end = end;
            while end < n && (0x20..=0x2f).contains(&bytes[end]) {
                end += 1;
            }
            if end < n && (0x30..=0x7e).contains(&bytes[end]) {
                end += 1;
            }
            end
        }
        _ => s[end..].chars().next().map_or(end, |c| end + c.len_utf8()),
    }
}

/// The columns `c` takes after a character that took `prev`. A variation
/// selector 16 widens the narrow character before it to an emoji.
fn char_width(c: char, prev: usize) -> usize {
    if c == '\u{fe0f}' && prev == 1 {
        return 1;
    }
    c.width().unwrap_or(0)
}

/// The columns `s` takes in a terminal.
fn display_width(s: &str) -> usize {
    let mut total = 0;
    let mut prev = 0;
    for (_, t) in tokens(s) {
        if let Token::Char(c) = t {
            prev = char_width(c, prev);
            total += prev;
        }
    }
    total
}

/// `s` without its terminal escapes, and without a trailing `\r`.
fn plain(s: &str) -> String {
    let s: String = tokens(s)
        .filter_map(|(_, t)| match t {
            Token::Char(c) => Some(c),
            Token::Escape(_) => None,
        })
        .collect();
    s.strip_suffix('\r').map(str::to_string).unwrap_or(s)
}

/// Whether `s` shows nothing: escapes, spaces and zero-width characters
/// only.
fn blank(s: &str) -> bool {
    tokens(s).all(|(_, t)| match t {
        Token::Escape(_) => true,
        Token::Char(c) => c == ' ' || c.width().unwrap_or(0) == 0,
    })
}

/// Applies `seq` to the colors and styles in effect.
fn track_style(style: &mut String, seq: &str) {
    if seq == "\x1b[0m" || seq == "\x1b[m" {
        style.clear();
    } else if seq.starts_with("\x1b[") && seq.ends_with('m') {
        style.push_str(seq);
    }
}

/// Where a line is cut: it ends at `end`, the rest starts at `next`, and
/// `style` is in effect there.
struct Cut {
    end: usize,
    next: usize,
    style: String,
}

/// Where `s` has to be cut to fit in `room` columns, `style` being in effect
/// at its start; `None` if it fits. Cuts at the last space when there is one
/// past the first third, else mid-word. A character and the variation
/// selector after it stay together.
fn cut(s: &str, room: usize, style: &str) -> Option<Cut> {
    let mut style = style.to_string();
    let mut cols = 0;
    let mut space: Option<(usize, String)> = None;
    let mut tokens = tokens(s).peekable();
    while let Some((i, t)) = tokens.next() {
        let c = match t {
            Token::Escape(seq) => {
                track_style(&mut style, seq);
                continue;
            }
            Token::Char(c) => c,
        };
        let mut w = char_width(c, 0);
        if let Some((_, Token::Char('\u{fe0f}'))) = tokens.peek() {
            w += char_width('\u{fe0f}', w);
            tokens.next();
        }
        if cols + w > room && i > 0 {
            if let Some((at, style)) = space {
                let next = at + s[at..].len() - s[at..].trim_start_matches(' ').len();
                return Some(Cut {
                    end: at,
                    next,
                    style,
                });
            }
            return Some(Cut {
                end: i,
                next: i,
                style,
            });
        }
        if c == ' ' && cols >= room / 3 {
            space = Some((i, style.clone()));
        }
        cols += w;
    }
    None
}

/// What a wrapped line's continuations start with: its box border and
/// indent, plus two spaces under a list marker so the text lines up. None
/// when that would take more than half the room.
fn continuation_lead(line: &str, room: usize) -> String {
    let mut lead: String = line
        .chars()
        .take_while(|c| *c == ' ' || *c == '\u{2502}')
        .collect();
    if ["- ", "* ", "\u{2022} "]
        .iter()
        .any(|m| line[lead.len()..].starts_with(m))
    {
        lead.push_str("  ");
    }
    if display_width(&lead) > room / 2 {
        lead.clear();
    }
    lead
}

/// `line` cut into pieces of at most `room` columns. A color or style in
/// effect at a cut is reset at the end of the piece and set again on the
/// next. A room under `MIN_WRAP` leaves the line whole.
fn wrap_line(line: &str, room: usize) -> Vec<String> {
    if room < MIN_WRAP || display_width(line) <= room {
        return vec![line.to_string()];
    }
    let lead = continuation_lead(line, room);
    let lead_width = display_width(&lead);
    let mut pieces = Vec::new();
    let mut rest = line;
    let mut style = String::new();
    loop {
        let (start, fits) = if pieces.is_empty() {
            ("", room)
        } else {
            (lead.as_str(), room - lead_width)
        };
        match cut(rest, fits, &style) {
            None => {
                pieces.push(format!("{start}{style}{rest}"));
                return pieces;
            }
            Some(c) => {
                let reset = if c.style.is_empty() { "" } else { "\x1b[0m" };
                pieces.push(format!("{start}{style}{}{reset}", &rest[..c.end]));
                rest = &rest[c.next..];
                style = c.style;
                // Only trailing spaces or escapes were left: no line for them.
                if blank(rest) {
                    return pieces;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use agentbridge_a2a::A2ABinding;

    fn record(name: &str, did: &str, pid: u32, labels: &[(&str, &str)]) -> LocalAdapterRecord {
        let pairs: Vec<(String, String)> = labels
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect();
        LocalAdapterRecord {
            name: name.to_string(),
            did: did.to_string(),
            slim_endpoint: String::new(),
            slim_name: String::new(),
            a2a_url: "http://127.0.0.1:1".to_string(),
            a2a_binding: A2ABinding::Jsonrpc,
            pid,
            labels: agentbridge::labels::collect(&pairs).unwrap(),
            log: String::new(),
        }
    }

    fn names(records: &[LocalAdapterRecord]) -> Vec<&str> {
        records.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn agents_are_picked_by_name_did_or_labels() {
        let live = || {
            vec![
                record("codex", "did:key:zA", 1, &[("swarm", "s1")]),
                record("copilot", "did:key:zB", 2, &[("swarm", "s1")]),
                record("goose", "did:key:zC", 3, &[("swarm", "s2")]),
            ]
        };
        assert_eq!(names(&select(live(), &[], &[])), ["codex", "copilot", "goose"]);
        assert_eq!(names(&select(live(), &["codex".into()], &[])), ["codex"]);
        assert_eq!(names(&select(live(), &["did:key:zB".into()], &[])), ["copilot"]);
        assert_eq!(
            names(&select(live(), &["codex".into(), "goose".into()], &[])),
            ["codex", "goose"]
        );
        let s1 = [("swarm".to_string(), "s1".to_string())];
        assert_eq!(names(&select(live(), &[], &s1)), ["codex", "copilot"]);
        // Names and labels together: both have to hold.
        assert_eq!(names(&select(live(), &["goose".into()], &s1)), Vec::<&str>::new());
    }

    #[test]
    fn only_whole_lines_are_printed_until_the_end() {
        let mut buf = b"one\ntwo\r\nsev".to_vec();
        assert_eq!(take_lines(&mut buf, false), [b"one".to_vec(), b"two".to_vec()]);
        assert_eq!(buf, b"sev");
        buf.extend_from_slice(b"en\nei");
        assert_eq!(take_lines(&mut buf, false), [b"seven".to_vec()]);
        assert_eq!(take_lines(&mut buf, true), [b"ei".to_vec()]);
        assert!(buf.is_empty());
    }

    #[test]
    fn the_prefix_is_padded_and_colored_only_for_a_terminal() {
        assert_eq!(prefix("codex", "32", false, 7), "codex   │");
        assert_eq!(prefix("codex", "32", true, 5), "\x1b[32mcodex │\x1b[0m");
    }

    #[test]
    fn a_log_is_printed_as_it_grows() {
        let (_root, dir) = temp_log_dir();
        let path = dir.join("codex-1.log");
        std::fs::write(&path, b"[agentbridge] ready\npart").unwrap();
        let mut rec = record("codex", "did:key:zA", 1, &[]);
        rec.log = path.display().to_string();
        let mut f = Follower::new(&rec, "32", &dir);
        let mut out = Vec::new();
        f.drain(&mut out, TEXT, false).unwrap();
        assert_eq!(String::from_utf8_lossy(&out), "codex │ [agentbridge] ready\n");

        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"ial line\nlast")
            .unwrap();
        out.clear();
        f.drain(&mut out, TEXT, true).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&out),
            "codex │ partial line\ncodex │ last\n"
        );
    }

    #[test]
    fn nothing_matching_is_said_in_words() {
        let none = LogsOptions {
            names: &[],
            labels: &[],
            follow: false,
            wrap: None,
            jsonl: false,
        };
        assert_eq!(nothing_matches(&none), "no agentbridge agent is running on this host");
        let labels = [("swarm".to_string(), "s1".to_string())];
        let some = LogsOptions {
            names: &["codex".to_string()],
            labels: &labels,
            follow: false,
            wrap: None,
            jsonl: false,
        };
        assert_eq!(
            nothing_matches(&some),
            "no running agent named codex and with the labels swarm=s1"
        );
    }

    #[test]
    fn width_skips_escapes_and_counts_wide_characters() {
        assert_eq!(display_width("\x1b[32mab\x1b[0m"), 2);
        assert_eq!(display_width("日本"), 4);
        assert_eq!(display_width("\u{26a0}\u{fe0f} x"), 4);
    }

    #[test]
    fn wrapping_is_off_when_piped_unless_asked() {
        assert_eq!(columns(Some(120), false), 120);
        assert_eq!(columns(None, false), 0);
        assert_eq!(columns(Some(0), true), 0);
    }

    #[test]
    fn short_lines_and_narrow_rooms_are_left_whole() {
        assert_eq!(wrap_line("short", 40), ["short"]);
        let long = "x".repeat(100);
        assert_eq!(wrap_line(&long, 0), std::slice::from_ref(&long));
        assert_eq!(wrap_line(&long, MIN_WRAP - 1), [long]);
    }

    #[test]
    fn lines_wrap_between_words() {
        assert_eq!(
            wrap_line("one two three four five six seven", 20),
            ["one two three four", "five six seven"]
        );
    }

    #[test]
    fn a_word_longer_than_the_room_is_cut() {
        let word = "a".repeat(45);
        let pieces = wrap_line(&word, 20);
        assert_eq!(pieces, ["a".repeat(20), "a".repeat(20), "a".repeat(5)]);
    }

    #[test]
    fn continuations_keep_the_box_border_and_list_indent() {
        let line = "\u{2502}  - Range: committed 443d2237943c9a968adab21737887e14cc353741...797c625c05f0849";
        let pieces = wrap_line(line, 30);
        assert!(pieces.len() > 2, "{pieces:?}");
        assert!(pieces[0].starts_with("\u{2502}  - Range"));
        for p in &pieces {
            assert!(display_width(p) <= 30, "{p:?} is wider than 30");
        }
        for p in &pieces[1..] {
            assert!(
                p.starts_with("\u{2502}    ") && !p.starts_with("\u{2502}     "),
                "{p:?}"
            );
        }
        let squash = |s: &str| {
            s.chars()
                .filter(|c| !c.is_whitespace() && *c != '\u{2502}')
                .collect::<String>()
        };
        assert_eq!(squash(&pieces.concat()), squash(line));
    }

    #[test]
    fn a_color_carries_over_to_the_continuations() {
        let line = format!("\x1b[33m{}\x1b[0m", "warn ".repeat(10).trim_end());
        let pieces = wrap_line(&line, 20);
        assert!(pieces.len() > 1, "{pieces:?}");
        for (i, p) in pieces.iter().enumerate() {
            assert!(p.starts_with("\x1b[33m"), "{p:?}");
            assert!(display_width(p) <= 20, "{p:?}");
            if i + 1 < pieces.len() {
                assert!(p.ends_with("\x1b[0m"), "{p:?} leaves its color on");
            }
        }
    }

    /// Plain text, a 5-column prefix, no wrapping.
    const TEXT: View = View {
        jsonl: false,
        color: false,
        width: 5,
        cols: 0,
    };

    /// A log folder in a lease folder of ours, as `register` makes it: on
    /// Linux a bare temp dir's parent is the root-owned /tmp.
    fn temp_log_dir() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("logs");
        std::fs::create_dir(&dir).unwrap();
        (root, dir)
    }

    /// A follower of `codex`'s log at `path` in `dir`.
    fn follower(dir: &Path, path: &Path) -> Follower {
        let mut rec = record("codex", "did:key:zA", 1, &[]);
        rec.log = path.display().to_string();
        Follower::new(&rec, "32", dir)
    }

    fn drained(f: &mut Follower, last: bool) -> String {
        let mut out = Vec::new();
        f.drain(&mut out, TEXT, last).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn only_a_log_file_in_the_log_dir_is_read() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("logs");
        std::fs::create_dir(&dir).unwrap();
        let ok = dir.join("codex-1.log");
        assert_eq!(safe_log_path(&dir, &ok.display().to_string()), Some(ok));
        for raw in [
            String::new(),
            "/etc/passwd".to_string(),
            root.path().join("codex-1.log").display().to_string(),
            dir.join("codex-1.txt").display().to_string(),
            dir.join("sub/codex-1.log").display().to_string(),
            format!("{}/../codex-1.log", dir.display()),
            "codex-1.log".to_string(),
        ] {
            assert_eq!(safe_log_path(&dir, &raw), None, "{raw}");
        }

        // Nor when the log dir is a symlink.
        #[cfg(unix)]
        {
            let link = root.path().join("link");
            std::os::unix::fs::symlink(&dir, &link).unwrap();
            let raw = link.join("codex-1.log").display().to_string();
            assert_eq!(safe_log_path(&link, &raw), None);
        }
    }

    #[test]
    fn a_log_path_outside_the_log_dir_is_not_read() {
        let (_root, dir) = temp_log_dir();
        let secret = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(secret.path(), b"secret\n").unwrap();
        let mut f = follower(&dir, secret.path());
        assert!(f.path.is_none());
        assert!(f.note.as_deref().unwrap().starts_with("(not reading the log at"));
        assert_eq!(drained(&mut f, true), "");
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_and_fifos_are_not_read() {
        let (_root, dir) = temp_log_dir();
        let target = dir.join("target");
        std::fs::write(&target, b"secret\n").unwrap();
        let link = dir.join("codex-1.log");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let mut f = follower(&dir, &link);
        let out = drained(&mut f, false);
        assert!(out.starts_with("codex │ (cannot read the log"), "{out}");
        assert!(!out.contains("secret"), "{out}");

        let fifo = dir.join("codex-2.log");
        let c = std::ffi::CString::new(fifo.display().to_string()).unwrap();
        // SAFETY: `c` is a valid NUL-terminated path.
        assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
        let mut f = follower(&dir, &fifo);
        let out = drained(&mut f, false);
        assert!(out.contains("not a regular file"), "{out}");
    }

    #[test]
    fn a_missing_log_is_said_once_and_the_rest_still_printed() {
        let (_root, dir) = temp_log_dir();
        let path = dir.join("codex-1.log");
        std::fs::write(&path, b"done\npart").unwrap();
        let mut f = follower(&dir, &path);
        assert_eq!(drained(&mut f, false), "codex │ done\n");

        std::fs::remove_file(&path).unwrap();
        assert!(drained(&mut f, false).starts_with("codex │ (cannot read the log"));
        assert_eq!(drained(&mut f, false), "", "said once");
        // The agent stopped: the line it left unfinished still shows.
        assert!(drained(&mut f, true).ends_with("codex │ part\n"));
    }

    #[test]
    fn a_log_that_got_shorter_is_read_from_its_start() {
        let (_root, dir) = temp_log_dir();
        let path = dir.join("codex-1.log");
        std::fs::write(&path, b"a long first run\n").unwrap();
        let mut f = follower(&dir, &path);
        assert_eq!(drained(&mut f, false), "codex │ a long first run\n");
        std::fs::write(&path, b"again\n").unwrap();
        assert_eq!(drained(&mut f, false), "codex │ again\n");
    }

    #[test]
    fn trailing_spaces_at_the_cut_make_no_empty_line() {
        let line = format!("\u{2502}  hello world{}", " ".repeat(30));
        let pieces = wrap_line(&line, 20);
        assert_eq!(pieces.len(), 1, "{pieces:?}");
        assert_eq!(pieces[0].trim_end(), "\u{2502}  hello world");
        let styled = format!("\x1b[33m{}   \x1b[0m", "word ".repeat(5).trim_end());
        let pieces = wrap_line(&styled, 20);
        assert_eq!(pieces.len(), 2, "{pieces:?}");
        assert!(!blank(&pieces[1]), "{pieces:?}");
    }

    #[test]
    fn spaces_after_a_cut_word_or_an_escape_make_no_empty_line() {
        let long = format!("\u{2502}  {}{}", "a".repeat(17), " ".repeat(5));
        assert_eq!(wrap_line(&long, 20).len(), 1, "{:?}", wrap_line(&long, 20));
        let escaped = format!("\u{2502}  hello world{}\x1b[0m   ", " ".repeat(6));
        assert_eq!(wrap_line(&escaped, 20).len(), 1, "{:?}", wrap_line(&escaped, 20));
    }

    #[cfg(unix)]
    #[test]
    fn a_lease_folder_swapped_for_a_symlink_later_is_not_read() {
        let root = tempfile::tempdir().unwrap();
        let leases = root.path().join("agentbridge-local");
        let dir = leases.join("logs");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("codex-1.log");
        std::fs::write(&path, b"mine\n").unwrap();
        let mut f = follower(&dir, &path);
        assert!(f.read_new(&path).is_ok());

        let home = root.path().join("home");
        std::fs::create_dir_all(home.join("logs")).unwrap();
        std::fs::write(home.join("logs/codex-1.log"), b"secret\n").unwrap();
        std::fs::rename(&leases, root.path().join("old")).unwrap();
        std::os::unix::fs::symlink(&home, &leases).unwrap();
        assert!(f.read_new(&path).is_err());
        assert!(!String::from_utf8_lossy(&f.partial).contains("secret"));
        assert_eq!(safe_log_path(&dir, &path.display().to_string()), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_log_folder_swapped_for_a_symlink_later_is_not_read() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("logs");
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("codex-1.log");
        std::fs::write(&path, b"mine\n").unwrap();
        let mut f = follower(&dir, &path);
        assert!(f.read_new(&path).is_ok());

        let elsewhere = root.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("codex-1.log"), b"secret\n").unwrap();
        std::fs::rename(&dir, root.path().join("old")).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &dir).unwrap();
        assert!(f.read_new(&path).is_err());
        assert!(!String::from_utf8_lossy(&f.partial).contains("secret"));
    }

    #[test]
    fn an_emoji_keeps_its_variation_selector() {
        let line = format!("{}\u{26a0}\u{fe0f}x", "a".repeat(19));
        let pieces = wrap_line(&line, 20);
        assert_eq!(pieces, ["a".repeat(19), "\u{26a0}\u{fe0f}x".to_string()]);
    }

    #[test]
    fn many_lines_are_split_in_one_pass() {
        let mut buf = "line\n".repeat(100_000).into_bytes();
        buf.extend_from_slice(b"tail");
        let lines = take_lines(&mut buf, false);
        assert_eq!(lines.len(), 100_000);
        assert_eq!(buf, b"tail");
    }

    #[test]
    fn jsonl_prints_one_object_per_line_without_escapes() {
        let (_root, dir) = temp_log_dir();
        let path = dir.join("codex-1.log");
        std::fs::write(&path, "\x1b[32mok\x1b[0m done\r\nsecond \"line\"\n").unwrap();
        let mut f = follower(&dir, &path);
        let mut out = Vec::new();
        let view = View {
            jsonl: true,
            color: false,
            width: 5,
            cols: 0,
        };
        f.drain(&mut out, view, true).unwrap();
        let lines: Vec<serde_json::Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(
            lines,
            vec![
                serde_json::json!({"agent": "codex", "pid": 1, "line": "ok done"}),
                serde_json::json!({"agent": "codex", "pid": 1, "line": "second \"line\""}),
            ]
        );
    }

    const JSONL: View = View {
        jsonl: true,
        color: false,
        width: 5,
        cols: 0,
    };

    #[test]
    fn plain_removes_osc_dcs_and_charset_escapes_whole() {
        let link = "\x1b]8;;https://example.com\x1b\\docs\x1b]8;;\x1b\\";
        assert_eq!(plain(link), "docs");
        assert_eq!(plain("\x1b]0;codex\x07ready"), "ready");
        assert_eq!(plain("\x1b(Bhello\x1b[0m"), "hello");
        assert_eq!(plain("a\x1bPq#0\x1b\\b"), "ab");
        assert_eq!(display_width("\x1b]8;;https://example.com\x1b\\docs"), 4);
    }

    #[test]
    fn jsonl_notes_and_stops_are_objects_too() {
        let (_root, dir) = temp_log_dir();
        let path = dir.join("codex-1.log");
        let mut f = follower(&dir, &path);
        let mut out = Vec::new();
        f.drain(&mut out, JSONL, true).unwrap();
        f.stopped(&mut out, JSONL).unwrap();
        let lines: Vec<serde_json::Value> = String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["agent"], "codex");
        assert!(lines[0]["note"].as_str().unwrap().starts_with("(cannot read the log"));
        assert_eq!(lines[1], serde_json::json!({"agent": "codex", "pid": 1, "stopped": true}));
    }

    /// Options for `logs` with `names`, following or not.
    fn opts<'a>(names: &'a [String], follow: bool, jsonl: bool) -> LogsOptions<'a> {
        LogsOptions {
            names,
            labels: &[],
            follow,
            wrap: None,
            jsonl,
        }
    }

    /// A lease folder with a log folder in it, and `name`'s lease there
    /// naming its log, which holds `text`. The PID is this test's, so the
    /// lease counts as live.
    fn leased(
        registry: &LocalAdapterRegistry,
        name: &str,
        text: Option<&[u8]>,
    ) -> (agentbridge::local_registry::LocalAdapterLease, PathBuf) {
        let dir = super::super::log::dir(registry.dir());
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}-{}.log", std::process::id()));
        let mut rec = record(name, "did:key:zA", std::process::id(), &[]);
        if let Some(text) = text {
            std::fs::write(&path, text).unwrap();
            rec.log = path.display().to_string();
        }
        (registry.publish(&rec).unwrap(), path)
    }

    const PIPED: Screen = Screen {
        terminal: false,
        color: false,
    };

    /// Read the logs once, without pausing.
    fn once(opts: &LogsOptions<'_>, registry: &LocalAdapterRegistry) -> anyhow::Result<String> {
        let mut out = Vec::new();
        let mut pace = Pace {
            rescan: Duration::ZERO,
            between: &mut || false,
        };
        follow_in(opts, registry, &mut out, PIPED, &mut pace)?;
        Ok(String::from_utf8(out).unwrap())
    }

    #[test]
    fn every_matching_log_is_printed_once_without_follow() {
        let root = tempfile::tempdir().unwrap();
        let registry = LocalAdapterRegistry::with_dir(root.path().join("agentbridge-local"));
        let _codex = leased(&registry, "codex", Some(b"ready\nlast"));
        let _goose = leased(&registry, "goose", None);
        let out = once(&opts(&[], false, false), &registry).unwrap();
        // Notes come as agents are found, in the lease folder's order.
        let (notes, lines): (Vec<&str>, Vec<&str>) =
            out.lines().partition(|l| l.starts_with("goose"));
        assert_eq!(
            notes,
            ["goose \u{2502} (no log: it was started by an agentbridge that doesn't write one, \
              or not on Unix)"]
        );
        assert_eq!(lines, ["codex \u{2502} ready", "codex \u{2502} last"]);
        let only = ["codex".to_string()];
        assert_eq!(
            once(&opts(&only, false, false), &registry).unwrap(),
            "codex \u{2502} ready\ncodex \u{2502} last\n"
        );
    }

    #[test]
    fn nothing_running_without_follow_is_an_error() {
        let root = tempfile::tempdir().unwrap();
        let registry = LocalAdapterRegistry::with_dir(root.path().join("agentbridge-local"));
        let codex = ["codex".to_string()];
        let err = once(&opts(&codex, false, false), &registry).unwrap_err();
        assert_eq!(err.to_string(), "no running agent named codex");
    }

    #[test]
    fn a_stopped_agent_is_read_to_its_end_then_marked() {
        let root = tempfile::tempdir().unwrap();
        let registry = LocalAdapterRegistry::with_dir(root.path().join("agentbridge-local"));
        let (lease, path) = leased(&registry, "codex", Some(b"one\n"));
        let mut lease = Some(lease);
        let mut rounds = 0;
        let mut between = || {
            rounds += 1;
            if rounds == 1 {
                // Written while it was followed, then it stops.
                std::fs::OpenOptions::new()
                    .append(true)
                    .open(&path)
                    .unwrap()
                    .write_all(b"two\nunfinished")
                    .unwrap();
                lease.take();
            }
            rounds < 2
        };
        let mut pace = Pace {
            rescan: Duration::ZERO,
            between: &mut between,
        };
        let mut out = Vec::new();
        follow_in(&opts(&[], true, false), &registry, &mut out, PIPED, &mut pace).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "codex \u{2502} one\ncodex \u{2502} two\ncodex \u{2502} unfinished\ncodex \u{2502} stopped\n"
        );
    }

    #[test]
    fn jsonl_is_printed_when_following_too() {
        let root = tempfile::tempdir().unwrap();
        let registry = LocalAdapterRegistry::with_dir(root.path().join("agentbridge-local"));
        let _codex = leased(&registry, "codex", Some(b"\x1b[32mready\x1b[0m\n"));
        let out = once(&opts(&[], false, true), &registry).unwrap();
        let pid = std::process::id();
        assert_eq!(
            out,
            format!("{{\"agent\":\"codex\",\"line\":\"ready\",\"pid\":{pid}}}\n")
        );
    }

    #[test]
    fn a_closed_reader_ends_quietly() {
        let broken = std::io::Error::from(std::io::ErrorKind::BrokenPipe);
        assert!(quiet_broken_pipe(Err(broken.into())).is_ok());
        let other = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert!(quiet_broken_pipe(Err(other.into())).is_err());
    }
}
