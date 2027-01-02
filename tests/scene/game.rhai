fn hero_start(g, me) { timeline("intro"); }

fn fire_start(g, me) { timeline(me, "flicker"); }

fn hero_tick(g, me) {
  me.vx = (held("right") - held("left")) * 4;
  me.vz = (held("down") - held("up")) * 4;
}

// The intro calls this at its end, and so does who skips it.
fn gate_ready(g, me) { g.met += 1; me.color = "#a06a3c"; }

fn plate_touch(g, me, other) {
  if other.kind == "hero" && !me.down { me.down = true; for gate in all("gate") { timeline(gate, "open"); } }
}
