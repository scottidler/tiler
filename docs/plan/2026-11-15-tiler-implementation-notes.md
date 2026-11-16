# tiler: implementation notes

Design doc: `docs/plan/2026-11-15-tiler.md`

## Phase 0: Spike (partial, agent-run parts only)

### Design decisions
- 0a herdr title: herdr's built-in default is `ui.window_title = "{hostname}: {workspace}"` (`rg -a 'window_title = ' ~/.cargo/bin/herdr`), and `~/.config/herdr/config.toml` does not override it. The herdr Ptyxis window title is `ripr: <focused herdr workspace label>`, so it changes as workspaces switch (`ripr: tmp5`, `ripr: tab-switcher` observed). The prefix is stable, so no pin in herdr config is needed. Regex `^ripr: ` kept. Observed 2026-11-15 via the wispr bridge `GetWindowList`: Ptyxis titles `ripr: tab-switcher`, `Terminal`, and a Claude Code session title; exactly one matches `^ripr: `.
- 0d deferred reply, read from installed GJS source (`/usr/lib/x86_64-linux-gnu/libgjs.so.0`, `_handleMethodCall`): when `this[methodName]` is absent, GJS calls `this[`${methodName}Async`](parameters.deepUnpack(), invocation, fdList)` and leaves the reply to the method. The `PlaceWindowAsync(params, invocation)` form is confirmed in source. The live `SleepAsync` proof is still pending (needs the extension loaded).

### Deviations
- 0b (stub load + work area), 0c (key presses), and the live half of 0d need Scott at the keyboard and a log-out/in. Not run by the agent.

### Tradeoffs
- None.

### Open questions
- None.
