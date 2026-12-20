# MOZA AB6 + MHG: what Trim talks to

Verified on this Mac (2026-12-19) unless marked *(source)*.

## USB
- VID 0x346E, PID 0x1002 "MOZA AB6 FFB Base" (Gudsen). AB9 = 0x1000 *(source)*.
- Interfaces: CDC-ACM serial (`/dev/cu.usbmodem*`), HID joystick.
- HID input report 0x01, 34 bytes, ~900–960/s: 8 × u16 axes (X roll, Y pitch, Z twist, Rx, Ry, Rz, Slider, Dial), hat in low nibble of byte 17 (8 = centred), 128 button bits from bit 4 of byte 17.
- HID PID force feedback, accepted end to end (create → block load → set effect → set condition → start/stop/free): see `Sources/Device/ForceFeedback.swift`. 80 effect blocks.

## Serial protocol *(source: boxflat, AZOM, Specter242/dcs-linux-vr-ab9, hanusspi/ab9dcs)*
Frame: `7E N group device cmd… value… checksum`; N = len(cmd+values); checksum = (0x0D + sum of all bytes incl. 7E) & 0xFF; values big-endian; any 0x7E in body doubled.
Flight base = device 0x12; GET group 0x1E, SET group 0x1F; replies from 0x21 with group|0x80. SET ack `7E 00 9F 21 4B` (sometimes lost: read back).
Commands (2-byte values 0–100 unless noted): game FFB gain 0x99, max torque 0xA9, overall strength 0xAE, spring 0xAF, damper 0xB0, inertia 0xB1, friction 0xB2, hardware trim 0xC3, follow game trim 0xC9, adaptive centering 0xD0, control mode 0x85 (0 telemetry, 1 DirectInput, 2 composite), force gate 0xDE (1 = force output zero), strength X/Y `CD 00`/`CD 02` (1 byte), rest position `AD 00`/`AD 01` (25–175), HID curve `0F <axis> <idx>`. Status group 0x2B: 04 MCU temp (÷100 °C). Firmware version: group 0x04.
Safety: never send group 0x20 subcommand 15 (locks serial until power cycle); never fuzz; to change force settings close gate 0xDE=1, write, read back, reopen.

## Lights *(source: MOZA Flight SDK param IDs only)*
AB6 panel RGB params 32/348/349/350; MHG grip RGB params 4028, 4048 (probably 2 zones). Raw serial frames for these are not published: capture Cockpit's USB traffic on the Windows PC (USBPcap + Wireshark) while changing colours. Do not reuse racing LED group 0x20 on the flight base.

## Hardware *(source: MOZA manual/spec)*
AB6: ±20° roll, ±17° pitch, 8 RGB buttons + 2 analog sliders on the base. MHG: dual-stage trigger, 5-way switches, hall mini-stick (X/Y), twist Z, RGB.

## This base's settings before Trim changed anything (read 2026-12-19, firmware 1.1.10.2)
control mode 2 (composite) · game FFB gain 100 · max torque 100 · overall strength 70 · spring 50 · damper 30 · inertia 10 · friction 10 · strength X/Y 100/100 · rest position 100/100 · adaptive centering 1 · hardware trim 0 · follow game trim 1 · force gate 0 · calibration status 2 (done).
Writes verified: `7E 03 1F 12 AF 00 32 A0` → ack `7E 00 9F 21 4B`, firmware log "Table 7, Param 15 Written", read-back matches.
Calibration: status readable (0x82); the start command isn't published. Capture it from MOZA Cockpit before adding a Calibrate button.

## Calibration (2026-12-19)
- Travel (0x82): runs by itself at power-on; GET 0x82 → 2 done. Don't write 0x82 or 0xC1: guessed writes left an AB9 with motor errors and wiped calibration (sjensen/ed-moza-ffb incident note).
- Motor/cogging (0xC2): start `7E 03 1F 12 C2 00 00 81` (captured from Cockpit on an AB9, replayed from Linux); GET 0xC2 climbs 0→100 in ~53 s; stick must be free. Not yet verified on an AB6. This AB6 reads 0 before any run.
- Force gate 0xDE: verified on this AB6 (1 = no force, 0 = normal).
- PID force: polar constant force moves roll only, angle = where the force comes from (90° pushes left); a constant force on the Y axis alone moves pitch (+ = forward). Never send Device Control 0x02 (disable actuators): it switched the actuators off (PID state bit 1 cleared) until 0x01.

## Devices on the AB6's bus (read 2026-12-19, identity reads only)
- 0x12 (also answers at 0x10): model `BA2 # MOT-1-V01`, hardware `AS23-BA2-HW BM-C`, firmware 01 01 0a 02. Rejects group 64: "Unexpected main_cmd: 64".
- 0x13: the grip. Model `J03`, hardware `AS23-J03-HW YS-C1`, firmware 01 01 08 01. Rejects groups 30 and 64 with "Stick Error Cmd: [main_cmd: N]" (and an empty group|0x80 reply).
- 0x14–0x1E: silent.
- Group 0x1E scan of 0x12: 132 ids, saved in docs/scans and in Trim (UserDefaults trim.settingsSnapshot); no colour-like values.
- The base logs "thumbZ sensor disconnect" now and then (no Z on the MHG) and a heartbeat "device connected: stick_reg".

## MOZA's own command table (MOZA_SDK 1.0.0.6, MOZA_SDK.dll embeds JSON: name, requestCmdIds = [group, cmd…], widths, conditions on productType/appVersion)
Extract with the scratch tool `sdktools/extract.py` (4 tables, ~6400 commands). The AB6 is productType BA2, the MHG grip J03 (device 0x13).
Verified on this AB6 (2026-12-19), write + read-back:
- Base button LEDs: GET `1E [102, strip, led]` → `66 strip led r g b`; SET `1F [102, strip, led, r, g, b]`. 2 strips × 8 LEDs, 2 LEDs per button; strip 1 LEDs 1–2 = button 4 … 7–8 = button 1; strip 2 LEDs 1–2 = button 8 … 7–8 = button 5. led 0 = whole strip. (255,255,255) looks pink.
- Grip lights (dev 0x13): GET group 50 / SET group 51, `[cmd, part]`, part 0 = status light, 1 = TGL button. 98 brightness 0–15, 99 colour rgb (GET of part 0 takes an extra 0 byte), 100 effect 0 off/1 steady/2 breathing/3 strobe, 101 source 0 manual/1 telemetry/2 device. Ack `B3 31`.
- HID curves `1E/1F [15, axis, k]`: axis 0 X, 1 Y, 4 "Z" (+128 for the negative side); k 32 centre deadzone, 33 input bound, 34 output bound, 1–4 X1–X4, 17–21 Y1–Y5. All linear, deadzone 0 here. A 5% Z deadzone did NOT steady Rz (twist), so Z ≠ twist or it isn't applied; reverted to 0. Pos/neg deadzones share firmware param 94 (written 0x0505).
Documented but not tried: MainSet_AxisCalibrate `1F [112, axis 0|1, 0 stop|1 start]` (BA2/BA3; travel calibration), MainCtrl_YawCalib `[32, 6, 0|1]` (group 0x20! BA0/BA2; twist calibration), travel deadband X/Y `1F [151|152, 1 centre 0–25 | 2 border 75–100]`, spring-curve deadzone `1F [225, 16, …]`, base work mode `1F [93, 0 axis|1 shifter]`, POV hat mode `[51, 81, 0 hat|1 buttons]` (listed for J00/J02/J04, not J03).

## Travel shaping, read 2026-12-20 (GETs only; Trim logs them to ~/Library/Logs/Trim/base-travel.txt on every connect)
Spring force curve `1E [225, 16, axis 0|1|16|17, 0 deadzone|1 input bound|2 output bound]` = 0 / 100 / 100 on every side; travel deadband `1E [151|152, 1 centre|2 border]` = 0 / 100; HID curve bounds X/Y = 100 / 100; spring centre `1E [225, 19]` = 0. All linear: none of these makes a wall partway through travel.
Measured the same day: with Trim's hold pushing forward at 0.6 of the base's torque, the stick stopped at 72–73% of the HID range (raw ~9100) and stayed there. The user feels a wall at the same spot (the plot's third ring) that a hard push gets through. So the base itself stiffens sharply past ~¾ of the reported range, and nothing in the settings above causes it.

## Also sent by Trim, from MOZA's SDK table (added 2026-12-20 so trim-base's safety gate has a written source)
These were in Trim's code and used on this AB6/MHG with read-back before this list existed; trim-base allows exactly these, nothing wider:
- Base button rows, GET `1E [cmd, strip 1|2]` / SET `1F [cmd, strip 0 both|1|2, value]`: 103 brightness 0–15, 104 effect style 0 flowing / 1 brightness, 105 effect 0 blink / 1 breathe / 2 dynamic breathe / 3 flowing / 4 steady / 5 off (1 byte each). Used by both apps' Lights pages.
- Grip raw sensor, StickGet_AxisRawData: GET group 50 `[5, sensor 0|1|2]` on dev 0x13 → 2 bytes big-endian. Sensor 2 is the twist (~2160 L / 2225 mid / 2280 R; verified 2026-12-19).
- Grip twist calibration, StickCtrl_Axis2Calib: group 52 `[6, 1 start | 0 stop]` on dev 0x13. Run by the Mac app's twist calibration on this MHG (2026-12-19/20); the grip takes the centre from where the twist is at start. Other axes (`[4|5, …]`) are not allowed.
- Shifter settings, from giantorth/AZOM `docs/protocol/devices/ab9-shifter.md` (PitHouse USB captures on an AB9, AB9 owner reports, two AB6 diagnostic bundles). That doc says whether these do anything on an AB6 is unverified; on 2026-12-20 nothing was sent to this AB6 to find out.
  - Base work mode `1F [0x5D, v]`, 1 value byte: 0 = flight stick, 1 = shifter (the doc's own table had these swapped until its 2026-06-17 correction). Example `7E 02 1F 12 5D 00 1B` / `7E 02 1F 12 5D 01 1C`. GET `1E [0x5D]` → 1 byte. Matches the Mac app.
  - Shifter layout `1F [0xD3, 00, v]`, v 0–9, so 2 value bytes big-endian 0–9; GET `1E [0xD3]` → `D3 00 v`. AZOM's names: 0 5+R layout 1, 1 5+R layout 2, 2 R+5, 3 R+6, 4 6+R layout 1, 5 6+R layout 2, 6 7+R layout 1, 7 7+R layout 2, 8 R+8, 9 sequential (firmware ≥ 1.1.6.2 redrew layout 1). An AB6 bundle read D3 = 6. Matches the Mac app's bytes, width and range (the Mac app's picker labels don't match these names). Written with the force gate closed.
  - Gear shift mechanical resistance 0xD6: GET `1E [0xD6]` → 2 bytes big-endian (AB6 bundles read 100 and 50). Reads only: AZOM gives the write's bytes (`D6 00 v`) but no range, so trim-base refuses writes.
- NOT allowed: shift assist 0xD5 (the Mac app's "gear pull-in"; AZOM doesn't mention 0xD5 or 213), reads included; writes to 0xD6 until a source gives its range.
