// Roll along the pier, past the crates and barrels, to the lantern.

fn ball_tick(g, me) {
  let x = held("right") - held("left");
  let z = held("down") - held("up");
  me.vx = toward(me.vx, x * me.top, me.push / 60);
  me.vz = toward(me.vz, z * me.top, me.push / 60);
  if me.z < -2 { g.hint = ""; }
}

fn ball_touch(g, me, other) {
  if other.kind == "lantern" { sound("lit"); burst(other); win("You rolled the whole pier."); }
  if other.kind == "lake" { sound("splash"); shake(0.2); lose("The ball fell into the lake."); }
}
