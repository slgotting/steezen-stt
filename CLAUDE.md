# steezen-stt

## Never rebuild or restart the running app without an explicit deploy command

Steven dictates with this app all day, so it may be recording at any moment. Killing or restarting
it loses whatever he was saying (2026-12-17: about five minutes of dictation).

- Never run `pkill`/`kill` on steezen-stt, relaunch it, or run `cargo build --release` (login autostart
  and `~/bin/steezen-stt` point at `target/release`) unless Steven's message says to deploy.
- A request to change the app, add dictionary entries or fix a bug is not a deploy command.
- Fine without asking: editing code, `cargo test`, a debug build, `steezen-stt correct "<text>"` from an
  existing binary, and editing `~/.config/steezen-stt/settings.json` (it is read only at start).
- After a change: commit, push, then stop and say a deploy is waiting and what it will do.
