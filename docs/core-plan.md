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

### trim-feel (the heart; pure functions, deterministic)
```rust
pub struct FeelInput { pub t: f64, pub dt: f64, pub stick: [f64;2] /* -1..1, +right, +back, travel-shaped */,
    pub stick_raw: [f64;2], pub sim: Option<SimData>, pub sim_fresh: bool, pub settings: FeelSettings,
    pub profile: SimFeel, pub trim_point: [f64;2], pub force_on: bool, pub halted: bool,
    pub connected: bool, pub feel_sim: bool, pub ap_moves_stick: bool, pub demo: Option<DemoInput> }
pub struct FeelOutput { pub stream: [f64;2] /* -1..1 before strength */, pub hold: [f64;2] /* base torque units */,
    pub streaming: bool, pub end_stream: bool, pub force_now: [f64;2], pub sim_force: Option<[f64;2]>,
    pub dcs: Option<[f64;2]>, pub parts: Parts, pub notes: Vec<Note>, pub shake_guard: bool, pub status: Status }
pub struct Feel { /* all filter and phase state, the DcsFfb, the shake guard */ }
impl Feel { pub fn new(seed: u64) -> Self; pub fn tick(&mut self, i: &FeelInput) -> FeelOutput;
    pub fn apply_ffb(&mut self, now: f64, op: &FfbOp) /* each DCS line as it arrives, same clock as t */;
    pub fn flight_step(&mut self, i: &FeelInput); pub fn hold_step(&mut self, i: &FeelInput) -> FeelOutput /* tick's halves */ }
pub fn magnitudes(stream: V2, hold: V2, strength: f64) -> StreamMagnitudes /* ForceFeedback.stream()'s split */
```
- (Changed by core-feel, 2026-12-20: `dcs_ffb` is gone: `Feel` owns the `DcsFfb`, because DCS's damper, inertia and
  friction need the stick's speed and acceleration that only the mixer knows; feed it with `apply_ffb`. Added
  `connected`, `feel_sim`, `ap_moves_stick` (the Swift reads them in the same tick) and `demo` (a Swift demo's state:
  its force goes through the same `forces()`). Notes ask trim-core to act: `WantForceOn`, `AircraftTitle(title)` (pick
  the profile), `TookControl`, `ShakeGuard`, `DemoStopped`, `Live(bool)`.)
- Port **from Swift**, the newer source: `Fly/FlightSim.swift` (live branch, liveEffects, followAutopilot, forces),
  `Model+Hold.swift` (trim hold, shake guard), `Model+Travel.swift`, `Fly/DCSForce.swift`, `Fly/AircraftFeel.swift`
  (profiles). The demos' own flight model (`fly`, World3D) stays in Swift for now; only the live path moves.
- Randomness (runway, engine roughness) comes from a seeded RNG, so replays are exact.
- DCS FFB synthesis keeps its own small state machine (`DcsFfb`) fed `FfbOp`s, queried by `tick`.
- `TravelLimits::shape` and the `TravelProbe` finder (a pure state machine trim-core drives) live here too.
- Trim's own MSFS effects, beyond the Swift (core-feel, 2026-12-20, after comparing MOZA Cockpit's MSFS feel; live
  MSFS only, never DCS). `SimFeel` knobs `trimPitch`, `trimRoll`, `droop`, `shaker`, `brakes`, `shimmy`, `rateDamping`
  (missing = 0 = off; the built-in profiles and `profile::CLASSES` set them). `FeelInput::trim_follow` ("Stick follows
  sim trim", with `trim_follow_ratio`: 1 = 1:1 with the trim in full-travel units, the default) moves the live spring's and the hold's centre with the sim's trim; the autopilot flying the stick wins over it; a pause glides it home; `FeelOutput::stick_centre` is that
  centre, and the stick sender must send `stick − stick_centre`, or the sim counts the trim twice. Parts `controls`
  (droop, rate damping), `shaker`, `wheels` (brake shudder, shimmy). Signs of trim and body rates are assumed
  (`flight::TRIM_SIGN`, `RATE_SIGN`) until checked in MSFS.
- Then (after the full MOZA comparison): more SimFeel knobs, all 0 = off when missing: `shakerAoa`/`shakerHz`,
  `onsetAoa`/`stallAoa` (when the sim gives no stall AoA: DCS), `rotor` (helicopters: translational lift, vortex ring
  state, blade slap), `propDiameter` (prop wash from PROP THRUST), `transonic`/`transonicMach`, `weapons` (DCS
  release/countermeasure kicks, the gun when DCS's FFB doesn't carry it). `FeelInput::options: FeelOptions`
  (`dyn_pressure` on, `travel_shrink` off). SimData's `state` other than flying ends live at once. Per-leg touchdowns
  from CONTACT POINT COMPRESSION replace the single thump when present; spoiler/speedbrake and canopy buffet. New
  profile `su25`. Parts `rotor`, `aero`.
- `FeelOutput::sources: Sources` (fixed, 11 × V2) for a live force graph: spring, hold, dcs, stall (buffet + shaker),
  ground, engine, aero, weapons, rotor, turbulence, other (a replay's recorded force). `stream + hold ==
  sources.total() × envelope`; the effects' ±0.25 and the sim force's ±0.9 clamps scale the sources under them per
  axis; the sender scales all but `hold` by Strength.
- Runway texture: with `contact_compress_0..2`, each leg's compression high-passed (~0.12 s) is its bump (pushed like
  that leg's touchdown); their RMS (smoothed ~0.3 s) over `ROUGH_REF` (0.01) makes the rumble up to 3× and fades the
  paving seams (grass has none). Without per-leg data, or with steady compression, exactly the old model.
- Synthetic goldens `effect-*.jsonl` pin each of Trim's own effects (shaker, brakes, shimmy, prop wash, transonic,
  spoilers/canopy, per-leg touchdown + grass, rotor, weapon kicks). The four older recordings are kept as they are
  (profiles without the new knobs).

### trim-base (all writes to the base go through here)
```rust
pub trait StickInput { fn state(&self) -> StickState; fn reports_per_sec(&self) -> u32 }
pub struct Base { … } // opens HID (hidapi) + serial (serialport)
impl Base { pub fn open() -> Result<Base>; pub fn stream(&self, roll_pitch: [f64;2], hold: [f64;2], strength: f64);
  pub fn stop_all(&self); pub fn get(&self, p: BaseParam) -> Option<i32>; pub fn set(&self, p: BaseParam, v: i32) -> Result<()>;
  pub fn led(&self, …); pub fn grip_light(&self, …); pub fn read_travel_settings(&self) -> TravelSettings }
```
- Port `Sources/Device/*` (HID PID reports, stream of three constant effects, effect recovery, Device Reset once per
  launch, serial framing and checksum, settings, LEDs, grip lights) and reconcile with `windows/src/{hid,ffb,serial,base}.rs`.
- **Safety blocklist, enforced in one function every serial write passes through:** never group 0x20 subcommand 15;
  never write 0x82 or 0xC1 (calibration); never Device Control 0x02 (actuators off); only BaseParams and LED/grip
  commands listed in docs/moza-protocol.md, with their documented widths and ranges; writes are read back. Unit tests
  prove each blocked frame is refused.
- HID PID layouts only from the AB6's own descriptor (docs/moza-protocol.md); no guessed reports.

### trim-sims / trim-link
- `trim-sims::msfs` (cfg windows): SimConnect → SimData, from `remote-desk/host/src/sim_win.rs` and `windows/src/sim.rs`.
  `trim-sims::dcs`: UDP listener for the Export.lua packet (docs/dcs-contract.md §1).
- `trim-link::{Local, Remote}` both implement `Link { fn poll(&mut self) -> Vec<Message>; fn send(&mut self, m: Message) }`.
  Remote binds today's 47615/47617 and sends to 47616.
- As built: `trim-sims::Sim { poll, event }`, `trim_sims::all()` (DCS on 47619, plus MSFS on Windows),
  `set_joy`, `set_logger`. `trim_link::Ingest` does SimLink.swift's duplicate drop (session/seq) and route keeping
  for both links, so `poll` hands out ready-to-use telemetry. `Remote::bind_ports(RemotePorts{..})` is for tests.

### trim-core
- Owns the loop: ~1 kHz HID read thread, the feel tick at the HID rate capped to ~250 Hz, the link, a settings store
  (JSON in the platform's app-support folder; migrates the Mac app's UserDefaults keys once), bindings and light
  engines, the force log (`msfs-force.txt` lines as today), and every command a screen can give.
- UI API: `snapshot() -> Snapshot` (everything a screen draws, cheap to copy, polled at 30–60 Hz) and
  `command(Command)`. UniFFI exports both for Swift.
- As built (core-app, 2026-12-20; these widen the contract above):
  - `Core::new(CoreConfig, Arc<dyn Host>)`. `CoreConfig { data_dir, log_dir, fake_base, link: LinkKind, mac_defaults_json,
    windows_settings_json, handed_over }`. `LinkKind::{Remote, Local, Off}`: Off opens no ports at all (test builds,
    `TRIM_FAKE_BASE=1`). `fake_base` never opens HID or serial. Each app's old settings are imported once, when
    there is no `settings.json` yet: the Mac's UserDefaults keys (`settings::MAC_KEYS`) or Windows' old settings.json.
  - `config() -> Config` beside `snapshot()`: what the user set, re-read when `Snapshot.config_rev` changes, so the
    60 Hz snapshot stays small. `shutdown()` stops force and the loop.
  - `Host` (foreign trait): `key(code, mods, down)` and `mouse(MouseAction, down)`. The core decides when; the app's
    OS does it (CGEvent on the Mac, SendInput on Windows). The menu bar and the frontmost-app watch stay in the app,
    which reports the frontmost app with `Command::FrontmostApp`.
  - `Command::DemoForce { demo: Option<DemoState> }`: the Practice demo's state (speed, G, AoA, stall, turbulence,
    gust, jolt, afterburner, guns, ghost target) each tick, None when it stops. trim-core numbers the runs and feeds
    trim-feel's `DemoInput`; trim-feel makes the force. `Command::Pulse { x, y, ms }` is the Force page's bump.
  - `Command::HandOver { to_game }`: a game drives the base (DCS.exe on Windows). Trim sends nothing and refuses to
    switch force on until it's handed back. `Command::SetInput { key, id }`: a screen's own teach pass (Windows).
  - `Command::SetRecording { on }` and `Snapshot.recording`: the flight recorder, now in trim-core (recorder.rs):
    the same JSONL as Model+Record.swift (`cfg`, `sim`, `ffb`, `tick`; FORMAT.md §1) to `<log dir>/recordings`, one
    tick per feel tick. `cfg` also carries `feelSim`, `apMovesStick` and `connected` (trim-replay's wish list).
  - `mac_defaults()`: the settings as the Swift-only app's UserDefaults keys; the Mac app writes them back a second
    after each change (never in the fake-base copy), so a TRIM_CORE=0 build starts from today's settings. Sim-event
    bindings are left out (that app has none). `tools/check-mac-export.swift` decodes it with that app's own types.
  - "Mini stick acts as a hat" (`thumbhat.rs`, from swift-only 8ec898c, 4-way: the PC's vJoy hat is; `Flag::ThumbAsHat`, `trim.thumbAsHat`, on by
    default): while the base's hat is centred, the stick frame's `h` comes from the mini stick (axes 3/4). Only the
    Remote link sends frames, so it matters on the Mac; on Windows DCS reads the MHG itself and the page has no toggle.
  - "Stick follows sim trim" (`trimfollow.rs`, `Flag::FollowSimTrim`, `trim.followSimTrim`, on by default): the stick
    frame's roll and pitch are sent measured from trim-feel's moved spring centre ([roll, pitch] in stick units, pitch
    + back), rate limited at 2.0/s (trim-feel glides at 1.4) and clamped; centre 0 sends today's bytes. Not while the AP centres the axes.
    The centre is trim-feel's `FeelOutput::stick_centre`; each side is stretched to the full range ((v − c)/(1 ∓ c)),
    so full stick still reaches full deflection. The setting goes to trim-feel as `FeelInput::trim_follow`, and "how much" (0…1,
    default 1 = MOZA's Full; `trim.followSimTrimRatio`, `SetFollowSimTrimRatio`) as `trim_follow_ratio`. The sender
    caps its centre at ±0.9 (the stretch divides by 1 ∓ c). On
    Windows the sims read the MHG directly, so nothing is sent and the trim can't be subtracted there.
  - The aircraft table is trim-feel's (`profile::PROFILES`, `CLASSES`, `OTHER`); `types::SimFeel` carries its 7 MSFS
    knobs (trimPitch, trimRoll, droop, shaker, brakes, shimmy, rateDamping; missing = 0 = off).
  - Force path safety (review of main 2129e94):
    - Input watchdog: `Device::input_age`. No report for 150 ms → trim-feel sees no base (envelope ramps out, stream
      ends); 1 s → the base counts as gone (force off). The HID thread runs under catch_unwind: a panic stops Trim's
      effects (not under DCS), drops the base and starts over.
    - `State.halt` is Stop force's own flag (set first by `halt_force`, cleared only by Resume); the base's gate value
      no longer stands for it, and a base that reopens with its gate open is closed again.
    - `State::force_allowed()` (connected, not handed over, not halted, not calibrating) gates every switch-on: the
      toggle, live MSFS, the DCS relay (trim-feel's `halted` input), the travel finder; `set_force` re-checks after
      enabling, so a Stop force in between wins.
    - Taking the base back from DCS with force on enables it again (Device Reset re-armed by take_back); trim-feel
      ramps it in.
    - Trim follow: a centre that isn't a number is no centre.
  - Motor temperature protection (`thermal.rs`, `Settings.thermal`, `Command::SetThermal`, `Snapshot.thermal`):
    Trim's own stream and hold are scaled, never a write to the base. Full to 45 °C, linear to 50% at 55 °C, held,
    stopped at 60 °C (back below 58); falls at once, rises 0.1/s; a reading over 30 s old while force is on changes
    nothing and says so; under DCS only a warning. Band changes logged; the status line has temp and factor.
  - DCS: `SimView.dcs_export_missing` from the agent's `"sim":{…,"dcs_export_missing":true}` (6 s after the
    last), shown on the Mac's Play page and deck status, and the Windows sidebar, DCS drawer and Play page.
  - `SimView.games_age`: the games list repeats unchanged, so screens judge its freshness by age (the Mac's shelf
    emptied 10 s after the list last changed).
  - Windows: Play page (the Mac's shelf: missing/idle/starting/running/flying, Start sends LAUNCH:<id>, a flight
    starting opens the deck) and Settings page (stick to the PC, mini stick as hat, trim follow and ratio, speed feel
    from air pressure, travel shrink, motor temperature limits, Record this flight). The Mac got the last two
    missing controls: "Speed feel from air pressure" and the limits on the Force page (`trim.thermal*` keys).
  - The no-base log: the first three tries, then once a minute.
  - Live force graph (`trace.rs`, `Core::force_trace()`): 10 s of the force that went out at 30 Hz in fixed rings
    (no allocation in the feel tick) and a breakdown from trim-feel's `FeelOutput::sources` (envelope × thermal
    scaled), which adds up to the force shown. Mac: ForceGraph on the Force page (TimelineView, 30 Hz while shown);
    Windows: GET /trace, polled at 30 Hz only while the Force page is open.
  - `Snapshot.ffb` (trim-base's counters once a second) and `Config.sim_events` (trim-sims' `EVENTS`, now in its
    lib.rs on every platform; `msfs::EVENTS` still works).
  - While handed to a game, trim-core never sends Stop All (it would cut DCS's force); only Stop force does.
  - Inside: `device::Device` is the seam to trim-base (`BaseDevice`) and to `FakeDevice` (tests, fake base).

### trim-replay
- A recording format (JSONL: the Swift-only Mac app's `Sources/Model+Record.swift`, and trim-core's recorder.rs
  on core/app, write `cfg`, `sim`, `ffb` and `tick`
  lines; core/trim-replay/FORMAT.md §1, read by `trim_replay::swift`) written by the Mac app
  today (a small `Record` switch in Swift) and by trim-core later.
- Golden tests: replay a recording through trim-feel and compare each tick's output to what Swift produced, within
  1e-6 for the deterministic parts; for the random parts compare RMS per 1 s window within 5%. (core-feel,
  2026-12-20: 1 s / 5% holds only for the same RNG. Two independent noise sources differ by ~20% per 1 s window, so
  Swift against Rust compares the geometric mean of the 1 s RMS ratios over 5 s within 30%. A Mac recording carries
  FlightSim's whole force, not its parts, and FlightSim runs on its own timer, so the mixer is replayed exactly and
  FlightSim's force statistically: see FORMAT.md §1.)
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
