# trim-replay recording format, version 1

JSONL: one JSON object per line. Blank lines and lines starting with `#` or `//` are ignored.

## Header (first line, optional)

```json
{"trim_replay":1,"name":"c172-pattern-2026-12-21","source":"swift","synthetic":false,"note":"KSEA pattern, gusty"}
```

- `source`: `"swift"` (the Mac app's recorder), `"rust"` (trim-core), `"synthetic"`.
- `synthetic: true` marks made-up flights. They are for unit tests only and are never sent to Trim's ports.
- `seed`: present when the outputs came from trim-feel (the RNG seed).

## Lines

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

### Inputs (sticky: absent means "same as before")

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

### Outputs (`"out"`, optional; compare what's there)

```json
"out":{"stream":[x,y],"hold":[x,y],"sim_force":[x,y]|null,"dcs":[x,y]|null,
       "parts":{"held":[x,y],"bumps":[x,y],"buffet":[x,y],"rattle":[x,y],"effects":[x,y],"hum":[x,y],
                "airframe":[x,y],"jolt":[x,y],"log_total":[x,y],"total":[x,y]}}
```

- `hold` lines: `stream` = `f` and `hold` = `hf` as `tickForce` passes them to `ffb.stream`; `dcs` = what
  `dcsForce.force` returned.
- `flight` lines: `sim_force` = `model.simForce` (null when nil) and `parts`. The Swift log's names map as
  `"hold/AP"` → `held`, `"total"` → `log_total` (before hum, airframe and jolt); `total` is the whole `simForce`.

### Comparison

- Deterministic, within 1e-6: `hold`, `dcs`, `sim_force` being null or not, `parts.held`, `parts.buffet`,
  `parts.hum`, `parts.jolt`.
- With noise in them, RMS per window: `stream`, `sim_force`, `parts.bumps`, `effects`, `airframe`, `rattle`,
  `log_total`, `total`. `Tolerance::default()` is the plan's 1 s / 5%, which only a same-RNG replay can meet;
  Swift against Rust (two different random sources) needs `Tolerance::independent_noise()` (5 s / 20%), see
  golden.rs for the measurements behind it.

```
cargo run -p trim-replay -- check path/to/recording.jsonl [--seed N] [--window S] [--rms FRACTION]
cargo run -p trim-replay -- synth recordings/synthetic     # regenerate the synthetic goldens
```
