use anyhow::{bail, Context, Result};
use chrono::{Datelike, NaiveDate, Timelike};
use fdate::{add_digit, is_string_iso_date, parse_to_arguments_replace};
use std::collections::HashMap;
use std::io::{IsTerminal, Read};
use tuikit::prelude::*;

const BLOCK_LEN_DEFAULT: u32 = 15;
const DAY_START_DEFAULT: u32 = 8 * 60;
const DAY_END_DEFAULT: u32 = 18 * 60;
const MINUTES_PER_DAY: u32 = 24 * 60;
const COLORS_DEFAULT: &str = "#6af,#d84,#6d6,#d6d,#6dd,#dd6";

/// ▶ before the selected row's time
const SELECTED_MARKER_COLOR: Color = Color::Rgb(0x5f, 0x87, 0xff);
/// ▶ in the │ column for the current time (wins over @start / @stop)
const NOW_MARKER_COLOR: Color = Color::Rgb(0xff, 0x40, 0x40);
/// ▶ in the │ column for @start entries
const START_MARKER_COLOR: Color = Color::Rgb(0x40, 0xd0, 0x40);
/// ▶ in the │ column for @stop entries
const STOP_MARKER_COLOR: Color = Color::Rgb(0xc0, 0xc0, 0xc0);

pub fn print_help() {
    println!("fdate-singleday - show one day interactive in console...");
    println!("Reads line based calendar entries (from stdin) like ");
    println!("                           2026-01-01 10:30..11:30 Go for a run");
    println!("                           2026-01-01 10:30-11:30 Go for a run");
    println!("                           10:30-11:30 Go for a run");
    println!("                           10:30 Go for a run (and assume --block-len duration)");
    println!("Entries without a date belong to the default date (or the date passed to --query).");
    println!("Words starting with @ are tags. @start / @stop entries are shown as markers, not blocks.");
    println!("Keyboard input:");
    println!("\t left/right: move one day back/forward");
    println!("\t up/down: move one block up/down");
    println!("\t home/end: move to start/end");
    println!("\t .: goto today");
    println!("\t >: goto tomorrow");
    println!("\t <: goto yesterday");
    println!("\t ,: goto to default date (default default is today)");
    println!(
        "\t m/t/w/h/f/s/u - go to next monday/tuesday/wednesday/thursday/friday/saturday/sunday"
    );
    println!(
        "\t M/T/W/H/F/S/U - go to last monday/tuesday/wednesday/thursday/friday/saturday/sunday"
    );
    println!("\t digits - enter time & date ('HH:MM YYYY-mm-dd'). No ':' or '-' necessary.");
    println!("\t tab - jump to the next field (hour/minute/year/month/day)");
    println!("\t backspace - go back one character in entered time & date");
    println!("\t Enter - leave, print chosen date & timeslot ('YYYY-mm-dd HH:MM'), exit code 0");
    println!("\t Escape - leave, exit code 1");
    println!();
    println!("CLI options");
    println!("\t -h | --help - print this help");
    println!("\t YYYY-mm-dd - default / start date");
    println!("\t --block-len=<minutes> - assume this default block length, defaults to {BLOCK_LEN_DEFAULT}min.");
    println!("\t --start=<hour:minute> - days start here (default: 08:00 or min of time, rounded down on hour)");
    println!("\t --end=<hour:minute> - days end here (default: 18:00 or max of time, rounded up on hour)");
    println!("\t --colors=<...> - list of #rgb colors, comma separated. Blocks pick one by (hashing) their first @tag, untagged blocks stay uncolored.");
    println!("\t\t @tag=#rgb entries (same list) fix the color for a tag.");
    println!("\t\t --colors= for no color whatsoever.");
    println!("\t --title=<whatever> - show this as title (before chosen date)");
    println!("\t --query=<external command> - Whenever the date is changed, call this command with the date as argument. Use '{{}}' as placeholder for the date. The results are parsed like the initial input");
    println!("\t --output-filename=<filename> - write chosen date & time to this file as well as outputing it on stdout");
}

/* layout considerations
*  one line per time block.
*  empty time filled with a grey dot.
*  lines look like '09:00 │  Deep work: paper draft @focus  09:00–10:30 (90m)'
*  current time is noted down with a ▶ in red if on today
*  special tag @start is not shown as block, but noted with a green ▶
*  and the start time is shown in grey below the hour it's in.
*  same for @stop, just not green.
*  currently selected time slot is marked with another ▶ (blue?) but before time (drop
*  the space before | then)
*  Title is like '2026-01-23 Mon WN 4' showing calendar week like fdate does
*  blocks where color is not enough to seperate need some kind of fancy
*  underline seperation. Could have sworn I saw a block post on that recently.o
*  * summary at the bottom, 4 blocks · 3h11 booked · 6h49/9h free in view
*
*  Implemented column layout (fixed, so things stay aligned):
*   col 0   selection ▶ (blue)
*   col 1-5 HH:MM
*   col 7   │, or a marker ▶ (now > @start > @stop, see *_MARKER_COLOR)
*   col 9.. one ┃ lane per overlapping block in this row, then the text of blocks starting in this row
*/

// ---------------------------------------------------------------------------
// entries & parsing

#[derive(Debug, Clone, PartialEq)]
struct Entry {
    date: NaiveDate,
    /// minutes since midnight
    start: u32,
    /// minutes since midnight, exclusive, may be 24:00
    end: u32,
    /// '11:00..' / '11:00-' - end is resolved per day (next entry or end of view)
    open_end: bool,
    text: String,
    tags: Vec<String>,
}

impl Entry {
    fn has_tag(&self, tag: &str) -> bool {
        self.tags.iter().any(|t| t == tag)
    }

    fn is_marker(&self) -> bool {
        self.has_tag("@start") || self.has_tag("@stop")
    }
}

fn parse_hm(s: &str) -> Option<u32> {
    let (h, m) = s.split_once(':')?;
    if h.is_empty()
        || h.len() > 2
        || m.len() != 2
        || !h.chars().all(|c| c.is_ascii_digit())
        || !m.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    if m >= 60 || h > 24 || (h == 24 && m != 0) {
        return None;
    }
    Some(h * 60 + m)
}

fn fmt_hm(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

fn fmt_duration(minutes: u32) -> String {
    if minutes < 60 {
        format!("{}m", minutes)
    } else if minutes % 60 == 0 {
        format!("{}h", minutes / 60)
    } else {
        format!("{}h{:02}", minutes / 60, minutes % 60)
    }
}

/// '10:30..11:30', '10:30-11:30', '10:30–11:30', '10:30' (=> block_len long)
/// or open ended '10:30..' / '10:30-'.
/// Returns (start, end, open_end). For open ended ranges, end is a block_len placeholder.
fn parse_time_range(s: &str, block_len: u32) -> Option<(u32, u32, bool)> {
    let (start, end) = match ["..", "–", "-"].iter().find_map(|sep| s.split_once(sep)) {
        Some((a, b)) => (a, Some(b)),
        None => (s, None),
    };
    let start = parse_hm(start)?;
    match end {
        Some(end) if !end.is_empty() => {
            let end = parse_hm(end)?;
            (end > start).then_some((start, end, false))
        }
        _ if start >= MINUTES_PER_DAY => None,
        open => Some((
            start,
            (start + block_len).min(MINUTES_PER_DAY),
            open.is_some(),
        )),
    }
}

fn parse_line(line: &str, default_date: NaiveDate, block_len: u32) -> Option<Entry> {
    let mut rest = line.trim();
    let mut date = default_date;
    let first = rest.split_whitespace().next()?;
    if is_string_iso_date(first) {
        date = NaiveDate::parse_from_str(first, "%Y-%m-%d").ok()?;
        rest = rest[first.len()..].trim_start();
    }
    let time_token = rest.split_whitespace().next()?;
    let (start, end, open_end) = parse_time_range(time_token, block_len)?;
    let text = rest[time_token.len()..].trim().to_string();
    let tags = text
        .split_whitespace()
        .filter(|w| w.len() > 1 && w.starts_with('@'))
        .map(|w| w.to_string())
        .collect();
    Some(Entry {
        date,
        start,
        end,
        open_end,
        text,
        tags,
    })
}

/// Returns the parsed entries and the number of lines that could not be parsed.
/// Empty lines and lines starting with '#' are ignored.
fn parse_entries(input: &str, default_date: NaiveDate, block_len: u32) -> (Vec<Entry>, usize) {
    let mut entries = Vec::new();
    let mut unparsed = 0;
    for line in input.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        match parse_line(trimmed, default_date, block_len) {
            Some(entry) => entries.push(entry),
            None => unparsed += 1,
        }
    }
    (entries, unparsed)
}

// ---------------------------------------------------------------------------
// colors

#[derive(Debug, Default)]
struct Colors {
    palette: Vec<Color>,
    by_tag: HashMap<String, Color>,
}

fn parse_color(s: &str) -> Result<Color> {
    let hex = s
        .trim()
        .strip_prefix('#')
        .with_context(|| format!("Color '{}' does not start with #", s))?;
    let nibble = |c: char| {
        c.to_digit(16)
            .map(|d| d as u8)
            .with_context(|| format!("Invalid hex digit in color '{}'", s))
    };
    let chars: Vec<char> = hex.chars().collect();
    match chars.len() {
        3 => Ok(Color::Rgb(
            nibble(chars[0])? * 17,
            nibble(chars[1])? * 17,
            nibble(chars[2])? * 17,
        )),
        6 => Ok(Color::Rgb(
            nibble(chars[0])? * 16 + nibble(chars[1])?,
            nibble(chars[2])? * 16 + nibble(chars[3])?,
            nibble(chars[4])? * 16 + nibble(chars[5])?,
        )),
        _ => bail!("Color '{}' must be #rgb or #rrggbb", s),
    }
}

/// '#rgb,#rgb' and/or '@tag=#rgb,@other=#rgb'. Empty => no colors at all.
fn parse_colors(spec: &str) -> Result<Colors> {
    let mut colors = Colors::default();
    for part in spec.split(',').map(str::trim).filter(|x| !x.is_empty()) {
        if let Some((tag, color)) = part.split_once('=') {
            let tag = format!("@{}", tag.trim().trim_start_matches('@'));
            colors.by_tag.insert(tag, parse_color(color)?);
        } else {
            colors.palette.push(parse_color(part)?);
        }
    }
    Ok(colors)
}

/// FNV-1a - stable across runs and rust versions, unlike std's DefaultHasher
fn stable_hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ byte as u64).wrapping_mul(0x100000001b3)
    })
}

impl Colors {
    /// Explicit @tag=#rgb mapping first, otherwise the first tag picks a
    /// palette color by hash. Untagged entries get no color.
    fn color_for(&self, entry: &Entry) -> Option<Color> {
        entry
            .tags
            .iter()
            .find_map(|t| self.by_tag.get(t).copied())
            .or_else(|| {
                let tag = entry.tags.first()?;
                if self.palette.is_empty() {
                    None
                } else {
                    let index = stable_hash(tag) % self.palette.len() as u64;
                    Some(self.palette[index as usize])
                }
            })
    }
}

// ---------------------------------------------------------------------------
// one day's layout

#[derive(Debug, Clone, Copy, PartialEq)]
struct View {
    start: u32,
    end: u32,
    block_len: u32,
}

impl View {
    fn n_rows(&self) -> usize {
        ((self.end - self.start + self.block_len - 1) / self.block_len) as usize
    }

    fn row_start(&self, row: usize) -> u32 {
        self.start + row as u32 * self.block_len
    }

    fn row_end(&self, row: usize) -> u32 {
        (self.row_start(row) + self.block_len).min(self.end)
    }

    fn row_of(&self, minute: u32) -> usize {
        ((minute.clamp(self.start, self.end - 1) - self.start) / self.block_len) as usize
    }

    fn len(&self) -> u32 {
        self.end - self.start
    }
}

#[derive(Debug)]
struct Block {
    entry: Entry,
    lane: usize,
    color: Option<Color>,
}

impl Block {
    fn overlaps(&self, from: u32, to: u32) -> bool {
        self.entry.start < to && self.entry.end > from
    }
}

#[derive(Debug)]
struct Day {
    view: View,
    blocks: Vec<Block>,
    markers: Vec<Entry>,
}

impl Day {
    #[cfg(test)]
    fn new(
        date: NaiveDate,
        sources: &[&[Entry]],
        block_len: u32,
        start: Option<u32>,
        end: Option<u32>,
        colors: &Colors,
    ) -> Day {
        Day::new_including(date, sources, block_len, start, end, colors, None)
    }

    /// `include`: a time the default view (no --start / --end) must show,
    /// i.e. the selected / typed in one.
    fn new_including(
        date: NaiveDate,
        sources: &[&[Entry]],
        block_len: u32,
        start: Option<u32>,
        end: Option<u32>,
        colors: &Colors,
        include: Option<u32>,
    ) -> Day {
        let mut entries: Vec<Entry> = sources
            .iter()
            .flat_map(|s| s.iter())
            .filter(|e| e.date == date)
            .cloned()
            .collect();
        entries.sort_by_key(|e| (e.start, e.end));
        let (markers, entries): (Vec<_>, Vec<_>) = entries.into_iter().partition(Entry::is_marker);

        let view_start = start.unwrap_or_else(|| {
            entries
                .iter()
                .map(|e| e.start)
                .chain(markers.iter().map(|e| e.start))
                .chain(include)
                .min()
                .map(|m| (m / 60) * 60)
                .unwrap_or(DAY_START_DEFAULT)
                .min(DAY_START_DEFAULT)
        });
        let mut view_end = end.unwrap_or_else(|| {
            entries
                .iter()
                .map(|e| if e.open_end { e.start + 1 } else { e.end })
                .chain(markers.iter().map(|e| e.start + 1))
                .chain(include.map(|m| m + 1))
                .max()
                .map(|m| ((m + 59) / 60 * 60).min(MINUTES_PER_DAY))
                .unwrap_or(DAY_END_DEFAULT)
                .max(DAY_END_DEFAULT)
        });
        if view_end <= view_start {
            // only happens with --start but no --end (or the other way round)
            view_end = (view_start + 60).min(MINUTES_PER_DAY);
        }

        // open ended entries run until the next entry (or marker) starts, or to the end of the view
        let starts: Vec<u32> = entries
            .iter()
            .chain(markers.iter())
            .map(|e| e.start)
            .collect();
        let mut entries = entries;
        for entry in entries.iter_mut().filter(|e| e.open_end) {
            let next = starts.iter().copied().filter(|&s| s > entry.start).min();
            entry.end = next.unwrap_or(view_end.max(entry.start + 1));
        }
        entries.sort_by_key(|e| (e.start, e.end));

        // greedy lane assignment so overlapping blocks are shown side by side
        let mut lane_ends: Vec<u32> = Vec::new();
        let blocks = entries
            .into_iter()
            .map(|entry| {
                let lane = match lane_ends.iter().position(|&end| end <= entry.start) {
                    Some(lane) => lane,
                    None => {
                        lane_ends.push(0);
                        lane_ends.len() - 1
                    }
                };
                lane_ends[lane] = entry.end;
                let color = colors.color_for(&entry);
                Block { entry, lane, color }
            })
            .collect();

        Day {
            view: View {
                start: view_start,
                end: view_end,
                block_len,
            },
            blocks,
            markers,
        }
    }

    fn blocks_in_row(&self, row: usize) -> impl Iterator<Item = &Block> {
        let (from, to) = (self.view.row_start(row), self.view.row_end(row));
        self.blocks.iter().filter(move |b| b.overlaps(from, to))
    }

    /// The row a block's text goes into: the one containing its start (or the first visible one).
    fn first_row(&self, block: &Block) -> Option<usize> {
        if block.overlaps(self.view.start, self.view.end) {
            Some(self.view.row_of(block.entry.start))
        } else {
            None
        }
    }

    /// True if a block ends in this row and the next row continues with
    /// another block in the same lane that has the same color - color alone
    /// can't separate them, so we underline.
    fn needs_separator(&self, row: usize) -> bool {
        if row + 1 >= self.view.n_rows() {
            return false;
        }
        let (next_from, next_to) = (self.view.row_start(row + 1), self.view.row_end(row + 1));
        self.blocks_in_row(row)
            .filter(|a| !a.overlaps(next_from, next_to))
            .any(|a| {
                self.blocks.iter().any(|b| {
                    b.lane == a.lane
                        && b.color == a.color
                        && b.entry.start >= a.entry.end
                        && b.overlaps(next_from, next_to)
                })
            })
    }

    /// Where a @start/@stop marker's time goes: the first row without an hour
    /// label at or below its own row. None if outside the view, or no such row
    /// (e.g. --block-len=60).
    fn marker_row(&self, marker: &Entry) -> Option<usize> {
        if marker.start < self.view.start || marker.start >= self.view.end {
            return None;
        }
        let row = self.view.row_of(marker.start);
        [row, row + 1]
            .into_iter()
            .find(|&r| r < self.view.n_rows() && self.view.row_start(r) % 60 != 0)
    }

    /// Booked minutes within the view (overlaps counted once).
    fn booked(&self) -> u32 {
        let mut booked = 0;
        let mut covered_until = self.view.start;
        for b in &self.blocks {
            let start = b.entry.start.max(covered_until);
            let end = b.entry.end.min(self.view.end);
            if end > start {
                booked += end - start;
                covered_until = end;
            }
        }
        booked
    }
}

// ---------------------------------------------------------------------------
// external query

#[derive(Default)]
struct QueryState {
    date: Option<NaiveDate>,
    entries: Vec<Entry>,
    unparsed: usize,
    error: Option<String>,
}

impl QueryState {
    fn refresh(&mut self, query_cmd: &Option<String>, date: NaiveDate, block_len: u32) {
        let Some(query_cmd) = query_cmd else { return };
        if self.date == Some(date) {
            return;
        }
        self.date = Some(date);
        match run_query(date, query_cmd) {
            Ok(output) => {
                let (entries, unparsed) = parse_entries(&output, date, block_len);
                self.entries = entries;
                self.unparsed = unparsed;
                self.error = None;
            }
            Err(e) => {
                self.entries.clear();
                self.unparsed = 0;
                self.error = Some(format!("{:#}", e));
            }
        }
    }
}

fn run_query(date: NaiveDate, query_cmd: &str) -> Result<String> {
    let args = parse_to_arguments_replace(
        query_cmd,
        Some(&format!("{}", date.format("%Y-%m-%d"))),
        true,
    );
    let output = std::process::Command::new(&args[0])
        .args(&args[1..])
        .output()
        .with_context(|| format!("query '{}' failed to run", args[0]))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        bail!(
            "query failed ({}): {}",
            output.status,
            stderr.lines().next().unwrap_or("")
        );
    }
    String::from_utf8(output.stdout).context("query output is not utf8")
}

// ---------------------------------------------------------------------------
// drawing

fn attr_fg(fg: Color) -> Attr {
    Attr {
        fg,
        ..Attr::default()
    }
}

fn clip(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

struct Screen<'a> {
    term: &'a Term<()>,
    width: usize,
}

impl Screen<'_> {
    /// print, clipped to the terminal width; returns the column after the text
    fn print(&self, row: usize, col: usize, text: &str, attr: Attr) -> Result<usize> {
        if col >= self.width {
            return Ok(col);
        }
        let text = clip(text, self.width - col);
        self.term.print_with_attr(row, col, &text, attr)?;
        Ok(col + text.chars().count())
    }
}

/// Black or white, whichever reads better on `bg`.
/// Terminals draw underlines in the text color, so this also colors the block separator.
fn text_color_on(bg: Color) -> Color {
    match bg {
        Color::Default => Color::Default,
        Color::Rgb(r, g, b) => {
            let luminance = 0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32;
            if luminance >= 128.0 {
                Color::BLACK
            } else {
                Color::WHITE
            }
        }
        _ => Color::BLACK,
    }
}

/// The content area of one row as cells, so block colors can fill up to the
/// right edge and text keeps the background of whatever it is written on.
struct Cells(Vec<(char, Attr)>);

impl Cells {
    /// fg None => readable default for the cell's background
    fn write(&mut self, col: usize, text: &str, fg: Option<Color>) -> usize {
        let mut col = col;
        for c in text.chars() {
            if let Some(cell) = self.0.get_mut(col) {
                cell.0 = c;
                cell.1.fg = fg.unwrap_or(text_color_on(cell.1.bg));
            }
            col += 1;
        }
        col
    }

    /// background for cells from..to (clipped), text color to match
    fn set_bg(&mut self, from: usize, to: usize, bg: Option<Color>) {
        let bg = bg.unwrap_or(Color::Default);
        for cell in self.0.iter_mut().take(to).skip(from) {
            cell.1.bg = bg;
            cell.1.fg = text_color_on(bg);
        }
    }

    fn print(&self, screen: &Screen, row: usize, col: usize) -> Result<()> {
        let mut start = 0;
        while start < self.0.len() {
            let attr = self.0[start].1;
            let run: String = self.0[start..]
                .iter()
                .take_while(|(_, a)| *a == attr)
                .map(|(c, _)| *c)
                .collect();
            let len = run.chars().count();
            screen.print(row, col + start, &run, attr)?;
            start += len;
        }
        Ok(())
    }
}

fn draw_row(
    screen: &Screen,
    day: &Day,
    row: usize,
    screen_row: usize,
    selected: Option<u32>,
    now_minute: Option<u32>,
    lane_char: char,
) -> Result<()> {
    let grey = attr_fg(Color::LIGHT_BLACK);
    let (from, to) = (day.view.row_start(row), day.view.row_end(row));
    let in_row = |m: u32| m >= from && m < to;

    // @start/@stop markers: ▶ plus their time in the time column (see Day::marker_row),
    // or - if there is no free row for them - inline in the content as before
    let markers: Vec<&Entry> = day
        .markers
        .iter()
        .filter(|m| day.marker_row(m).map_or(in_row(m.start), |r| r == row))
        .collect();

    if let Some(selected) = selected {
        let attr = Attr {
            fg: SELECTED_MARKER_COLOR,
            effect: Effect::BOLD,
            ..Attr::default()
        };
        screen.print(screen_row, 0, "▶", attr)?;
        screen.print(screen_row, 1, &fmt_hm(selected), attr)?;
    } else if from % 60 == 0 {
        screen.print(screen_row, 1, &fmt_hm(from), Attr::default())?;
    } else if let Some(m) = markers.first() {
        screen.print(screen_row, 1, &fmt_hm(m.start), grey)?;
    }

    // markers replace the │ - the current time wins over @start, which wins over @stop
    let marker_color = if now_minute.map_or(false, in_row) {
        Some(NOW_MARKER_COLOR)
    } else if markers.iter().any(|m| m.has_tag("@start")) {
        Some(START_MARKER_COLOR)
    } else if !markers.is_empty() {
        Some(STOP_MARKER_COLOR)
    } else {
        None
    };
    match marker_color {
        Some(color) => screen.print(screen_row, 7, "▶", attr_fg(color))?,
        None => screen.print(screen_row, 7, &lane_char.to_string(), grey)?,
    };

    let content_col = 9;
    let mut cells = Cells(vec![
        (' ', Attr::default());
        screen.width.saturating_sub(content_col)
    ]);

    // Each block paints its color from its lane to the right edge, later
    // started blocks over earlier ones (=> overlaps show up indented).
    // Then every block gets its own color back on its ┃ (and below, its text),
    // so a block reusing a lane left of a still running one stays readable.
    let mut covering: Vec<&Block> = day.blocks_in_row(row).collect();
    covering.sort_by_key(|b| (b.entry.start, b.lane));
    for b in &covering {
        cells.set_bg(b.lane, usize::MAX, b.color);
    }
    for b in &covering {
        cells.set_bg(b.lane, b.lane + 1, b.color);
        cells.write(b.lane, "┃", None);
    }
    if covering.is_empty() {
        cells.write(0, "·", Some(Color::LIGHT_BLACK));
    }

    // text starts right after the lanes used in this row, not the day's widest overlap
    let lanes_in_row = covering.iter().map(|b| b.lane + 1).max().unwrap_or(0);
    let mut col = lanes_in_row.max(1) + 1;
    for b in day.blocks.iter().filter(|b| day.first_row(b) == Some(row)) {
        let e = &b.entry;
        let time = if e.open_end {
            format!("{}– (open, {}m)", fmt_hm(e.start), e.end - e.start)
        } else {
            format!("{}–{} ({}m)", fmt_hm(e.start), fmt_hm(e.end), e.end - e.start)
        };
        let text_len = if e.text.is_empty() {
            0
        } else {
            e.text.chars().count() + 2
        };
        cells.set_bg(col, col + text_len + time.chars().count(), b.color);
        if !e.text.is_empty() {
            col = cells.write(col, &e.text, None) + 2;
        }
        col = cells.write(col, &time, Some(Color::LIGHT_BLACK)) + 2;
    }
    for m in markers.iter().filter(|m| day.marker_row(m).is_none()) {
        let text = format!("{} {}", fmt_hm(m.start), m.text);
        col = cells.write(col, &text, Some(Color::LIGHT_BLACK)) + 2;
    }

    if day.needs_separator(row) {
        for cell in cells.0.iter_mut().skip(lanes_in_row) {
            cell.1.effect |= Effect::UNDERLINE;
        }
    }
    cells.print(screen, screen_row, content_col)
}

#[allow(clippy::too_many_arguments)]
fn draw(
    term: &Term<()>,
    title: &str,
    date: NaiveDate,
    day: &Day,
    selected: u32,
    scroll: &mut usize,
    cursor_column: usize,
    warnings: &[String],
    debug_line: Option<String>,
) -> Result<()> {
    term.clear()?;
    let (width, height) = term.term_size()?;
    let screen = Screen { term, width };

    let now = chrono::Local::now().naive_local();
    let now_minute = (now.date() == date).then(|| now.hour() * 60 + now.minute());

    let str_date = format!(
        "{}{} {}",
        title,
        fmt_hm(selected),
        date.format("%Y-%m-%d %a WN %V")
    );
    screen.print(
        0,
        1,
        &str_date,
        Attr {
            effect: Effect::BOLD,
            ..Attr::default()
        },
    )?;

    let n_rows = day.view.n_rows();
    let sel_row = day.view.row_of(selected);
    let footer = 1 + debug_line.is_some() as usize;
    let visible = height.saturating_sub(1 + footer).max(1).min(n_rows);
    if sel_row < *scroll {
        *scroll = sel_row;
    } else if sel_row >= *scroll + visible {
        *scroll = sel_row + 1 - visible;
    }
    *scroll = (*scroll).min(n_rows - visible);

    for (ii, row) in (*scroll..*scroll + visible).enumerate() {
        // '⋮' signals there is more above / below
        let lane_char = if (ii == 0 && *scroll > 0) || (ii + 1 == visible && row + 1 < n_rows) {
            '⋮'
        } else {
            '│'
        };
        let row_selected = (row == sel_row).then_some(selected);
        draw_row(&screen, day, row, 1 + ii, row_selected, now_minute, lane_char)?;
    }

    let summary_row = 1 + visible;
    let booked = day.booked();
    let n_blocks = day.blocks.len();
    let summary = format!(
        "{} block{} · {} booked · {}/{} free in view",
        n_blocks,
        if n_blocks == 1 { "" } else { "s" },
        fmt_duration(booked),
        fmt_duration(day.view.len() - booked),
        fmt_duration(day.view.len()),
    );
    let mut col = screen.print(summary_row, 1, &summary, attr_fg(Color::LIGHT_BLACK))?;
    for warning in warnings {
        col = screen.print(summary_row, col, " · ", attr_fg(Color::LIGHT_BLACK))?;
        col = screen.print(summary_row, col, warning, attr_fg(Color::RED))?;
    }
    if let Some(debug_line) = debug_line {
        screen.print(summary_row + 1, 1, &debug_line, Attr::default())?;
    }

    term.set_cursor(0, 1 + title.chars().count() + cursor_column)?;
    term.present()?;
    Ok(())
}

// ---------------------------------------------------------------------------

fn step_to_weekday(date: NaiveDate, weekday: chrono::Weekday, forward: bool) -> NaiveDate {
    let step = chrono::Duration::days(if forward { 1 } else { -1 });
    let mut date = date + step;
    while date.weekday() != weekday {
        date += step;
    }
    date
}

fn weekday_for_key(c: char) -> Option<(chrono::Weekday, bool)> {
    use chrono::Weekday::*;
    let weekday = match c.to_ascii_lowercase() {
        'm' => Mon,
        't' => Tue,
        'w' => Wed,
        'h' => Thu,
        'f' => Fri,
        's' => Sat,
        'u' => Sun,
        _ => return None,
    };
    Some((weekday, c.is_ascii_lowercase()))
}

fn parse_time_arg(arg: &str, prefix: &str) -> Result<u32> {
    let value = arg.strip_prefix(prefix).unwrap();
    match parse_hm(value) {
        Some(m) if m < MINUTES_PER_DAY || prefix == "--end=" => Ok(m),
        _ => bail!("Failed to parse time '{}' (expected HH:MM)", value),
    }
}

// The editable part of the title line is 'HH:MM YYYY-mm-dd'; the cursor
// column runs across both.
const DATE_OFFSET: usize = 6;
const SEPARATOR_COLUMNS: [usize; 4] = [2, 5, DATE_OFFSET + 4, DATE_OFFSET + 7];

/// Type a digit into 'HH:MM' at col (0, 1, 3, 4). Returns false (and changes
/// nothing) if that can't become a valid time.
fn time_digit(minute: &mut u32, col: usize, digit: u32) -> bool {
    let (h, m) = (*minute / 60, *minute % 60);
    let (h, m) = match col {
        0 if digit <= 2 => {
            let h = digit * 10 + h % 10;
            // 2 into 15:00 => 20:00, not 25:00
            (if h > 23 { digit * 10 } else { h }, m)
        }
        1 if (h / 10) * 10 + digit <= 23 => ((h / 10) * 10 + digit, m),
        3 if digit <= 5 => (h, digit * 10 + m % 10),
        4 => (h, (m / 10) * 10 + digit),
        _ => return false,
    };
    *minute = h * 60 + m;
    true
}

/// A digit typed at the cursor - into the time or the date.
fn enter_digit(cursor: &mut usize, digit: u32, minute: &mut u32, date: &mut NaiveDate) {
    if *cursor < DATE_OFFSET {
        if time_digit(minute, *cursor, digit) {
            *cursor = match *cursor {
                0 => 1,
                1 => 3,
                3 => 4,
                _ => DATE_OFFSET,
            };
        }
    } else {
        let before = *cursor - DATE_OFFSET;
        let mut date_col = before;
        add_digit(&mut date_col, digit as u8, date);
        // add_digit wraps from the last day digit to the year => back to the hour
        *cursor = if date_col < before {
            0
        } else {
            DATE_OFFSET + date_col
        };
    }
}

fn next_field(cursor: usize) -> usize {
    [3, DATE_OFFSET, DATE_OFFSET + 5, DATE_OFFSET + 8]
        .into_iter()
        .find(|&start| start > cursor)
        .unwrap_or(0)
}

fn cursor_back(cursor: usize) -> usize {
    let cursor = cursor.saturating_sub(1);
    if SEPARATOR_COLUMNS.contains(&cursor) {
        cursor - 1
    } else {
        cursor
    }
}

enum Outcome {
    Chosen(NaiveDate, u32),
    Cancelled,
}

fn main() -> Result<()> {
    let mut title = "".to_string();
    let mut block_len = BLOCK_LEN_DEFAULT;
    let mut day_start = None;
    let mut day_end = None;
    let mut colors = parse_colors(COLORS_DEFAULT)?;
    let mut query = None;
    let mut output_filename = None;
    let mut debug = false;
    let mut start_date: NaiveDate = chrono::Local::now().naive_local().date();
    for arg in std::env::args().skip(1) {
        if arg == "--help" || arg == "-h" {
            print_help();
            std::process::exit(0);
        } else if arg.starts_with("--title=") {
            title = arg.strip_prefix("--title=").unwrap().to_string();
            title.push_str(": ");
        } else if arg.starts_with("--block-len=") {
            block_len = arg
                .strip_prefix("--block-len=")
                .unwrap()
                .parse::<u32>()
                .ok()
                .filter(|&x| x > 0 && x <= MINUTES_PER_DAY)
                .with_context(|| format!("Failed to parse block length '{}'", arg))?;
        } else if arg.starts_with("--start=") {
            day_start = Some(parse_time_arg(&arg, "--start=")?);
        } else if arg.starts_with("--end=") {
            day_end = Some(parse_time_arg(&arg, "--end=")?);
        } else if arg.starts_with("--colors=") {
            colors = parse_colors(arg.strip_prefix("--colors=").unwrap())?;
        } else if arg.starts_with("--query=") {
            query = Some(arg.strip_prefix("--query=").unwrap().to_string());
        } else if arg.starts_with("--output-filename=") {
            output_filename = Some(arg.strip_prefix("--output-filename=").unwrap().to_string());
        } else if arg == "--debug" {
            debug = true;
        } else if is_string_iso_date(&arg) {
            start_date = NaiveDate::parse_from_str(&arg, "%Y-%m-%d")
                .with_context(|| format!("Failed to parsed date '{}'", arg))?;
        } else {
            println!("Unknown argument '{}'", arg);
            std::process::exit(1);
        }
    }
    if let (Some(s), Some(e)) = (day_start, day_end) {
        if e <= s {
            bail!("--end must be after --start");
        }
    }

    let (stdin_entries, stdin_unparsed) = if std::io::stdin().is_terminal() {
        (Vec::new(), 0)
    } else {
        let mut input = String::new();
        std::io::stdin()
            .read_to_string(&mut input)
            .context("Failed to read stdin")?;
        parse_entries(&input, start_date, block_len)
    };

    let mut query_state = QueryState::default();
    let build_day = |date: NaiveDate, query_state: &QueryState, include: Option<u32>| {
        Day::new_including(
            date,
            &[&stdin_entries, &query_state.entries],
            block_len,
            day_start,
            day_end,
            &colors,
            include,
        )
    };

    query_state.refresh(&query, start_date, block_len);
    let initial_view = build_day(start_date, &query_state, None).view;
    let initial_rows = initial_view.n_rows();
    // tuikit caps this to the terminal height; we scroll if necessary
    let term: Term<()> =
        Term::with_height(TermHeight::Fixed(initial_rows + 2 + debug as usize)).unwrap();

    let now = chrono::Local::now().naive_local();
    let mut date = start_date;
    // the selected time - exact when typed in, a row start after up/down
    let mut selected: u32 = if start_date == now.date() {
        now.hour() * 60 + now.minute()
    } else {
        initial_view.start
    };
    let mut cursor_column: usize = 0;
    let mut scroll: usize = 0;
    let mut last_event = None;

    let outcome = loop {
        query_state.refresh(&query, date, block_len);
        let day = build_day(date, &query_state, Some(selected));
        let n_rows = day.view.n_rows();
        // only does something with --start / --end
        selected = selected.clamp(day.view.start, day.view.end - 1);
        let sel_row = day.view.row_of(selected);

        let mut warnings = Vec::new();
        let unparsed = stdin_unparsed + query_state.unparsed;
        if unparsed > 0 {
            warnings.push(format!("{} line(s) not understood", unparsed));
        }
        if let Some(error) = &query_state.error {
            warnings.push(error.clone());
        }
        let debug_line = if debug {
            Some(format!("Last event: {:?}", last_event))
        } else {
            None
        };
        draw(
            &term,
            &title,
            date,
            &day,
            selected,
            &mut scroll,
            cursor_column,
            &warnings,
            debug_line,
        )?;

        let Ok(ev) = term.poll_event() else {
            break Outcome::Cancelled;
        };
        match ev {
            Event::Key(Key::Enter) => break Outcome::Chosen(date, selected),
            Event::Key(Key::ESC) | Event::Key(Key::Char('q')) | Event::Key(Key::Ctrl('c')) => {
                break Outcome::Cancelled
            }
            Event::Key(Key::Up) => selected = day.view.row_start(sel_row.saturating_sub(1)),
            Event::Key(Key::Down) => selected = day.view.row_start((sel_row + 1).min(n_rows - 1)),
            Event::Key(Key::Home) => selected = day.view.row_start(0),
            Event::Key(Key::End) => selected = day.view.row_start(n_rows - 1),
            Event::Key(Key::Left) => date -= chrono::Duration::days(1),
            Event::Key(Key::Right) => date += chrono::Duration::days(1),
            Event::Key(Key::Backspace) => cursor_column = cursor_back(cursor_column),
            Event::Key(Key::Tab) => cursor_column = next_field(cursor_column),
            Event::Key(Key::Char('.')) => date = chrono::Local::now().naive_local().date(),
            Event::Key(Key::Char(',')) => date = start_date,
            Event::Key(Key::Char('<')) => {
                date = chrono::Local::now().naive_local().date() - chrono::Duration::days(1)
            }
            Event::Key(Key::Char('>')) => {
                date = chrono::Local::now().naive_local().date() + chrono::Duration::days(1)
            }
            Event::Key(Key::Char(c)) if c.is_ascii_digit() => {
                enter_digit(&mut cursor_column, c as u32 - '0' as u32, &mut selected, &mut date);
            }
            Event::Key(Key::Char(c)) => {
                if let Some((weekday, forward)) = weekday_for_key(c) {
                    date = step_to_weekday(date, weekday, forward);
                }
            }
            _ => {}
        }
        last_event = Some(ev);
    };

    // tuikit only cleans up on exit when it ran full height (alternate screen);
    // drawn inline it 'quits' an alternate screen it never entered and leaves
    // everything behind. So blank our area ourselves, cursor to its top left,
    // where the output then goes.
    let _ = term.clear();
    let _ = term.set_cursor(0, 0);
    let _ = term.present();
    drop(term); // restore the terminal before printing
    match outcome {
        Outcome::Chosen(date, minute) => {
            let result = format!("{} {}", date.format("%Y-%m-%d"), fmt_hm(minute));
            println!("{}", result);
            if let Some(output_filename) = &output_filename {
                std::fs::write(output_filename, &result)
                    .with_context(|| format!("Failed to write {}", output_filename))?;
            }
            Ok(())
        }
        Outcome::Cancelled => std::process::exit(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> NaiveDate {
        NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap()
    }

    #[test]
    fn test_parse_line_formats() {
        let def = d("2026-01-02");
        let e = parse_line("2026-01-01 10:30..11:30 Go for a run", def, 15).unwrap();
        assert_eq!((e.date, e.start, e.end), (d("2026-01-01"), 630, 690));
        assert_eq!(e.text, "Go for a run");
        let e = parse_line("2026-01-01 10:30-11:30 Go for a run", def, 15).unwrap();
        assert_eq!((e.date, e.start, e.end), (d("2026-01-01"), 630, 690));
        let e = parse_line("10:30-11:30 Go for a run @sport", def, 15).unwrap();
        assert_eq!((e.date, e.start, e.end), (def, 630, 690));
        assert_eq!(e.tags, vec!["@sport"]);
        let e = parse_line("9:05 Coffee", def, 15).unwrap();
        assert_eq!((e.start, e.end), (545, 560));
        let e = parse_line("23:55 late", def, 15).unwrap();
        assert_eq!(e.end, MINUTES_PER_DAY);
        assert!(parse_line("11:30-10:30 backwards", def, 15).is_none());
        for open in ["11:00.. open", "11:00- open", "11:00– open"] {
            let e = parse_line(open, def, 15).unwrap();
            assert_eq!((e.start, e.open_end, e.text.as_str()), (660, true, "open"));
        }
        assert!(!parse_line("11:00 closed", def, 15).unwrap().open_end);
        assert!(parse_line("11:00..x nope", def, 15).is_none());
        assert!(parse_line("10:61 nope", def, 15).is_none());
        assert!(parse_line("just text", def, 15).is_none());
    }

    #[test]
    fn test_parse_entries_counts_unparsed() {
        let (entries, unparsed) =
            parse_entries("# comment\n\n10:00 a\nnonsense\n11:00-12:00 b\n", d("2026-01-01"), 15);
        assert_eq!(entries.len(), 2);
        assert_eq!(unparsed, 1);
    }

    #[test]
    fn test_colors() {
        let c = parse_colors("#f00,@focus=#00ff00").unwrap();
        assert_eq!(c.palette, vec![Color::Rgb(255, 0, 0)]);
        assert_eq!(c.by_tag["@focus"], Color::Rgb(0, 255, 0));
        assert!(parse_colors("").unwrap().palette.is_empty());
        assert!(parse_colors("red").is_err());

        let date = d("2026-01-01");
        let entry = |line| parse_line(line, date, 15).unwrap();
        let c = parse_colors("#f00,#0f0,#00f,@fixed=#123").unwrap();
        assert_eq!(c.color_for(&entry("10:00 untagged")), None);
        assert_eq!(c.color_for(&entry("10:00 x @fixed")), Some(Color::Rgb(0x11, 0x22, 0x33)));
        // same tag => same color, regardless of position
        assert_eq!(
            c.color_for(&entry("10:00 a @work")),
            c.color_for(&entry("12:00 b @work @other"))
        );
        assert!(c.color_for(&entry("10:00 a @work")).is_some());
    }

    #[test]
    fn test_day_view_and_booking() {
        let date = d("2026-01-01");
        let (entries, _) = parse_entries(
            "07:10-08:00 early\n09:00-10:30 a\n10:00-11:00 overlap\n2026-01-02 12:00 other day\n07:05 @start\n18:20 @stop",
            date,
            15,
        );
        let day = Day::new(date, &[&entries], 15, None, None, &Colors::default());
        assert_eq!(day.view.start, 7 * 60);
        assert_eq!(day.view.end, 19 * 60);
        assert_eq!(day.blocks.len(), 3);
        assert_eq!(day.markers.len(), 2);
        assert_eq!(day.blocks.iter().map(|b| b.lane).max(), Some(1));
        assert_eq!(day.booked(), 50 + 120);

        let day = Day::new(date, &[&entries], 15, Some(9 * 60), Some(10 * 60), &Colors::default());
        assert_eq!(day.view.n_rows(), 4);
        assert_eq!(day.booked(), 60);
    }

    #[test]
    fn test_open_ended_blocks() {
        let date = d("2026-01-01");
        let (entries, _) = parse_entries(
            "09:00.. first\n10:30-11:00 b\n12:00 @stop\n2026-01-01 11:00- second\n17:00- last",
            date,
            15,
        );
        let day = Day::new(date, &[&entries], 15, None, None, &Colors::default());
        let ends: Vec<_> = day.blocks.iter().map(|b| (b.entry.text.as_str(), b.entry.end)).collect();
        assert_eq!(ends, vec![("first", 630), ("b", 660), ("second", 720), ("last", 18 * 60)]);
    }

    #[test]
    fn test_separator_when_same_color_adjacent() {
        let date = d("2026-01-01");
        let (entries, _) = parse_entries("09:00-09:30 a\n09:30-10:00 b", date, 15);
        let no_color = Day::new(date, &[&entries], 15, None, None, &Colors::default());
        assert!(no_color.needs_separator(no_color.view.row_of(9 * 60 + 15)));
        assert!(!no_color.needs_separator(no_color.view.row_of(9 * 60)));
        let (tagged, _) = parse_entries("09:00-09:30 a @a\n09:30-10:00 b @b", date, 15);
        let colored = Day::new(
            date,
            &[&tagged],
            15,
            None,
            None,
            &parse_colors("@a=#f00,@b=#0f0").unwrap(),
        );
        assert!(!colored.needs_separator(colored.view.row_of(9 * 60 + 15)));
    }

    #[test]
    fn test_marker_rows() {
        let date = d("2026-01-01");
        let (entries, _) = parse_entries("08:05 @start\n08:20 @start\n17:40 @stop", date, 15);
        let day = Day::new(date, &[&entries], 15, None, None, &Colors::default());
        let rows: Vec<_> = day.markers.iter().map(|m| day.marker_row(m)).collect();
        // 08:05 is in the 08:00 (hour) row => goes below it; others stay in their row
        assert_eq!(rows, vec![Some(1), Some(1), Some(38)]);
        let hourly = Day::new(date, &[&entries], 60, None, None, &Colors::default());
        assert_eq!(hourly.marker_row(&hourly.markers[0]), None);
    }

    #[test]
    fn test_text_color_contrast() {
        assert_eq!(text_color_on(Color::Rgb(0xff, 0xaa, 0x66)), Color::BLACK);
        assert_eq!(text_color_on(Color::Rgb(0x11, 0x22, 0x55)), Color::WHITE);
    }

    #[test]
    fn test_time_and_date_entry() {
        let mut minute = 10 * 60 + 30;
        let mut date = d("2026-11-30");
        let mut cursor = 0;
        for digit in [0, 8, 4, 5] {
            enter_digit(&mut cursor, digit, &mut minute, &mut date);
        }
        assert_eq!((fmt_hm(minute), cursor), ("08:45".to_string(), DATE_OFFSET));
        // invalid digits are ignored, the cursor stays
        let mut cursor = 3;
        enter_digit(&mut cursor, 7, &mut minute, &mut date);
        assert_eq!((fmt_hm(minute), cursor), ("08:45".to_string(), 3));
        let mut m = 15 * 60;
        assert!(time_digit(&mut m, 0, 2));
        assert_eq!(fmt_hm(m), "20:00");
        assert!(!time_digit(&mut m, 1, 7));
        // the date part still works, wrapping around to the hour at the end
        let mut cursor = DATE_OFFSET + 8;
        enter_digit(&mut cursor, 0, &mut minute, &mut date);
        enter_digit(&mut cursor, 1, &mut minute, &mut date);
        assert_eq!((date, cursor), (d("2026-11-01"), 0));
    }

    #[test]
    fn test_cursor_fields() {
        assert_eq!(next_field(0), 3);
        assert_eq!(next_field(3), DATE_OFFSET);
        assert_eq!(next_field(DATE_OFFSET), DATE_OFFSET + 5);
        assert_eq!(next_field(DATE_OFFSET + 5), DATE_OFFSET + 8);
        assert_eq!(next_field(DATE_OFFSET + 8), 0);
        assert_eq!(cursor_back(3), 1);
        assert_eq!(cursor_back(DATE_OFFSET), 4);
        assert_eq!(cursor_back(DATE_OFFSET + 5), DATE_OFFSET + 3);
        assert_eq!(cursor_back(0), 0);
    }

    #[test]
    fn test_view_includes_selection() {
        let date = d("2026-01-01");
        let c = Colors::default();
        let day = Day::new_including(date, &[], 15, None, None, &c, Some(20 * 60 + 10));
        assert_eq!((day.view.start, day.view.end), (8 * 60, 21 * 60));
        let day = Day::new_including(date, &[], 15, Some(9 * 60), Some(17 * 60), &c, Some(20 * 60));
        assert_eq!((day.view.start, day.view.end), (9 * 60, 17 * 60));
    }

    #[test]
    fn test_weekday_keys() {
        let date = d("2026-11-30"); // Monday
        let (wd, fwd) = weekday_for_key('m').unwrap();
        assert_eq!(step_to_weekday(date, wd, fwd), d("2026-12-07"));
        let (wd, fwd) = weekday_for_key('F').unwrap();
        assert_eq!(step_to_weekday(date, wd, fwd), d("2026-11-27"));
    }
}
