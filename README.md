# Trim: MOZA AB6 + MHG flight stick app

Trim drives a MOZA AB6 force-feedback flight base with the MHG grip, and connects it to Microsoft Flight Simulator 2024.

- **The repository root is the macOS app** (Swift and SwiftUI; MOZA's own software is Windows-only):
  - `Sources/`: the app's code
  - `build.sh`: the build script
  - `docs/`: protocol notes
  - `tools/`: helper scripts
- **`windows/`** is the Windows version, being built to run next to MSFS on the same PC, with the base plugged into that PC.

The base's USB, serial and force protocol notes are in `docs/moza-protocol.md`. What the app does and its rules (forces ramp in and never jolt, a stop-all-force key, nothing invented on screen) are in `PRODUCT.md`.

## Building the Mac app

Needs Xcode's command line tools. Run `./build.sh`: it builds Trim.app and installs it to `~/Applications`.
