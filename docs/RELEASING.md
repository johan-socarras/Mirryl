# Releasing Mirryl

Mirryl looks for new versions on this repository's releases (Settings ›
Updates) and installs one only when the person asks. It installs a package
only if its signature checks out against the public key built into the app
(`app/src-tauri/src/update/update-key.pub`), and the signature binds the
package to its version. So every release needs, next to each package, a
`.sig` made with the private key, which never leaves the maintainer's
computer. A release without them is still shown in the app, with a link to
its page, but it cannot be installed from the app, and nobody can go back to
it from a newer version.

## Once

- The private key is `%USERPROFILE%\Mirryl-keys\mirryl-update.key`. Keep a
  copy somewhere safe and offline. Losing it means the installed copies can
  no longer update themselves: they would need a new version installed by
  hand, with a new key.
- Build the signing tool (it is its own crate, so it never ships in the
  installer):

  ```powershell
  cargo build --release --manifest-path app/update-sign/Cargo.toml
  ```

  `mirryl-sign` lands in `$env:CARGO_TARGET_DIR\release` (or
  `app/update-sign/target/release`).
- The label the rollback reports ask for: `gh label create rollback
  --description "Someone went back to an older version"`.

## Every release

1. **Version.** Raise it in `app/src-tauri/tauri.conf.json` and
   `app/src-tauri/Cargo.toml`.
2. **Data.** If this version changes the saved settings so that the version
   before it could no longer read them (renamed or removed fields; adding a
   field with `#[serde(default)]` is fine), raise `DATA_VERSION` in
   `app/src-tauri/src/update/mod.rs`. Going back from it will then put the
   settings back as they were before the update, and say so.
3. **Notes.** Write `release-notes-<version>.md` (see below).
4. **Build** the installer on Windows and the `.deb` on Linux, as in
   [BUILD.md](BUILD.md).
5. **Sign** both, with the names they were built with:

   ```powershell
   mirryl-sign sign Mirryl_1.2.1_x64-setup.exe Mirryl_1.2.1_amd64.deb
   mirryl-sign verify Mirryl_1.2.1_x64-setup.exe Mirryl_1.2.1_amd64.deb
   ```

   `sign` reads the version from the file name, writes `<file>.sig` next to
   each, and refuses a key that is not the one built into the app. Sign the
   exact files you upload: a file rebuilt after signing no longer matches.
6. **Publish** the four files under the tag `v<version>`:

   ```powershell
   gh release create v1.2.1 --title "Mirryl 1.2.1" --notes-file release-notes-1.2.1.md `
     Mirryl_1.2.1_x64-setup.exe Mirryl_1.2.1_x64-setup.exe.sig `
     Mirryl_1.2.1_amd64.deb Mirryl_1.2.1_amd64.deb.sig
   ```

   Not a draft and not a prerelease: the app ignores both.
7. **Check** on a PC with the version before: Settings › Updates › Check now
   shows the dialog with the notes, and Update now installs it and opens it
   again. Then Settings › Updates › Go back returns to the version before.

Never delete a release or its `.sig` files: going back downloads the older
installer from its release when it was not kept on the PC.

## Release notes the dialog can read

The dialog shows the first lines of the notes, before any heading, and then
three sections, found by their headings:

```markdown
Mirryl 1.2.1 fixes the crash when two phones connect at once.

### Fixed
- The app no longer closes when two phones connect at the same moment.
- Mirrors of a phone in landscape keep their size after a reconnect.

### Changed
- The Apps screen opens on the Installed filter.

### Added
- Settings › Updates: Mirryl tells you about new versions and can go back.

## Install
...
```

- Headings: `Fixed`, `Changed` and `Added` (any level, `##` or `###`). Also
  read: `Security` with Fixed; `Removed` and `Deprecated` with Changed; `New`
  and "What's new" with Added. Any other section, such as Install, is not
  shown in the dialog: it stays on the release page.
- One item per `- ` line, written for the person using Mirryl: what they
  will notice, not how it was done. A long item can go on over the next line.
- Plain text. Links keep only their text; bold and code marks are dropped;
  code blocks, images and tables are not shown.
- At most 40 items per section and 400 characters per item.
