use ratatui::crossterm::event::{
    self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind,
    KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::crossterm::execute;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Clear, List, ListItem, ListState, Paragraph};
use ratatui::{DefaultTerminal, Frame};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::{env, fs, io, thread};

const ZED: &str = "zeditor";
const ACCENT: Color = Color::Cyan;
const FILE_CHOICES: [&str; 4] = [
    "Open in Zed",
    "Open with default app",
    "Open with another command",
    "Cancel",
];

#[derive(Clone, Copy)]
enum Action {
    Back,
    CargoRun,
    GitPull,
    GitPush,
    ZedHere,
    ToggleHidden,
    Quit,
}

struct Entry {
    name: String,
    path: PathBuf,
    is_dir: bool,
}

enum Popup {
    None,
    File(PathBuf, usize),
    Command(PathBuf, String),
}

struct App {
    dir: PathBuf,
    entries: Vec<Entry>,
    list: ListState,
    show_hidden: bool,
    popup: Popup,
    status: String,
    quit: bool,
    // Screen areas from the last draw, used for mouse clicks.
    list_area: Rect,
    buttons: Vec<(Rect, Action)>,
    popup_area: Rect,
}

fn main() -> io::Result<()> {
    // Ctrl+C should stop the running child (e.g. `cargo run`), not nav itself.
    if let Err(e) = ctrlc::set_handler(|| {}) {
        eprintln!("warning: cannot handle Ctrl+C: {e}");
    }
    let mut app = App::new(env::current_dir()?);
    let mut terminal = ratatui::init();
    let result = execute!(io::stdout(), EnableMouseCapture).and_then(|()| app.run(&mut terminal));
    let _ = execute!(io::stdout(), DisableMouseCapture);
    ratatui::restore();
    // The shell function (see README) reads this to `cd` to where we ended up.
    if let Some(file) = env::var_os("NAV_CWD_FILE") {
        fs::write(file, app.dir.as_os_str().as_bytes())?;
    }
    result
}

impl App {
    fn new(dir: PathBuf) -> Self {
        let mut app = App {
            dir,
            entries: Vec::new(),
            list: ListState::default(),
            show_hidden: false,
            popup: Popup::None,
            status: String::new(),
            quit: false,
            list_area: Rect::default(),
            buttons: Vec::new(),
            popup_area: Rect::default(),
        };
        app.reload(None);
        app
    }

    fn run(&mut self, terminal: &mut DefaultTerminal) -> io::Result<()> {
        while !self.quit {
            terminal.draw(|frame| self.draw(frame))?;
            match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => {
                    self.on_key(key, terminal)?
                }
                Event::Mouse(mouse) => self.on_mouse(mouse, terminal)?,
                _ => {}
            }
        }
        Ok(())
    }

    /// Re-reads the current folder and selects `select`, if it is still there.
    fn reload(&mut self, select: Option<&Path>) {
        self.entries.clear();
        match fs::read_dir(&self.dir) {
            Ok(read) => {
                for entry in read.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if !self.show_hidden && name.starts_with('.') {
                        continue;
                    }
                    let path = entry.path();
                    let is_dir = path.is_dir();
                    self.entries.push(Entry {
                        name: printable(&name),
                        path,
                        is_dir,
                    });
                }
            }
            Err(e) => self.status = format!("Cannot read folder: {e}"),
        }
        // Folders first, then files, each by name.
        self.entries
            .sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
        let index = select
            .and_then(|s| self.entries.iter().position(|e| e.path == s))
            .unwrap_or(0);
        self.list = ListState::default();
        self.list
            .select((!self.entries.is_empty()).then_some(index));
    }

    fn selected(&self) -> Option<&Entry> {
        self.list.selected().and_then(|i| self.entries.get(i))
    }

    fn move_by(&mut self, delta: isize) {
        if let Some(i) = self.list.selected() {
            let last = self.entries.len().saturating_sub(1);
            self.list
                .select(Some(i.saturating_add_signed(delta).min(last)));
        }
    }

    fn open_selected(&mut self) {
        let Some(entry) = self.selected() else { return };
        let path = entry.path.clone();
        if !entry.is_dir {
            self.popup = Popup::File(path, 0);
        } else if let Err(e) = fs::read_dir(&path) {
            self.status = format!("Cannot open folder: {e}");
        } else {
            self.dir = path;
            self.status.clear();
            self.reload(None);
        }
    }

    /// The buttons that apply to the current folder.
    fn available(&self) -> Vec<(&'static str, &'static str, Action)> {
        let mut buttons = vec![("⌫", "Back", Action::Back)];
        if found_upwards(&self.dir, "Cargo.toml") {
            buttons.push(("r", "Cargo run", Action::CargoRun));
        }
        if found_upwards(&self.dir, ".git") {
            buttons.push(("p", "Git pull", Action::GitPull));
            buttons.push(("u", "Git push", Action::GitPush));
        }
        let hidden = if self.show_hidden {
            "Hide hidden"
        } else {
            "Show hidden"
        };
        buttons.push(("z", "Zed here", Action::ZedHere));
        buttons.push((".", hidden, Action::ToggleHidden));
        buttons.push(("q", "Quit", Action::Quit));
        buttons
    }

    fn perform(&mut self, action: Action, terminal: &mut DefaultTerminal) -> io::Result<()> {
        // Ignore shortcuts for buttons that are not shown here.
        let shown = self
            .available()
            .iter()
            .any(|b| std::mem::discriminant(&b.2) == std::mem::discriminant(&action));
        if !shown {
            return Ok(());
        }
        self.status.clear();
        match action {
            Action::Back => {
                let child = self.dir.clone();
                if self.dir.pop() {
                    self.reload(Some(&child));
                }
            }
            Action::CargoRun => self.foreground(terminal, Command::new("cargo").arg("run"))?,
            Action::GitPull => self.foreground(terminal, Command::new("git").arg("pull"))?,
            Action::GitPush => self.foreground(terminal, Command::new("git").arg("push"))?,
            Action::ZedHere => {
                let dir = self.dir.clone();
                self.background(Command::new(ZED).arg(dir));
            }
            Action::ToggleHidden => {
                let current = self.selected().map(|e| e.path.clone());
                self.show_hidden = !self.show_hidden;
                self.reload(current.as_deref());
            }
            Action::Quit => self.quit = true,
        }
        Ok(())
    }

    fn on_key(&mut self, key: KeyEvent, terminal: &mut DefaultTerminal) -> io::Result<()> {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('c') {
                self.quit = true;
            }
            return Ok(());
        }
        match &mut self.popup {
            Popup::File(_, choice) => match key.code {
                KeyCode::Up | KeyCode::Char('k') => *choice = choice.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => {
                    *choice = (*choice + 1).min(FILE_CHOICES.len() - 1)
                }
                KeyCode::Enter => self.choose(),
                KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') => self.popup = Popup::None,
                _ => {}
            },
            Popup::Command(file, line) => match key.code {
                KeyCode::Char(c) => line.push(c),
                KeyCode::Backspace => {
                    line.pop();
                }
                KeyCode::Esc => self.popup = Popup::None,
                KeyCode::Enter => {
                    let (file, line) = (file.clone(), line.clone());
                    self.popup = Popup::None;
                    let mut words = line.split_whitespace();
                    if let Some(program) = words.next() {
                        self.foreground(terminal, Command::new(program).args(words).arg(file))?;
                    }
                }
                _ => {}
            },
            Popup::None => match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.move_by(-1),
                KeyCode::Down | KeyCode::Char('j') => self.move_by(1),
                KeyCode::PageUp => self.move_by(-(self.list_area.height as isize)),
                KeyCode::PageDown => self.move_by(self.list_area.height as isize),
                KeyCode::Home => self.move_by(isize::MIN),
                KeyCode::End => self.move_by(isize::MAX),
                KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') => self.open_selected(),
                KeyCode::Backspace | KeyCode::Left | KeyCode::Char('h') => {
                    self.perform(Action::Back, terminal)?
                }
                KeyCode::Char('r') => self.perform(Action::CargoRun, terminal)?,
                KeyCode::Char('p') => self.perform(Action::GitPull, terminal)?,
                KeyCode::Char('u') => self.perform(Action::GitPush, terminal)?,
                KeyCode::Char('z') => self.perform(Action::ZedHere, terminal)?,
                KeyCode::Char('.') => self.perform(Action::ToggleHidden, terminal)?,
                KeyCode::Char('q') | KeyCode::Esc => self.quit = true,
                _ => {}
            },
        }
        Ok(())
    }

    fn on_mouse(&mut self, mouse: MouseEvent, terminal: &mut DefaultTerminal) -> io::Result<()> {
        let at = Position::new(mouse.column, mouse.row);
        let click = mouse.kind == MouseEventKind::Down(MouseButton::Left);
        match &mut self.popup {
            Popup::File(_, choice) if click => {
                if self.popup_area.contains(at) {
                    let row = (at.y - self.popup_area.y) as usize;
                    if row < FILE_CHOICES.len() {
                        *choice = row;
                        self.choose();
                    }
                } else {
                    self.popup = Popup::None;
                }
            }
            Popup::None => match mouse.kind {
                MouseEventKind::ScrollUp => self.move_by(-3),
                MouseEventKind::ScrollDown => self.move_by(3),
                _ if !click => {}
                _ if self.list_area.contains(at) => {
                    let index = self.list.offset() + (at.y - self.list_area.y) as usize;
                    if index < self.entries.len() {
                        // First click selects, second click opens.
                        if self.list.selected() == Some(index) {
                            self.open_selected();
                        } else {
                            self.list.select(Some(index));
                        }
                    }
                }
                _ => {
                    let hit = self.buttons.iter().find(|(area, _)| area.contains(at));
                    if let Some(&(_, action)) = hit {
                        self.perform(action, terminal)?;
                    }
                }
            },
            _ => {}
        }
        Ok(())
    }

    /// Runs the highlighted entry of the file popup.
    fn choose(&mut self) {
        let Popup::File(file, choice) = std::mem::replace(&mut self.popup, Popup::None) else {
            return;
        };
        match choice {
            0 => self.background(Command::new(ZED).arg(file)),
            1 => self.background(Command::new("xdg-open").arg(file)),
            2 => self.popup = Popup::Command(file, String::new()),
            _ => {}
        }
    }

    /// Leaves fullscreen, runs a command and waits so its output can be read.
    fn foreground(
        &mut self,
        terminal: &mut DefaultTerminal,
        command: &mut Command,
    ) -> io::Result<()> {
        execute!(io::stdout(), DisableMouseCapture)?;
        ratatui::restore();
        match command.current_dir(&self.dir).status() {
            Ok(status) => println!("\nFinished ({status})"),
            Err(e) => println!("\nCould not start {:?}: {e}", command.get_program()),
        }
        println!("Press Enter to return to nav, or q then Enter to quit...");
        let mut answer = String::new();
        io::stdin().read_line(&mut answer)?;
        if answer.trim() == "q" {
            // Stay out of fullscreen so the output above remains visible.
            self.quit = true;
            return Ok(());
        }
        *terminal = ratatui::init();
        execute!(io::stdout(), EnableMouseCapture)?;
        let current = self.selected().map(|e| e.path.clone());
        self.reload(current.as_deref());
        Ok(())
    }

    /// Starts a GUI program without blocking nav.
    fn background(&mut self, command: &mut Command) {
        let spawned = command
            .current_dir(&self.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .process_group(0)
            .spawn();
        let program = command.get_program().to_string_lossy();
        self.status = match spawned {
            Ok(mut child) => {
                thread::spawn(move || child.wait());
                format!("Started {program}")
            }
            Err(e) => format!("Could not start {program}: {e}"),
        };
    }

    fn draw(&mut self, frame: &mut Frame) {
        let [header, body, footer] = Layout::vertical([
            Constraint::Length(3),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .areas(frame.area());
        let [main, side] =
            Layout::horizontal([Constraint::Min(0), Constraint::Length(24)]).areas(body);

        let path = printable(&self.dir.display().to_string());
        frame.render_widget(
            Paragraph::new(path)
                .style(Style::new().add_modifier(Modifier::BOLD))
                .block(panel(" nav ")),
            header,
        );

        let block = panel(" Files ").border_style(Style::new().fg(ACCENT));
        self.list_area = block.inner(main);
        let items: Vec<ListItem> = self
            .entries
            .iter()
            .map(|e| {
                if e.is_dir {
                    ListItem::new(format!("▸ {}/", e.name))
                        .style(Style::new().fg(Color::Blue).add_modifier(Modifier::BOLD))
                } else {
                    ListItem::new(format!("  {}", e.name))
                }
            })
            .collect();
        if items.is_empty() {
            frame.render_widget(Paragraph::new("  (empty)").block(block), main);
        } else {
            let list = List::new(items)
                .block(block)
                .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
            frame.render_stateful_widget(list, main, &mut self.list);
        }

        let block = panel(" Actions ");
        let inner = block.inner(side);
        frame.render_widget(block, side);
        let available = self.available();
        // Boxed buttons if they fit, one line each in small terminals.
        let height = if available.len() * 3 <= inner.height as usize {
            3
        } else {
            1
        };
        self.buttons.clear();
        for (i, (key, label, action)) in available.into_iter().enumerate() {
            let area = Rect::new(inner.x, inner.y + i as u16 * height, inner.width, height)
                .intersection(inner);
            if area.is_empty() {
                break;
            }
            let text = Line::from(vec![
                Span::styled(
                    format!(" {key} "),
                    Style::new().fg(ACCENT).add_modifier(Modifier::BOLD),
                ),
                Span::raw(label),
            ]);
            let mut button = Paragraph::new(text);
            if height == 3 {
                button = button.block(Block::bordered().border_type(BorderType::Rounded));
            }
            frame.render_widget(button, area);
            self.buttons.push((area, action));
        }

        let hint = if self.status.is_empty() {
            "↑↓ move   Enter/→ open   ←/⌫ back   mouse: click, click again to open"
        } else {
            &self.status
        };
        frame.render_widget(
            Paragraph::new(format!(" {hint}")).style(Style::new().fg(Color::DarkGray)),
            footer,
        );

        match &self.popup {
            Popup::None => {}
            Popup::File(file, choice) => {
                let area = centered(frame.area(), 44, FILE_CHOICES.len() as u16 + 2);
                let title = file_title(file);
                let block = panel(&title).border_style(Style::new().fg(ACCENT));
                self.popup_area = block.inner(area);
                let list = List::new(FILE_CHOICES)
                    .block(block)
                    .highlight_style(Style::new().add_modifier(Modifier::REVERSED));
                let mut state = ListState::default().with_selected(Some(*choice));
                frame.render_widget(Clear, area);
                frame.render_stateful_widget(list, area, &mut state);
            }
            Popup::Command(file, line) => {
                let area = centered(frame.area(), 60, 3);
                let title = format!(" Command for{}(Esc cancels) ", file_title(file));
                // Keep the end of a long command visible.
                let width = area.width.saturating_sub(3) as usize;
                let skip = line.chars().count().saturating_sub(width);
                let text: String = line.chars().skip(skip).chain(['█']).collect();
                frame.render_widget(Clear, area);
                frame.render_widget(
                    Paragraph::new(text).block(panel(&title).border_style(Style::new().fg(ACCENT))),
                    area,
                );
            }
        }
    }
}

fn panel(title: &str) -> Block<'_> {
    Block::bordered()
        .border_type(BorderType::Rounded)
        .title(title)
}

fn file_title(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    format!(" {} ", printable(&name))
}

fn centered(area: Rect, width: u16, height: u16) -> Rect {
    let (width, height) = (width.min(area.width), height.min(area.height));
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

/// File names may contain control characters that would garble the terminal.
fn printable(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn found_upwards(dir: &Path, name: &str) -> bool {
    dir.ancestors().any(|d| d.join(name).exists())
}
