# Dirt Town Sync

Share your Dirt Town worlds with your crew. In Dirt Town multiplayer only the host keeps the world; Dirt Town Sync sends it to everyone else, so whoever played last hands the world on and anyone can host it next time. It also keeps every world findable on your PC and lets you play earlier versions again.

Dirt Town Sync is not made by the makers of Dirt Town.

**Status:** v0.1, Windows. Your crew's worlds live in a small Cloudflare Worker in the crew creator's own free Cloudflare account; friends need no account. Linux and Steam Deck, cloud drives (OneDrive, Dropbox, Google Drive) and an installer are planned.

## How it works

- The app reads the game's log and save files and never changes the game.
- It writes a world into the game's saves folder only as a new save, never over an existing one, and only when the game is closed or in its main menu.
- When someone opens a shared world, the others see that they are playing. If their PC stops responding, anyone can take over after two minutes.
- If two people played separate copies, both versions are kept and the crew chooses.

## Building

Requirements on Windows: Rust (stable, MSVC), the Visual Studio C++ build tools, Node.js.

```
cd app/ui && npm install && npm run build && cd ../..
cargo build -p dirttown-sync --release --features custom-protocol
```

The app is `target/release/dirttown-sync.exe`. Tests: `cargo test --workspace`; the crew Worker's tests: `cd worker && npm install && npm test`.

## Layout

| Folder | What |
|---|---|
| `crates/api` | Shared contract: crew storage, storage kinds, the window's data and actions |
| `crates/core` | Engine: game reader, worlds and saves, sync rules, folder crews |
| `crates/store-cloudflare` | Cloudflare connector: sets up the crew Worker and talks to it |
| `worker` | The crew Worker (JavaScript, one Durable Object) |
| `app` | Tauri window (`src-tauri`) and screens (`ui`, Svelte) |
| `docs` | Design record, specification and its amendments |
