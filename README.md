# tiler

Tactile replacement: a Rust CLI plus a tiny GNOME Shell extension that tiles windows into a Q W E / A S D grid.

The extension (`window-control@scottidler`) only reports windows and moves them over D-Bus. All logic, config, and
matching live in the CLI.

## Install

1. `cargo install --path .`
2. `tiler install --extension` (writes the extension into `~/.local/share/gnome-shell/extensions/`)
3. Log out and back in (Wayland loads new extension code only at login)
4. `gnome-extensions enable window-control@scottidler`
5. `mkdir -p ~/.config/tiler && cp tiler.yml ~/.config/tiler/tiler.yml`, then edit weights, tiles, layout rules, keys
6. `tiler install --keys` (binds the `keys` entries as GNOME custom keybindings)

`tiler install --keys` is idempotent. It adds one `tiler-<name>` custom keybinding per `keys` entry, using the absolute
path of the running binary, and removes `tiler-*` entries no longer in the config. It never touches other keybindings.

## Commands

| Command | Does |
|---|---|
| `tiler tile <NAME>` | place the focused window in tile NAME |
| `tiler layout` | apply the config's `layout` rules to windows on the active workspace |
| `tiler windows` | print the active workspace's windows, most recently used first |
| `tiler rects [--work-area X Y W H]` | print each tile's rect |
| `tiler install --extension` | write the shell extension files |
| `tiler install --keys` | add and prune the `tiler-*` custom keybindings |
| `tiler uninstall --keys` | remove every `tiler-*` custom keybinding (reads no config) |

`windows` and `rects` print YAML on a TTY and JSON when piped; `--format yaml|json` overrides.

When stderr is not a TTY (a keybinding launch), errors also go to `notify-send`.

## Config

`tiler.yml` in the repo is the annotated example. Config lives at `~/.config/tiler/tiler.yml`; there are no defaults.
