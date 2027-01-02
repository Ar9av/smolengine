fn hero_start(g, me) { act(me, "breathe"); act(me, "aim"); }

fn hero_tick(g, me) {
  let side = held("right") - held("left");
  me.vx = side * 3;
  me.vz = (held("down") - held("up")) * 3;
  // It leans into the way it goes, as much as it goes there.
  act(me, "lean", -0.8 * side);
  if pressed("shoot") { act(me, "recoil"); }
  if pressed("hurt") { me.arm = !me.arm; limp(me, "left arm", me.arm); }
  if pressed("fall") {
    me.lies = !me.lies;
    g.down += 1;
    // It falls with half of its strength, and holds its arms before its head.
    if me.lies { limp(me, 0.5, "shield"); } else { limp(me, false); }
  }
}

// When the recoil is 0.02 seconds old.
fn hero_shot(g, me) { g.shots += 1; sound(me, "bang"); }
