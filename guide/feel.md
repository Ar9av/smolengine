# How a game feels

You cannot feel it, so measure it: `smolengine play <folder> win --feel` adds lines like

```
feel: jump is seen or heard 1 tick after it is pressed
feel: lives changed in silence, 2 of 2 times (tick 257, 534): no sound or effect
feel: score changed: burst of coin, sound "ping"
```

The first compares the play with the same one without that press. Everything a player must notice needs a sound or an effect. Three at once is a lot: keep the strongest for what matters most.

| Write | See |
|---|---|
| `burst(me)` | sparks in the color of the thing, also when it is removed right after |
| `flash(me)` | white for a moment: hit, hurt |
| `squash(me, 0.6)` | that high for a moment, then swings back: landing. `1.3` stretches: jumping |
| `act(me, "wave")` | a movement of its model, see "Figures that move" in the guide on looks |
| `shake(0.3)` | the camera shakes that far, in units: for the worst or the best moment |

Effects are only for the eye. Rules cannot read them and they change nothing else. With `"stood": true` in the player's fields:

```
fn player_tick(g, me) {
  if jump(me, "jump", 1.6) { sound("hop"); squash(me, 1.3); }
  if me.grounded && !me.stood { sound("land"); squash(me, 0.7); }
  me.stood = me.grounded;
}
```

Sounds are text, or a file in the game's folder: `"sounds": { "hop": "sine 300>600 .1", "hit": "noise .1 + square 200>80 .15", "bell": "assets/bell.wav" }`. Short ones, 0.05 to 0.3 seconds, feel best. Pitch that rises sounds good, pitch that falls sounds bad.

## Finding numbers and reasons

`smolengine play <folder> win --vary "player.jump=1.2,1.6" --vary "gravity=15,20"` plays every combination at once and compares how each ends. It takes fields and settings of a kind (`player.speed`, `coin.glow`), `game` fields, `look.fog`, `gravity` and `seed`, and changes no file. Try several seeds when the rules use `random()`.

`--why score` says which rule changed something, when, and with what: `tick 15: coin_touch with player at (-0.67, 0.81, 0): from 0 to 1`. It takes any question: `--why player.vy`, `--why "count(\"bat\")"`. `movement` means speed, gravity and walls.
