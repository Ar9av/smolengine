fn player_start(g, me) { sound("song"); }
fn radio_start(g, me) { sound(me, "radio"); }

fn player_tick(g, me) {
  me.vx = (held("right") - held("left")) * 5;
  me.vz = (held("down") - held("up")) * 5;
  if (me.vx != 0 || me.vz != 0) && every(0.35) { sound(me, "step"); }
  // The song goes down while somebody speaks.
  if pressed("talk") { sound(me, "hello"); }
}
