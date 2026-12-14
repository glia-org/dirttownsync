# Releasing Dirt Town Sync

How a new version reaches the crew's PCs, and how the signing key is kept.

## How updates reach the app

- Each release is a GitHub **pre-release** with the Windows installer attached (`DirtTownSync_<version>_x64-setup.exe`) and a `SHA256SUMS` file.
- The app asks one file for the newest version: `updates/latest.json` on `main`
  (`https://raw.githubusercontent.com/glia-org/dirttownsync/main/updates/latest.json`). It is a file in the repository because GitHub's "latest release" address skips pre-releases. It names the version, the installer's address and the installer's signature.
- The app checks at start and every 6 hours, downloads a newer installer in the background, and checks its signature against the public key built into the app. A download that does not verify is thrown away.
- Settings → Updates picks what happens next: *Automatic* installs at the next start (or at once with "Restart now"), *Tell me only* waits for "Restart now", *Off* never checks. Nothing is installed while the game has a shared world open or while a world is being sent or received.
- The code is in `app/src-tauri/src/updates.rs` (decisions and tests) and `app/ui/src/components/Settings.svelte`, `Bars.svelte` (screens). Set `DTS_NO_UPDATES=1` to keep a copy from ever updating itself; debug builds and the mock backend never check.

## The signing key

The installer is signed with a key pair made once with the Tauri CLI. The app carries the **public** key (`plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json`) and accepts only installers signed with the matching **private** key.

| File | What | Where |
|---|---|---|
| `dirttown-sync.key` | private key, no password | `%USERPROFILE%\.tauri\dirttown-sync.key` (in WSL: the same file under `/mnt/c/Users/<your Windows user>/`) |
| `dirttown-sync.key.pub` | public key | next to it; its content is `pubkey` in `tauri.conf.json` |

- **Back the private key up in the password manager** (a secure note holding the file's content). It lives on one PC only.
- **Losing it means installed apps can never update again.** Without the private key nobody can sign an installer that the installed apps accept; every crew member would have to install a new build by hand, and that build would carry a new public key.
- **Leaking it means anyone can send installers to the crew's PCs.** If it leaks: make a new pair, ship a release signed with the *old* key that carries the *new* public key, then retire the old key.
- It is never committed, never pasted into a chat, never printed. `eng/release.sh` hands the Tauri CLI the *path* (`TAURI_SIGNING_PRIVATE_KEY`, with `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` empty) and only checks that the file exists.
- Making the pair (once, in a terminal, not in a session that could echo the key):
  `app\ui\node_modules\.bin\tauri.cmd signer generate -w %USERPROFILE%\.tauri\dirttown-sync.key -p ""`
  then paste the content of `dirttown-sync.key.pub` (one line) into `plugins.updater.pubkey` in `tauri.conf.json` and commit it. Apps built before the key was in the file cannot update; the first release that carries it is installed by hand.

## Making a release

1. Pick the version (`0.2.0`). Raise it in **both** `app/src-tauri/tauri.conf.json` (`version`) and `Cargo.toml` (`[workspace.package] version`), commit, and push `main`.
2. In WSL, in the repository, with the game and Escape from Tarkov out of the way:

   ```
   eng/release.sh 0.2.0 --notes "What changed, in a sentence."
   ```

   It refuses to go on when: the Sentry DSN is missing (the untracked `eng/sentry.dsn`, one line, or `DTS_SENTRY_DSN`; it is checked to be an `https://…@….de.sentry.io/…` address and never printed), the key or its `.pub` is missing, the public key in `tauri.conf.json` is not the key's `.pub` (or is still the placeholder), the two version numbers differ from the one you gave, tracked files have uncommitted changes, `HEAD` is not pushed, or the tag exists. Then it builds the UI and the signed installer into its own folder (`target-release`, so a running app does not lock it), copies the installer as `DirtTownSync_0.2.0_x64-setup.exe` into `target-release\out\0.2.0\` with its `.sig` and `SHA256SUMS`, writes `updates/latest.json`, checks that the app holds no path under the user folder and does hold the DSN, and checks two things with the same code the app uses: the updater reads that `latest.json`, and the installer's signature verifies with the app's public key.
3. It prints two commands. Run them **in this order**, because the feed must only name an installer that can already be downloaded:
   - `gh release create v0.2.0 … --prerelease …` publishes the pre-release with the installer and the checksums.
   - `git add updates/latest.json && git commit … && git push origin main` publishes the feed. From now on the crew's apps find the version within 6 hours.
4. Optional: install it on a PC that runs an older version and watch Settings → Updates.

Never edit `updates/latest.json` by hand; the signature in it belongs to exactly one installer file. Withdrawing a bad release: revert the commit of `updates/latest.json` (apps that already downloaded it keep it until their next start; they install it unless it fails its signature check).

## Testing the script without the real key

`eng/release.sh <made-up version> --dry-run` builds a signed installer for any version without touching the repository or the tag. Give it a throwaway key (make one with `tauri signer generate` in a temp folder) in `DTS_KEY_FILE` and its public key's content in `DTS_VERIFY_PUBKEY`; the result lands in `target-release\out\<version>\` (or the folder named by `DTS_TARGET`), `latest.json` included.
