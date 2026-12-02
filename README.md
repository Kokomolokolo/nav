# nav

A small fullscreen file navigator for the terminal, with shortcuts for Zed, Cargo and git.

## Features

- Browse folders with the keyboard or mouse
- Open files in Zed, the default app, or any command (`vim`, `less`, `code -n`, ...)
- `cargo run` inside Cargo projects
- `git pull` and `git push` inside git repositories

## Requirements

- Linux
- A recent Rust toolchain with Cargo (tested with 1.98)
- Optional: Zed (called as `zeditor`, its name on Arch Linux), `git`, `xdg-open`

If your Zed command is `zed`, change the `ZED` constant in `src/main.rs`.

## Install

From the project folder:

```sh
cargo install --path .
```

This puts `nav` in `~/.cargo/bin`. Then run `nav` in any folder.

### Adding it to your PATH

If your shell says `nav` is not found, add `~/.cargo/bin` to your PATH.

fish:

```fish
fish_add_path ~/.cargo/bin
```

bash (`~/.bashrc`) or zsh (`~/.zshrc`):

```sh
export PATH="$HOME/.cargo/bin:$PATH"
```

Then open a new terminal.

## Controls

| Key | Action |
|---|---|
| `↑` `↓` or `k` `j` | Move |
| `PageUp` `PageDown` `Home` `End` | Jump |
| `Enter`, `→` or `l` | Open folder or file |
| `←`, `Backspace` or `h` | Go back |
| `r` | `cargo run` |
| `p` / `u` | `git pull` / `git push` |
| `z` | Open the current folder in Zed |
| `.` | Show or hide hidden files |
| `q` or `Esc` | Quit |

Mouse: click a sidebar button to use it, click an entry to select it and click again to open it, and scroll to move. Most terminals need `Shift` held to select text while `nav` is running.

Quitting `nav` leaves your shell in the folder you started it from.
