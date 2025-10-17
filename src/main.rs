use std::{collections::VecDeque, time::Duration};

use color_eyre::Result;
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::prelude::Alignment;
use ratatui::{
    DefaultTerminal, Frame,
    layout::{Constraint, Layout, Margin, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
};

const MAX_QUEUE: usize = 6;
const POLL_TIMEOUT: Duration = Duration::from_millis(50);

#[derive(Copy, Clone)]
struct Theme {
    primary_fg: Color,
    primary_bg: Color,
    secondary_fg: Color,
    secondary_bg: Color,
    idle_fg: Color,
    locked_fg: Color,
    border: Color,
    hint_fg: Color,
}

const THEME: Theme = Theme {
    primary_fg: Color::Yellow,
    primary_bg: Color::Black,
    secondary_fg: Color::Cyan,
    secondary_bg: Color::Black,
    idle_fg: Color::DarkGray,
    locked_fg: Color::LightRed,
    border: Color::DarkGray,
    hint_fg: Color::Gray,
};

const DIGIT_ART: [&[&str; 5]; 10] = [
    &[" XXX ", "X   X", "X   X", "X   X", " XXX "],
    &["  X  ", " XX  ", "  X  ", "  X  ", " XXX "],
    &[" XXX ", "    X", " XXX ", "X    ", "XXXXX"],
    &[" XXX ", "    X", " XXX ", "    X", " XXX "],
    &["X   X", "X   X", "XXXXX", "    X", "    X"],
    &["XXXXX", "X    ", "XXXX ", "    X", "XXXX "],
    &[" XXX ", "X    ", "XXXX ", "X   X", " XXX "],
    &["XXXXX", "    X", "   X ", "  X  ", "  X  "],
    &[" XXX ", "X   X", " XXX ", "X   X", " XXX "],
    &[" XXXX", "X   X", " XXXX", "    X", " XXX "],
];

fn main() -> Result<()> {
    color_eyre::install()?;
    let terminal = ratatui::init();
    let result = App::new().run(terminal);
    ratatui::restore();
    result
}

#[derive(Debug)]
struct App {
    running: bool,
    state: BuzzerState,
}

impl Default for App {
    fn default() -> Self {
        Self {
            running: false,
            state: BuzzerState::default(),
        }
    }
}

impl App {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn run(mut self, mut terminal: DefaultTerminal) -> Result<()> {
        self.running = true;
        while self.running {
            terminal.draw(|frame| self.render(frame))?;
            self.handle_crossterm_events()?;
        }
        Ok(())
    }

    fn render(&mut self, frame: &mut Frame) {
        let areas =
            Layout::vertical([Constraint::Min(1), Constraint::Length(3)]).split(frame.area());

        self.render_buzz_area(frame, areas[0]);
        self.render_status_bar(frame, areas[1]);
    }

    fn render_buzz_area(&self, frame: &mut Frame, area: Rect) {
        let block = Block::default()
            .borders(Borders::ALL)
            .title("Buzzers")
            .border_style(Style::default().fg(THEME.border));
        frame.render_widget(block, area);

        let inner = area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });
        if inner.width < 2 || inner.height < 2 {
            return;
        }

        let chunks = Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)])
            .split(inner);

        let primary_area = chunks[0];
        let secondary_area = chunks[1];

        self.render_primary(frame, primary_area);
        self.render_secondary(frame, secondary_area);
        if self.state.is_locked() {
            self.render_lock_indicator(frame, inner);
        }
    }

    fn render_primary(&self, frame: &mut Frame, area: Rect) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        if let Some(first) = self.state.first_buzzer() {
            let style = Style::default()
                .fg(THEME.primary_fg)
                .bg(THEME.primary_bg)
                .add_modifier(Modifier::BOLD);
            self.render_digit_tile(frame, area, first, Some("First"), style, THEME.primary_bg);
        } else {
            frame.render_widget(
                Paragraph::new(Line::from("Waiting for buzzers..."))
                    .style(Style::default().fg(THEME.idle_fg))
                    .alignment(Alignment::Center)
                    .block(
                        Block::default()
                            .borders(Borders::ALL)
                            .border_style(Style::default().fg(THEME.border))
                            .title("First"),
                    ),
                area,
            );
        }
    }

    fn render_digit_tile(
        &self,
        frame: &mut Frame,
        area: Rect,
        digit: char,
        title: Option<&str>,
        style: Style,
        background: Color,
    ) {
        let mut block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(THEME.border));
        if let Some(title) = title {
            block = block.title(title);
        }
        frame.render_widget(block, area);
        let inner = area.inner(Margin {
            horizontal: 1,
            vertical: 1,
        });
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        if !self.draw_big_digit(frame, inner, digit, style, background) {
            let fill_line = digit.to_string().repeat(inner.width as usize);
            let buffer = frame.buffer_mut();
            for y in inner.y..inner.y + inner.height {
                buffer.set_string(inner.x, y, &fill_line, style);
            }
        }
    }

    fn draw_big_digit(
        &self,
        frame: &mut Frame,
        area: Rect,
        digit: char,
        style: Style,
        background: Color,
    ) -> bool {
        let Some(pattern) = digit_art(digit) else {
            return false;
        };
        let pattern_height = pattern.len() as u16;
        if pattern_height == 0 {
            return false;
        }
        let pattern_width = pattern[0].chars().count() as u16;
        if pattern_width == 0 {
            return false;
        }
        if area.width < pattern_width || area.height < pattern_height {
            return false;
        }

        let scale_x = (area.width / pattern_width).max(1);
        let scale_y = (area.height / pattern_height).max(1);
        let scaled_width = pattern_width * scale_x;
        let scaled_height = pattern_height * scale_y;
        let offset_x = area.x + (area.width - scaled_width) / 2;
        let offset_y = area.y + (area.height - scaled_height) / 2;

        let buffer = frame.buffer_mut();
        let padding_style = Style::default().bg(background);
        for y in area.y..area.y + area.height {
            for x in area.x..area.x + area.width {
                let cell = buffer
                    .cell_mut((x, y))
                    .expect("padding coordinates within tile bounds");
                cell.set_char(' ');
                cell.set_style(padding_style);
            }
        }

        for (row_idx, row) in pattern.iter().enumerate() {
            for (col_idx, ch) in row.chars().enumerate() {
                if ch == ' ' {
                    continue;
                }
                let start_x = offset_x + (col_idx as u16) * scale_x;
                let start_y = offset_y + (row_idx as u16) * scale_y;
                for dy in 0..scale_y {
                    for dx in 0..scale_x {
                        let x = start_x + dx;
                        let y = start_y + dy;
                        if x >= area.x + area.width || y >= area.y + area.height {
                            continue;
                        }
                        let cell = buffer
                            .cell_mut((x, y))
                            .expect("digit coordinates within tile bounds");
                        cell.set_char(digit);
                        cell.set_style(style);
                    }
                }
            }
        }

        true
    }

    fn render_secondary(&self, frame: &mut Frame, area: Rect) {
        if area.width == 0 || area.height == 0 {
            return;
        }
        let buzzers: Vec<char> = self.state.queue_iter().skip(1).collect();
        if buzzers.is_empty() {
            frame.render_widget(
                Block::default()
                    .borders(Borders::ALL)
                    .title("Next Up")
                    .border_style(Style::default().fg(THEME.border)),
                area,
            );
            return;
        }

        let style = Style::default()
            .fg(THEME.secondary_fg)
            .bg(THEME.secondary_bg)
            .add_modifier(Modifier::BOLD);

        for (tile, buzzer) in fibonacci_tiles(area).into_iter().zip(buzzers) {
            if tile.width == 0 || tile.height == 0 {
                continue;
            }
            self.render_digit_tile(frame, tile, buzzer, None, style, THEME.secondary_bg);
        }
    }

    fn render_lock_indicator(&self, frame: &mut Frame, area: Rect) {
        if area.width == 0 {
            return;
        }
        let indicator_area = Rect {
            x: area.x,
            y: area.y,
            width: area.width,
            height: 1,
        };
        let indicator = Paragraph::new(Line::from(vec![Span::styled(
            "LOCKED",
            Style::default()
                .fg(THEME.locked_fg)
                .add_modifier(Modifier::BOLD | Modifier::ITALIC),
        )]))
        .alignment(Alignment::Right);
        frame.render_widget(indicator, indicator_area);
    }

    fn render_status_bar(&self, frame: &mut Frame, area: Rect) {
        let label = if self.state.is_locked() {
            "Space: Clear  |  L: Lock (Locked)  |  R: Reset"
        } else {
            "Space: Clear  |  L: Lock  |  R: Reset"
        };
        let paragraph = Paragraph::new(Line::from(label))
            .style(Style::default().fg(THEME.hint_fg))
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::TOP));
        frame.render_widget(paragraph, area);
    }

    fn handle_crossterm_events(&mut self) -> Result<()> {
        while event::poll(POLL_TIMEOUT)? {
            match event::read()? {
                Event::Key(key) if key.kind == KeyEventKind::Press => self.on_key_event(key),
                Event::Resize(_, _) => {}
                Event::Mouse(_) => {}
                _ => {}
            }
        }
        Ok(())
    }

    fn on_key_event(&mut self, key: KeyEvent) {
        match (key.modifiers, key.code) {
            (_, KeyCode::Esc)
            | (_, KeyCode::Char('q'))
            | (KeyModifiers::CONTROL, KeyCode::Char('c' | 'C')) => {
                self.quit();
            }
            (_, KeyCode::Char(' ')) => {
                self.state.clear();
            }
            (_, KeyCode::Char('l' | 'L')) => {
                self.state.toggle_lock();
            }
            (_, KeyCode::Char('r' | 'R')) => {
                self.state.reset();
            }
            (_, KeyCode::Char(c)) if c.is_ascii_digit() => {
                self.state.handle_digit(c);
            }
            _ => {}
        }
    }

    fn quit(&mut self) {
        self.running = false;
    }
}

#[derive(Debug, Default, Clone)]
struct BuzzerState {
    queue: VecDeque<char>,
    locked: bool,
}

impl BuzzerState {
    fn handle_digit(&mut self, digit: char) -> bool {
        if self.locked || self.queue.len() >= MAX_QUEUE {
            return false;
        }
        if self.queue.contains(&digit) {
            return false;
        }
        self.queue.push_back(digit);
        true
    }

    fn clear(&mut self) {
        self.queue.clear();
    }

    fn toggle_lock(&mut self) {
        self.locked = !self.locked;
    }

    fn reset(&mut self) {
        self.queue.clear();
        self.locked = false;
    }

    fn first_buzzer(&self) -> Option<char> {
        self.queue.front().copied()
    }

    fn queue_iter(&self) -> impl Iterator<Item = char> + '_ {
        self.queue.iter().copied()
    }

    fn is_locked(&self) -> bool {
        self.locked
    }
}

fn fibonacci_tiles(area: Rect) -> Vec<Rect> {
    if area.width == 0 || area.height == 0 {
        return Vec::new();
    }

    let mut tiles = Vec::with_capacity(5);
    let columns =
        Layout::horizontal([Constraint::Ratio(5, 8), Constraint::Ratio(3, 8)]).split(area);
    tiles.push(columns[0]);

    let right = columns[1];
    let rows = Layout::vertical([Constraint::Ratio(3, 5), Constraint::Ratio(2, 5)]).split(right);
    tiles.push(rows[0]);

    let bottom = rows[1];
    let bottom_columns =
        Layout::horizontal([Constraint::Ratio(2, 3), Constraint::Ratio(1, 3)]).split(bottom);
    tiles.push(bottom_columns[0]);

    let tail_rows = Layout::vertical([Constraint::Ratio(1, 2), Constraint::Ratio(1, 2)])
        .split(bottom_columns[1]);
    tiles.push(tail_rows[0]);
    tiles.push(tail_rows[1]);

    tiles
}

fn digit_art(digit: char) -> Option<&'static [&'static str; 5]> {
    digit.to_digit(10).map(|idx| DIGIT_ART[idx as usize])
}

#[cfg(test)]
mod tests {
    use super::BuzzerState;

    #[test]
    fn adds_unique_digits_up_to_capacity() {
        let mut state = BuzzerState::default();
        for digit in ['1', '2', '3', '4', '5', '6'] {
            assert!(state.handle_digit(digit));
        }
        assert_eq!(state.queue.len(), 6);
        assert!(!state.handle_digit('7'));
        assert_eq!(state.queue.len(), 6);
    }

    #[test]
    fn ignores_duplicate_digits() {
        let mut state = BuzzerState::default();
        assert!(state.handle_digit('1'));
        assert!(!state.handle_digit('1'));
        assert_eq!(state.queue.len(), 1);
    }

    #[test]
    fn honors_lock_state() {
        let mut state = BuzzerState::default();
        state.toggle_lock();
        assert!(!state.handle_digit('1'));
        assert!(state.is_locked());
        assert_eq!(state.queue.len(), 0);
    }

    #[test]
    fn clear_and_reset_behave_correctly() {
        let mut state = BuzzerState::default();
        state.handle_digit('1');
        state.handle_digit('2');
        state.toggle_lock();
        state.clear();
        assert!(state.is_locked());
        assert_eq!(state.queue.len(), 0);
        state.reset();
        assert!(!state.is_locked());
        assert_eq!(state.queue.len(), 0);
    }
}
