# Trim for Windows

The MOZA AB6 + MHG plugged straight into the PC that runs Microsoft Flight Simulator 2024. There's no PC Viewer
relay and no vJoy. MSFS reads the stick itself as an ordinary joystick, and Trim drives the base's motors from
the sim.

This is the Windows counterpart of the Mac app at the root of this repo. Its force model is a port of
`Sources/Fly/FlightSim.swift` (the live MSFS path), `Sources/Model+Hold.swift` (the mixer) and
`Sources/Fly/AircraftFeel.swift`. Its force reports are a port of `Sources/Device/ForceFeedback.swift`.

## What's in it

Everything below is built. None of it has been tried with the base plugged in yet.

### Force and stick

- **Force from MSFS.** Weight with airspeed and G, stall buffet, turbulence bumps, the runway, the engine, gear
  and flaps, and the touchdown thump.
- **Autopilot.** It moves the stick to where it has the surfaces. Grab the stick to take over.
- **Per-aircraft profiles.** Picked from the aircraft's title. Any other aircraft gets a class profile from the
  sim's engine type (piston, turboprop or jet). You can pick one by hand and tune it, and Trim remembers your
  tuning per profile.
- **A small window.** It shows the base, MSFS and force status, the stick and the push, strength, and the
  profile picker with its feel sliders.
- **Ctrl+.** stops all force from anywhere, including inside MSFS. So does the Stop button. Both also close
  the base's own force output (its force gate), like the Mac's emergency stop. Resume reopens it and brings
  force back gently.

### The window's pages

The window follows the Mac app's main window: the same dark palette, a sidebar of pages (Ctrl+1 to Ctrl+5),
the device status under it, and a toolbar with Stop force / Resume force.

- **Live:** the stick's position with a short trail, each axis as a meter (roll, pitch, twist, thumbstick,
  Z, slider, dial), and a rack of every button. The rack switches between a picture of the stick (front,
  side and base) and a list.
- **Buttons:** every button as a strip, and an inspector to name it and bind it to a joystick button (left
  alone), a key, a mouse click or a sim event. A teach pass learns which stick button each control on the
  picture is. MSFS still sees every button, so bind here only what MSFS can't do.
- **Force:** stick feel (strength and the aircraft profile's feel), the limits the base keeps in itself
  (maximum torque, spring, damper, inertia, friction, roll and pitch strength, adaptive centring), game and
  trim effects, and calibration (only when you click it, after a confirm). A plot shows the push right now.
- **Lights:** the eight base buttons' colours, press lights (lit while held, or switching each press), the
  two rows' effect and brightness, the grip's status light and TGL button, and an autopilot light.
- **MSFS / DCS:** follows the sim that's running. It holds the flight deck, the autopilot settings, the
  aircraft profile and the knobs that shape force from the sim.

### Flight deck (http://127.0.0.1:47620/deck, or the Flight deck button)

A glass cockpit for a second screen, ported from the Mac's Deck views:
- **Along the top:** radios, transponder, ground speed and track, fuel time, and destination time.
- **Under it:** the autopilot's modes, and cautions (stall, overspeed, pull up, sink rate, gear, low fuel,
  parking brake, AP off).
- **The main display:** a moving map (route, the active leg, trail, nearby airports, track or north up), a
  PFD, a start-up panel (auto start, magnetos and mixture on piston aircraft, fuel pump, electrical, lights),
  and the EFB.
- **The EFB:** fuel and load you can set, weather and QNH, airports with runways, wind components and COM1
  frequencies, performance (V-speeds, endurance, 3° descent, glide range), a checklist for the aircraft, and
  notes with a timer.
- **The side column:** attitude, compass, an engine table (one column per engine on twins and quads) and
  systems.
- **Along the bottom:** the autopilot controller with HDG, ALT, VS and SPD knobs (click, or scroll the value;
  Shift for big steps).

What the deck and panel show follows the aircraft: piston-only controls, gear only on retractable aircraft,
and the checklist and glide ratio for the profile.

## Build

In MSYS2 UCRT64, with Rust installed:

    cd windows
    cargo build --release

The app is `target/release/trim.exe`. It is the window and the key presses only: the base, the force, the sims,
buttons, lights and settings are trim-core (`../core`, shared with the Mac app), built in by Cargo. From macOS it
cross-builds with `cargo build --target x86_64-pc-windows-gnu` (mingw-w64 installed). It needs SimConnect.dll, and looks for it:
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
- Settings: `%APPDATA%\Trim\core\settings.json` (trim-core's). The first start imports the older
  `%APPDATA%\Trim\settings.json` once and leaves it in place.
- `TRIM_FAKE_BASE=1` runs on a fake base with no sim link and separate settings, for trying the window.

## Safety (the Mac app's rules)

- **Forces ramp in and never jolt.** Force comes in over 0.8 s and out over 0.25 s. Each part is capped, and the
  total stays at 0.9 or below. A stick swinging back and forth fast cuts force for 10 s (the shake guard).
- **One stop everywhere.** Ctrl+. and the Stop button stop every effect at once. Quitting and crashes stop
  force too.
- **The stream effects expire.** They run 3 s at a time and Trim refreshes them every second. If Trim is
  killed or hangs, the base lets go within 3 s by itself. The Mac app runs them without end instead.
- **No PID Device Control 0x02.** It turns off the base's actuators, and its own centring spring with them.
- **Serial: only documented commands.** trim-base (`core/trim-base`) checks every frame just before it goes on the wire. It
  never sends group 0x20 subcommand 15, never writes 0x82 or 0xC1, and sends nothing outside the
  documented settings, lights and calibration start. A setting that shapes force goes in with the force
  gate closed, is read back, and then the gate returns to how it was.
- **The gate has no slider.** Only Stop and Resume open and close it.

## To try with the base plugged in

1. Base page: the port opens, and the values match MOZA Cockpit's.
2. Ctrl+.: the stick goes loose, the log says `force: stopped`, and the Base page shows the force output
   closed. Resume ramps the force back in.
3. In flight: force ramps in with no jolt. Hold a steady pull and feel for a 1 Hz pulse, because the stream
   is refreshed every second. With the autopilot on, the stick moves the right way.
4. Lights: a colour change, a press light, and the autopilot light.
5. Learn the base buttons, then bind one to a key and check it in a text editor.
6. Flight deck: the map follows, and the autopilot knobs and EFB fuel settings take effect in MSFS.

The deck is on 127.0.0.1 only, for now. Opening it on the Mac or iPad over the LAN is a later step.

## DCS World

With the base plugged into this PC, DCS drives the force itself through DirectInput. While `DCS.exe` runs, Trim hands the base over:
- It stops and frees only its own three effects, then sends nothing to the base: no reset and no stop-all, so DCS's force is never cut.
- When DCS exits, Trim clears the base's effects once and ramps its own force back in.
- Ctrl+. still stops all force while DCS runs, DCS's included.

Trim also reads DCS telemetry on UDP 127.0.0.1:47619 and shows the aircraft, speed and G. The data comes from the single `Export.lua` that remote-desk installs, which also sends it to 47618 for the base-on-Mac path. The packet format is in `docs/dcs-contract.md`.
