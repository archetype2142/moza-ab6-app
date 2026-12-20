# trim-replay formats

## 1. The Mac app's flight recordings (the recording format)

Written by the Mac app's recorder (`Sources/Model+Record.swift`, its header comment is the spec) to
`~/Library/Logs/Trim/recordings/*.jsonl`. This is the format of the recordings in core-plan §2; trim-core will write
the same. One JSON object per line, `t` in seconds since Apple's reference date:

| `k` | fields |
|---|---|
| `cfg` | `feel` (FeelSettings), `simFeel` (SimFeel), `aircraft`: at the start and whenever a setting changes |
| `sim` | `obj`: the packet as SimLink received it (status packets `{"sim":{"st":…}}` too: skipped) |
| `ffb` | `o`: a DCS force line as it arrived |
| `tick` | one per `tickForce` (~120 Hz): `dt`, `pos`, `raw`, `trim`, `trimmed`, `on`, `halted`, `live`, `sim` (FlightSim's latest force, null when none), `dcs`, `out` (after clamp and envelope), `hold`, `env` |

Read with `swift::read_swift`, check with `swift::check_swift` (see swift.rs for exactly what is compared):
- the mixer exactly (1e-6): each tick's `out`, `hold`, `env` from the recorded dt, stick, trim, flags and the
  recorded `sim` and `dcs` forces; the trim hold from 2.1 s after the start or a trim change (its glide isn't
  recorded), the rest after 0.5 s.
- DCS's synthesis from the `ffb` lines against the recorded `dcs`, within 1e-3.
- FlightSim's force against the recorded `sim`, statistically: present or not, its mean per 1 s within
  0.02 + 0.8 × that second's noise, and the RMS of the rest per 5 s within 20%. FlightSim runs on its own timer and
  Swift's `randn()` is unseeded, so nothing finer is possible.
- Assumed, as the recorder doesn't write them: the base connected, "Feel the sim" and "Autopilot moves the
  stick" on.

```
cargo run -p trim-replay -- check ~/Library/Logs/Trim/recordings/<file>.jsonl     # detects the format
```

## 2. trim-replay's test format, version 1

For the SYNTHETIC goldens in `recordings/synthetic` (outputs from trim-feel itself, with every part of the
force), and for replaying the Mac app's two timers separately.

JSONL: one JSON object per line. Blank lines and lines starting with `#` or `//` are ignored.

#### Header (first line, optional)

```json
{"trim_replay":1,"name":"c172-pattern-2026-12-21","source":"swift","synthetic":false,"note":"KSEA pattern, gusty"}
```

- `source`: `"swift"` (the Mac app's recorder), `"rust"` (trim-core), `"synthetic"`.
- `synthetic: true` marks made-up flights. They are for unit tests only and are never sent to Trim's ports.
- `seed`: present when the outputs came from trim-feel (the RNG seed).

### Lines

Every line has `"k"` and `"t"` (seconds, the recorder's own clock; the Mac app uses
`Date.timeIntervalSinceReferenceDate`, which is the clock the force's sines see).

| `k` | runs | Mac app equivalent |
|---|---|---|
| `tick` | `Feel::tick` (flight then mixer) | — (trim-core, synthetic) |
| `flight` | `Feel::flight_step` | FlightSim's 100 Hz `tick()` |
| `hold` | `Feel::hold_step` | the 120 Hz input loop's `tickForce(now:)` |
| `ffb` | `Feel::apply_ffb` | a line arriving on 47617 (`DCSForce.apply`) |

The Mac app runs two timers, so a Swift recording should write `flight` and `hold` lines in the order they ran.
The order matters: `forces()` reads the mixer's stick speed from the last `hold`, and `tickForce` reads the last
`simForce`.

#### Inputs (sticky: absent means "same as before")

| key | type | Swift source |
|---|---|---|
| `dt` | number | `flight`/`tick` only: FlightSim's `now - lastTick` (before its clamp). Default: t − the previous line of the same kind |
| `stick` | `[x, y]` | `state.normalized(0/1)` after travel shaping (+right, +back) |
| `stick_raw` | `[x, y]` | `rawXY` (before travel shaping) |
| `sim` | object or `null` | `SimLink.latest`: the packet's `"sim"` object as received, plus `"src":"dcs"` for DCS. Write it on the line where a new packet arrived. |
| `fresh` | bool | `SimLink.fresh` |
| `settings` | object | `model.feel` (`FeelSettings`, Swift's JSON keys) |
| `profile` | object | `model.simFeel` (`SimFeel`, Swift's JSON keys) |
| `trim` | `[x, y]` | `feel.centerX/Y` |
| `force_on`, `halted`, `connected` | bool | `forceOn`, `forceHalted`, `connected` |
| `feel_sim`, `ap_moves_stick` | bool | `feelSim`, `apMovesStick` |
| `demo` | object or `null` | a demo's state after `fly()`: `{"run","speed","load","aoa","stall","turb","gust":[x,y],"jolt":[x,y],"afterburner","guns_firing","ghost","ghost_target":[x,y]\|null}` |
| `line` | object | `ffb` only: the `{"t":"ffb",…}` line as received |

The replay starts from: force on, connected, not halted, Feel the sim on, AP moves the stick on, no sim, default
settings and profile. Put anything else on the first line.

#### Outputs (`"out"`, optional; compare what's there)

```json
"out":{"stream":[x,y],"hold":[x,y],"sim_force":[x,y]|null,"dcs":[x,y]|null,
       "parts":{"held":[x,y],"bumps":[x,y],"buffet":[x,y],"rattle":[x,y],"effects":[x,y],"hum":[x,y],
                "airframe":[x,y],"jolt":[x,y],"log_total":[x,y],"total":[x,y]}}
```

- `hold` lines: `stream` = `f` and `hold` = `hf` as `tickForce` passes them to `ffb.stream`; `dcs` = what
  `dcsForce.force` returned.
- `flight` lines: `sim_force` = `model.simForce` (null when nil) and `parts`. The Swift log's names map as
  `"hold/AP"` → `held`, `"total"` → `log_total` (before hum, airframe and jolt); `total` is the whole `simForce`.

#### Comparison

- Deterministic, within 1e-6: `hold`, `dcs`, `sim_force` being null or not, `parts.held`, `parts.buffet`,
  `parts.hum`, `parts.jolt`.
- With noise in them, RMS per window: `stream`, `sim_force`, `parts.bumps`, `effects`, `airframe`, `rattle`,
  `log_total`, `total`. `Tolerance::default()` is the plan's 1 s / 5%, which only a same-RNG replay can meet;
  Swift against Rust (two different random sources) needs `Tolerance::independent_noise()` (the geometric mean of the
  1 s RMS ratios over 5 s, within 30%), see golden.rs for the measurements behind it.

```
cargo run -p trim-replay -- check path/to/recording.jsonl [--seed N] [--window S] [--rms FRACTION]
cargo run -p trim-replay -- synth recordings/synthetic     # regenerate the synthetic goldens
```
