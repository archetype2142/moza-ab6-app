# Trim for Windows

The MOZA AB6 + MHG plugged straight into the PC that runs Microsoft Flight Simulator 2024. There's no PC Viewer
relay and no vJoy. MSFS reads the stick itself as an ordinary joystick, and Trim drives the base's motors from
the sim.

This is the Windows counterpart of the Mac app at the root of this repo. Its force model is a port of
`Sources/Fly/FlightSim.swift` (the live MSFS path), `Sources/Model+Hold.swift` (the mixer) and
`Sources/Fly/AircraftFeel.swift`. Its force reports are a port of `Sources/Device/ForceFeedback.swift`.

## Step 1 (this build): force and stick

- **Force from MSFS.** Weight with airspeed and G, stall buffet, turbulence bumps, the runway, the engine, gear
  and flaps, and the touchdown thump.
- **Autopilot.** It moves the stick to where it has the surfaces. Grab the stick to take over.
- **Per-aircraft profiles.** Picked from the aircraft's title. Any other aircraft gets a class profile from the
  sim's engine type (piston, turboprop or jet). You can pick one by hand and tune it, and Trim remembers your
  tuning per profile.
- **A small window.** It shows the base, MSFS and force status, the stick and the push, strength, and the
  profile picker with its feel sliders.
- **Ctrl+.** stops all force from anywhere, including inside MSFS. So does the Stop button. Resume brings
  force back gently.

## Build

In MSYS2 UCRT64, with Rust installed:

    cd windows
    cargo build --release

The app is `target/release/trim.exe`. It needs SimConnect.dll, and looks for it:
- next to trim.exe
- in `%LOCALAPPDATA%\pc-waker\` (the remote-desk agent's copy)
- in the MSFS SDK folders
- on the DLL search path

## Run

1. Plug the AB6 into the PC.
2. Make sure MOZA Cockpit is closed, so only one program drives the force.
3. Start `trim.exe`. The window opens as an Edge app window at http://127.0.0.1:47620/. Starting `trim.exe`
   again just reopens the window.
4. In MSFS, go to Controls → MOZA AB6 and bind the stick's axes and buttons there. Trim doesn't touch MSFS
   bindings.
5. Fly. Force ramps in once MSFS is in a flight, and fades out in the menus or when paused.

Files:
- Log: `%LOCALAPPDATA%\Trim\trim.log`
- What makes up the force, once a second while flying: `%LOCALAPPDATA%\Trim\msfs-force.txt`
- Settings: `%APPDATA%\Trim\settings.json`

## Safety (the Mac app's rules)

- **Forces ramp in and never jolt.** Force comes in over 0.8 s and out over 0.25 s. Each part is capped, and the
  total stays at 0.9 or below. A stick swinging back and forth fast cuts force for 10 s (the shake guard).
- **One stop everywhere.** Ctrl+. and the Stop button stop every effect at once. Quitting and crashes stop
  force too.
- **The stream effects expire.** They run 3 s at a time and Trim refreshes them every second. If Trim is
  killed or hangs, the base lets go within 3 s by itself. The Mac app runs them without end instead.
- **No PID Device Control 0x02.** It turns off the base's actuators, and its own centring spring with them.
- **No serial yet.** This step writes nothing on the serial port. The serial rules (never group 0x20
  subcommand 15, never 0x82 or 0xC1, no guessed commands) will apply when the Force page arrives.

## Next

2. Flight deck and EFB: map, PFD, panel and EFB, served from the same page, so it can also be opened on the
   Mac or iPad over the LAN.
3. Buttons and lights.
4. Base settings (the Force page).

## DCS World

With the base plugged into this PC, DCS drives the force itself through DirectInput. While `DCS.exe` runs, Trim hands the base over:
- It stops and frees only its own three effects, then sends nothing to the base: no reset and no stop-all, so DCS's force is never cut.
- When DCS exits, Trim clears the base's effects once and ramps its own force back in.
- Ctrl+. still stops all force while DCS runs, DCS's included.

Trim also reads DCS telemetry on UDP 127.0.0.1:47619 and shows the aircraft, speed and G. The data comes from the single `Export.lua` that remote-desk installs, which also sends it to 47618 for the base-on-Mac path. The packet format is in `docs/dcs-contract.md`.
