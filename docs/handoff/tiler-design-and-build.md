# Handoff: tiler design and build

Branch: main

Written 2026-11-15 from a session on ripr. The design doc is a draft. No code yet.

## Next action

1. Finish `/plan:create` on `docs/plan/2026-11-15-tiler.md`: passes 3-5 (clarity, edge cases, excellence), then `/plan:review` (panel), then the consensus loop until Open Questions is empty.
2. Ask Scott the one open question in the doc (Super+Ctrl+letter vs KB16 keys) in the fixed question shape.
3. `/plan:build`. Phase 0 needs Scott at the keyboard: herdr window title, a log-out/in to load the extension, key presses.

## Goal (Scott's words)

> could we make a script that would automatically snap these windows in place?

> Tactile is a weird gnome extension. should we rewrite our own version, NOT as an extension in Rust?

Answered: Wayland forbids moving another app's window from outside gnome-shell, so all logic goes in Rust and a one-file JS extension only executes moves over D-Bus. Scott accepted this and asked for a separate project.

## Read first

1. `docs/plan/2026-11-15-tiler.md`
2. `~/.local/share/gnome-shell/extensions/tactile@lundal.io/extension.js` (lines 74-106, move logic) and `common/area.js` (lines 9-20, rect math to port exactly)
3. `~/.local/share/gnome-shell/extensions/wispr-flow-window-bridge@wispr.flow/extension.js` (D-Bus extension shape to copy)

## Facts observed 2026-11-15 (re-run before trusting)

| Fact | Command |
|---|---|
| Tactile weights cols 26:17:17, rows 35:19 | `dconf dump /org/gnome/shell/extensions/tactile/` |
| Screen 3840x2160 @ scale 1.0, one monitor | `gdbus call --session --dest org.gnome.Mutter.DisplayConfig --object-path /org/gnome/Mutter/DisplayConfig --method org.gnome.Mutter.DisplayConfig.GetCurrentState` |
| Super+Ctrl+{q,w,e,a,s,d} unbound | `gsettings list-recursively \| grep -icE "<Super><Control>[qweasd]'"` → 0 |
| Window classes: `org.gnome.Ptyxis`, `firefox`, `slack`, `Spotify` | `gdbus call --session --dest org.wispr.flow.WindowBridge --object-path /org/wispr/flow/WindowBridge --method org.wispr.flow.WindowBridge.GetWindowList` |
| All Ptyxis windows share pid 38177; titles change (Claude sets them) | same call |
| herdr binary has `ui.window_title` / `client.window_title` | `strings ~/.cargo/bin/herdr \| grep window_title` |

## Cross-repo

- `scottidler/tab-switcher` will add `ActivateByTitlePrefix` / `ActivateApp` to this repo's extension later instead of shipping its own. Keep the extension's bus name generic: `org.scottidler.WindowControl`.

## Suggested skills

- `plan:create` (resume at pass 3), `plan:review`, `plan:build`, `rust-cli-coder`, `otto`.

## Session-scoped

- Nothing.
