# Changelog

What changes in each version of Mirryl. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the versions
follow [Semantic Versioning](https://semver.org/). Each release on GitHub
carries the same notes, with the packages and their SHA-256.

## [1.0.15] - 2026-12-06

### Fixed

- Windows: choosing a folder in Settings › Saved files › Change… now keeps it.
  Before, the folder you picked was dropped.
- Linux: Mirryl can now keep the key that ties your phones to this computer,
  so the setup steps that depend on it work there too.
- A keyboard shortcut set to a single key (like P) never worked, because a
  single key is typed into the phone. Settings now asks for a combination with
  Ctrl or Alt, or a key like F3, and marks any older single-key shortcut.
- Updating no longer leaves the old user guide PDF in Mirryl's folder, and
  uninstalling removes two leftover files it used to miss.
- The phone connection is renewed through a private file only you can read,
  instead of a temporary file with a predictable name.

### Changed

- The license page of the installer now sums the license up correctly: free
  for any use; just don't build a competing product with it.
- The installer's side panel and header show the new icon.
- Game mode, switched off since the first release, is gone, together with its
  W A S D keys.
- A phone with an empty name saves its files in a folder called "unknown".

## [1.0.14] - 2026-12-05

### Added

- **Copy report.** When a mirror can't start, the window offers Copy report.
  It puts a description of the problem on the clipboard and saves it as a text
  file: the phone's make, model and Android version, the Mirryl versions and
  what went wrong. The phone's serial number, IP addresses, the name you gave
  it and the session key are removed first. Nothing is sent.
- **Folder for saved files.** Settings › Saved files lets you choose where
  Mirryl saves copies of apps, apps lists and diagnostic reports.

### Fixed

- Linux: turning the phone sideways now turns the mirror too, instead of
  squeezing a landscape picture into a portrait window.
- Windows with OneDrive: files Mirryl saves now go to your real Documents
  folder, the one File Explorer shows.
- Linux: the theme setting and the Go back dialog no longer talk about Windows.
- A phone that refuses to let the PC control it no longer breaks the mirror:
  the picture keeps going, and a bar at the top says which phone setting to
  turn on.
- Mirrors follow any change in the phone's screen size (a foldable opened or
  closed, a different resolution), not only rotation.

### Changed

- The user guide PDF is no longer part of Mirryl. Everything it described is
  on the screens themselves and in the README.
- The Mirryl app on the phone has the same new icon as the PC app.

## [1.0.13] - 2026-12-04

### Added

- **Updates.** When it opens, and once a day, Mirryl looks for a new version
  on GitHub. If there is one, it shows what it fixes, changes and adds, and
  asks: Update now, Later, or Skip this version. Nothing is downloaded until
  you choose Update now.
- **Go back.** Settings › Updates › Go back puts back the version you had
  before, with your phones and settings, and can open a GitHub issue form
  saying what went wrong, for you to review and send.
- Settings › Updates also has Check now, and a switch to stop looking for new
  versions.

### Changed

- Every installer and Linux package is signed. Mirryl installs a version,
  newer or older, only if its signature checks out.
- Mirryl now connects to the internet for one thing: asking GitHub for new
  versions.
- Linux: Mirryl shows the command that installs the new version, because apt
  needs your password.

## [1.0.12] - 2026-11-24

The first release published from this repository.

### Added

- **Apps.** A screen per phone to see its apps and open, install, block,
  turn off, clear the data of or uninstall them, copy an app's package to the
  PC, or open its page in the phone's Play Store. System apps can be blocked
  but never uninstalled, and the ones the phone needs stay protected.
- **PIN for apps.** An app can ask for a PIN before it opens. The phone keeps
  only a salted hash of the PIN.
- **Several phones at once.** Save what is blocked or protected on one phone as
  a profile and apply it to others, install an app on several phones, and
  export the apps of each phone to a CSV file.
- **Linux.** A `.deb` package for Debian, Ubuntu and their derivatives.
- **One-line install** on Windows and Linux, checked against the SHA-256
  GitHub publishes.
- The phone list on the left, with each mirror in a tab that can become a
  window of its own.
- Reinstall the Mirryl app on a phone from its page, without pairing again.
