# DCS World support: the contract between the PC and Trim (2026-12-20)

The user plays DCS World on the Windows PC. The MOZA AB6 + MHG can be on either machine, so DCS has to work both ways:

- **Base on the Mac** (Trim, this repo's macOS app): the PC relays DCS telemetry *and* DCS's own force-feedback effects to the Mac over the remote-desk stream, and Trim plays them on the base.
- **Base on the PC** (Trim for Windows, `windows/`): DCS drives the base's force itself through DirectInput, so Trim for Windows must not drive force while DCS is running. It reads DCS telemetry only for extras (lights, buttons, deck).

Path for base-on-Mac: DCS (`Export.lua`) and vJoy's FFB callback on the PC → remote-desk host agent (`host/`) → the stream's data channel → PC Viewer on the Mac (`viewer/src/stream.rs`) → UDP on 127.0.0.1 → Trim.

## 1. Telemetry: UDP 127.0.0.1:47615 (the port MSFS already uses)

The same JSON packet Trim already parses for MSFS (`Sources/Fly/SimLink.swift`, `SimData.ingest`), with `"src":"dcs"` added at the top level. Use MSFS's keys, units and sign conventions so Trim needs no second parser:

| key | meaning | unit / sign |
|---|---|---|
| `ias`, `tas`, `gs` | speeds | knots |
| `g` | normal load factor | G |
| `aoa` | angle of attack | degrees |
| `pitch` | pitch | degrees, **negative nose up** (MSFS's convention) |
| `bank` | bank | degrees, **positive left wing down** |
| `hdg` | heading, magnetic | degrees |
| `vs` | vertical speed | ft/min |
| `alt`, `agl` | altitude, height above ground | feet |
| `ax`, `ay`, `az` | body accelerations: lateral, vertical, along the nose | ft/s² |
| `gnd` | on the ground | bool |
| `title` | the unit type, from `LoGetSelfData().Name`, e.g. `FA-18C_hornet`, `F-16C_50`, `A-10C_2`, `Ka-50`, `UH-1H` | string |
| `rpm`, `n1`, `thr` | engine 1: piston rpm (0 for jets), turbine N1 %, throttle 0–1 | |
| `gear`, `flaps` | gear position 0–1, flaps 0–1 | |
| `elev`, `ail` | control surface positions, -1…1 (elevator + = trailing edge up), where DCS has them | |
| `stall_aoa` | the type's stall/buffet AoA if known, else omit | degrees |
| `lat`, `lon` | position | degrees |
| `flying` | false while paused or in the menus | bool |

Send at 30–60 Hz while in a cockpit. Omit what DCS doesn't give; Trim treats a missing key as unknown. `Export.lua` must chain any existing exporters (SRS, Tacview, Helios, etc.): keep and call the previous `LuaExportStart`/`LuaExportAfterNextFrame`/`LuaExportStop`.

## 2. DCS's force feedback: UDP 127.0.0.1:47617 (new)

With the base on the Mac, DCS's own FFB goes to the vJoy device (vJoy supports FFB: `FfbRegisterGenCB` in `vJoyInterface.dll`, parsed with the `Ffb_h_*` helpers). The host forwards each **parsed** operation as one JSON line; Trim maps vJoy's effect block ids onto the AB6's own blocks and rebuilds the AB6's HID PID reports itself (the two descriptors don't share a layout, so raw reports are never forwarded).

All magnitudes in DirectInput units (-10000…10000), durations in ms, directions in hundredths of a degree (0–35999, polar, 0 = from north/forward).

```
{"t":"ffb","op":"new","id":3,"type":"constant"}            // type: constant ramp square sine triangle sawup sawdown spring damper inertia friction
{"t":"ffb","op":"effect","id":3,"dur":-1,"gain":255,"dir":9000,"axes":3,"delay":0}   // dur -1 = infinite; axes bit0 X, bit1 Y
{"t":"ffb","op":"constant","id":3,"mag":-4200}
{"t":"ffb","op":"ramp","id":3,"start":0,"end":5000}
{"t":"ffb","op":"periodic","id":3,"mag":3000,"offset":0,"phase":0,"period":50}
{"t":"ffb","op":"condition","id":3,"axis":0,"cp":0,"pos":6000,"neg":6000,"psat":10000,"nsat":10000,"dead":0}
{"t":"ffb","op":"envelope","id":3,"attack":0,"attack_ms":0,"fade":0,"fade_ms":0}
{"t":"ffb","op":"start","id":3,"loops":1}        // also "solo" (stop all others, then start)
{"t":"ffb","op":"stop","id":3}
{"t":"ffb","op":"free","id":3}
{"t":"ffb","op":"device","cmd":"reset"}          // reset | stopall | pause | continue | enable | disable
{"t":"ffb","op":"gain","gain":255}               // device gain 0–255
{"t":"ffb","op":"hb"}                            // heartbeat, every 0.5 s while DCS has the vJoy device
```

Safety, on both ends:
- Trim stops every relayed effect if no `ffb` line arrives for 1.5 s (stream dropped, DCS crashed).
- Trim caps relayed forces with its own strength setting and keeps Stop force / ⌘. working.
- The host never sends Device Control "disable actuators" on as anything but `{"op":"device","cmd":"disable"}`, and Trim ignores that one (on the AB6 it would also switch off the base's own centring spring).

## 3. Who builds what

- **remote-desk** (`host/` on the PC, `viewer/` on the Mac): `Export.lua` + its install, the agent's DCS telemetry → data channel, vJoy FFB capture → data channel, PC Viewer forwarding to 47615 / 47617.
- **Trim for Windows** (`windows/`): detect DCS running, hand force to DCS (no Trim force while DCS owns the device), read the same telemetry for extras.
- **Trim on the Mac** (`Sources/`): accept `"src":"dcs"`, DCS aircraft feel profiles, and the 47617 effect player.
