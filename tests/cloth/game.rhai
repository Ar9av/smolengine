fn player_tick(g, me) {
  me.vx = 4 * (held("right") - held("left"));
  me.vz = 4 * (held("down") - held("up"));
  if tick() == 200 { blast(nearest(me, "ball"), 5, 9); }
}

fn player_touch(g, me, other) {
  if other.kind == "curtain" { g.touched += 1; }
}

fn banner_start(g, me) { join(me, nearest(me, "lift"), "weld"); }

fn lift_tick(g, me) {
  me.vx = if tick() < 150 { 2 } else { 0 };
  if tick() == 300 { cut(nearest(me, "banner")); }
}
