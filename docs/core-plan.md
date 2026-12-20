# One Rust core for Trim (plan, 2026-12-20)

Today Trim is two apps: the Mac app in Swift (`Sources/`, ~13.8k lines) and Trim for Windows in Rust (`windows/`,
~4.8k lines), each with its own copy of the force model, the base's protocol and safety rules, the button engine
and the message formats, plus the remote-desk agent and PC Viewer with their own. They have already drifted (the
G-feel, engine and runway work of 2026-12-20 exists only in Swift). This plan replaces all of it with one Rust
core. The apps become screens.

Goal: **every rule lives once.** A change to how the stick feels, what may be written to the base, or a message
format is made in one crate and both apps pick it up on their next build.

## 1. Shape

```
core/                              Cargo workspace in this repo
  trim-proto   messages: SimData, StickFrame, SimEvent, FfbOp, GameList, HostStatus; serde; the JSON wire format
  trim-feel    the force engine: profiles, live MSFS/DCS feel, effects, AP stick, DCS FFB synthesis, trim hold,
               usable travel, shake guard. Pure: no I/O, no clocks, no threads.
  trim-base    the AB6 + MHG: HID input, PID force output, serial settings, lights, the safety blocklist
  trim-sims    the sims on the PC: MSFS (SimConnect, Windows only) and DCS (Export.lua UDP) → trim-proto SimData
  trim-link    transports: Local (sim on this machine, via trim-sims) and Remote (PC Viewer's UDP ports)
  trim-core    the running app minus screens: the input loop, state, settings store, button engine, commands;
               the only crate the UIs talk to. UniFFI bindings for Swift; plain Rust API for Windows.
  trim-replay  recorded flights, golden outputs, and the tests that hold the feel steady
Sources/       Trim for Mac: SwiftUI screens over trim-core (UniFFI, a static lib + generated Swift)
windows/       Trim for Windows: screens over trim-core
```

remote-desk (`host/`, `viewer/`) depends on `trim-proto` and `trim-sims` by git dependency on this repo, so the
agent and PC Viewer speak exactly the core's messages.

How it runs:
- **Base on the PC:** Trim for Windows → trim-core → trim-link::Local → trim-sims reads MSFS/DCS directly. No PC
  Viewer, no vJoy.
- **Base on the Mac:** Trim for Mac → trim-core → trim-link::Remote ← PC Viewer ← the stream ← the PC agent, which
  runs trim-sims. The stick goes back the same way to vJoy.

## 2. The contracts (everyone builds against these; change them only by editing this file first)

### trim-proto
- `SimData`: every field `Sources/Fly/SimLink.swift` reads today, same names, units and sign conventions (MSFS's:
  pitch negative nose up, bank positive left wing down, ft/s², knots, ft/min), plus `source: Source {Msfs, Dcs}`.
  Optional where the sim may not send it.
- Wire format = today's JSON, unchanged, so nothing breaks during the move:
  - telemetry `{"sim":{…},"s":session,"n":seq,"src":"dcs"?}` → 127.0.0.1:47615
  - stick `{"t":"j","a":[8],"b":[4],"h":hat}`, event `{"t":"se","e":name,"v":value}` → 47616
  - DCS FFB lines (docs/dcs-contract.md §2) → 47617
  - games `{"games":[{id,name,installed,running,starting,via}],"s":…}` → 47615
- `decode_packet(&[u8]) -> Vec<Message>` and `encode(&Message) -> Vec<u8>`, with round-trip tests built from real
  captured packets (ask the user's PC session for samples; never invent field names).
- As built (core/proto-link): `SimData` field names are SimLink.swift's property names in snake_case (`stall_aoa`,
  `on_ground`, `ground_kt`…; the wire key is noted on each field). Types and missing-key defaults are **Swift's**,
  not "Option for everything": a plain number reads 0 when missing (`g` reads 1), a flag false, and only the
  fields Swift keeps optional (flight deck, cockpit switches) are `Option`. This keeps the feel port 1:1 with
  Swift. `serde` (de)serializes `SimData` as the wire's `"sim"` object.
- Added 2026-12-20 for trim-feel (beyond SimLink.swift, which ignores them): `brake_left`/`brake_right`
  (`brake_l`/`brake_r`, BRAKE LEFT/RIGHT POSITION, 0–1), `rot_x`/`rot_y`/`rot_z` (ROTATION VELOCITY BODY X/Y/Z,
  deg/s: X pitch, Y yaw, Z roll), `nose_on_ground` (`nose_gnd`, GEAR IS ON GROUND:0, the centre gear). All
  `Option`, raw MSFS values and signs, None when the PC doesn't send them. trim-sims' msfs.rs requests them; the
  remote-desk PC agent (the Mac's source today) doesn't yet. Signs, and what index 0 is on a taildragger, still
  need a live check.
- Added 2026-12-20 from the MOZA comparison, same rules (Option, raw, None when not sent): `dyn_pressure` (`q`,
  psf), `density` (`rho`, kg/m³), `mach`, `mmo`, `rel_wind_x/y/z` (`rw_x/y/z`, ft/s), `elevator_deg`
  (`elev_deg`), `aileron_left_deg`/`aileron_right_deg` (`ail_l_deg`/`ail_r_deg`), `spoiler_handle`/`_left`/`_right`
  (`spoil_h/l/r`, 0–1), `prop_thrust` (`prop_thr`, lbf, engine 1), `prop_rpm`, `contact_compress_0..2`
  (`comp0..2`, 0–1). `brake_l`/`brake_r` now come from BRAKE … POSITION EX1 where the sim has it.
- `state: Option<SimState>` (`"state"`: flying | paused | menu | cinematic | crashed) is what the sim says: the
  Pause_EX1 / Sim / SimStart / SimStop / Crashed / FlightLoaded system events plus IS IN RTC; precedence crashed >
  menu > paused > cinematic > flying. IS AIRCRAFT is sent (`is_ac`) and logged but kept out of the precedence until
  it has been seen reading 1 in a real flight. The agent does not fold `state` into its `menu`/`flying` keys (they
  stay the stillness guess SimLink.swift reads); trim-proto's `menu` adds the state term, and trim-link's `Ingest`
  guards it: menu/paused while clearly flying (IAS > 40 kt, off the ground, body accelerations not all zero) reads
  as flying until it has lasted 1 s (`STATE_GUARD_S`), logged on hold, release and acceptance. The stillness check
  stays because MSFS 2024's career and mission screens can report a running sim. Raw helpers on the wire, not modelled: `rtc`, `is_ac`, `pause` (Pause_EX1's flags).
- `rot_x/y/z` contract (2026-12-20, from the DCS relay's proposal): deg/s signed like the wire's own angles:
  `rot_x` + = nose going down (as `pitch`), `rot_y` + = yawing right (as `hdg`), `rot_z` + = rolling left wing
  down (as `bank`). Whoever produces them flips to match (the agents, not trim-feel). MSFS sends body-axis rates;
  DCS sends body-axis rates too (TrimExport.lua uses LoGetAngularVelocity); each sim's axis/sign mapping still awaits
  its live "rate check".
- Added for DCS (remote-desk 71cc741): `beta` (sideslip, degrees), `speedbrake` (`spdbrk`, 0–1), `canopy` (0–1),
  and the counts `gun_rounds`, `stores`, `chaff`, `flares` (i64). DCS also sends `mach`, `rot_*` and `eng[].n1`.
- One field per quantity across sims: MSFS also sends `canopy` (CANOPY OPEN) and `rotor_rpm` (ROTOR RPM:1; DCS has
  no generic source). The speedbrake is `speedbrake` from DCS and `spoiler_handle` from MSFS (SPOILERS HANDLE
  POSITION, the same lever in most aircraft): kept apart as raw values; trim-feel can take whichever is present.
- Add-on autopilots (2026-12-20): `ap` (`autopilot`) is true if AUTOPILOT MASTER or the matching add-on's own
  AP-engaged L:vars say engaged; the add-on is picked by title words (trim-sims `addon_ap::ADDON_AP`), and the raw
  L:vars are dropped from the packet (an undefined L:var reads 0, so they're only believed with the title). Names
  only from sources we could read: FBW A32NX `A32NX_FMGC_{1,2}_AP_ENGAGED` and `A32NX_AUTOPILOT_ACTIVE`
  (docs.flybywiresim.com systems API); Fenix `I_FCU_AP1/2` and PMDG 737 `ngx_MCP_CMDA/B` (MOZA Cockpit's list, from
  the on-PC survey). None for PMDG 777, iFly, FSLabs, INIBuilds, BBS. `ap_moves_stick: Option<bool>` is false for
  FBW and Fenix (sidesticks don't move with the AP: skip AP follow, keep takeover), true for PMDG 737, None
  otherwise (as before). `ap_src` names the add-on on the wire (not modelled).
- `Message` = `Telemetry{session, seq, sim}` | `HostStatus{text, joy}` | `Games(GameList)` | `Efb(EfbData)` |
  `Nearby(Vec<EfbNearby>)` | `Airport(EfbAirport)` | `Stick(StickFrame)` | `Event(SimEvent)` | `Ffb(FfbLine{op, extra})`.
  One datagram can carry several (an `"efb"` next to `"sim"`; several FFB lines); `encode_packet` puts them back
  together.
- Lossless (decision 2026-12-20, option (a)): every message but `StickFrame` carries `extra: Extra`, the wire
  object as received; `==` ignores it. `encode` writes it back unchanged while the message still decodes the same
  (so decode → encode is byte-identical for the agent's output: the 17 real agent lines are a test), and on a change
  writes the typed fields plus the unknown keys and the received form of unchanged values. Keys are sorted at every
  level, like the agent's serde_json; no `preserve_order` (cargo would unify it into every dependant). Typed
  numbers: FFB values as integers when whole (as ffb_win.rs), everything else as f64 (as sim_win.rs).
- As built: `trim-sims::Sim { poll, event }`, `trim_sims::all()` (DCS on 47619, plus MSFS on Windows),
  `set_joy`, `set_logger`. `trim_link::Ingest` does SimLink.swift's duplicate drop (session/seq) and route keeping
  for both links, so `poll` hands out ready-to-use telemetry. `Remote::bind_ports(RemotePorts{..})` is for tests.

### trim-core
- Owns the loop: ~1 kHz HID read thread, the feel tick at the HID rate capped to ~250 Hz, the link, a settings store
  (JSON in the platform's app-support folder; migrates the Mac app's UserDefaults keys once), bindings and light
  engines, the force log (`msfs-force.txt` lines as today), and every command a screen can give.
- UI API: `snapshot() -> Snapshot` (everything a screen draws, cheap to copy, polled at 30–60 Hz) and
  `command(Command)`. UniFFI exports both for Swift.

### trim-replay
- A recording format (JSONL, one line per tick: t, stick, sim, settings, profile, output) written by the Mac app
  today (a small `Record` switch in Swift) and by trim-core later.
- Golden tests: replay a recording through trim-feel and compare each tick's output to what Swift produced, within
  1e-6 for the deterministic parts; for the random parts compare RMS per 1 s window within 5%.
- Recordings to collect: C172 start, taxi, takeoff, AP turn, landing; F/A-18 high-G turns and high speed; a DCS
  flight with relayed FFB. Synthetic recordings are fine for unit tests but are labelled synthetic and never sent to
  Trim's live ports.

## 3. Who builds what (parallel; each session owns only its folders)

| Session | Owns | Delivers |
|---|---|---|
| core-proto-link | `core/Cargo.toml`, `core/trim-proto`, `core/trim-link`, `core/trim-sims` | the workspace skeleton (first, within the first hour, so others can build), messages, transports, sims |
| core-feel | `core/trim-feel`, `core/trim-replay` | the force engine ported from Swift; the replay harness and golden tests |
| core-base | `core/trim-base` | the device layer with the safety blocklist and its tests |
| core-app | `core/trim-core`, UniFFI, `build.sh` changes, `Sources/` wiring, `windows/` wiring | the running core, the FFI, and both apps switched over |
| recorder (Mac, small) | a `Record` switch in `Sources/` (Model+Record.swift only) | Swift-side recordings for the goldens |

remote-desk adopts trim-proto/trim-sims after core-proto-link lands (the DCS relay session, which knows that code).

Rules for every session:
- Work on your own branch (`core/<name>`) in your own worktree; push the branch (never main). The Trim session
  merges to main after review.
- Build the Mac app only with `DEST=build/out ./build.sh`; never install to ~/Applications or quit the user's Trim.
- Never send anything to 127.0.0.1:47615/47616/47617 while the user flies; never write to the base except through
  trim-base, and never from tests (tests use a fake device).
- Stubs first: each crate's public API compiles on day one with `todo!()` bodies, so dependants build in parallel.
- If a contract above needs to change, change this file in your branch and say so in your report.

## 4. Done

- Both apps run on trim-core; `Sources/Device`, the live parts of `Sources/Fly`, and `windows/src/{feel,force,ffb,hid,serial,sim,dcs}.rs` are gone.
- `cargo test` in `core/` passes, including goldens and the blocklist tests, and builds for aarch64-apple-darwin and
  x86_64-pc-windows-gnu.
- The pc-agent and PC Viewer use trim-proto.
- The user flies the C172 and the F/A-18 in MSFS and a DCS module on both setups and the feel matches the Swift
  version of today.
