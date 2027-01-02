fn hero_tick(g, me) {
  me.vx = (held("right") - held("left")) * 4;
  me.vz = (held("down") - held("up")) * 4;
  if pressed("fire") { noise(me, 40); }
}

fn guard_hunt(g, me) { if me.state_for == 0 { flash(me); } }
fn guard_chase(g, me) { route(me, me.knows_x, me.knows_y, me.knows_z, 4); }
fn guard_grab(g, me) {
  me.vx = 0; me.vz = 0;
  if me.state_for == 0 { g.caught += 1; }
}
fn guard_leave_post(g, me) {
  route(me, 3, 0, -12, 3);
  if abs(me.x - 3) + abs(me.z + 12) < 1 { done(me); }
}
fn guard_back(g, me) {
  route(me, -4, 3, -18, 3);
  if abs(me.x + 4) + abs(me.z + 18) < 1.2 { done(me); }
}
fn guard_watch(g, me) { me.vx = 0; me.vz = 0; me.turn += 2; }

fn farmer_tick(g, me) {
  route(me, me.side * 9, 0, -2.5, 2.5);
  if (me.x - me.side * 9) * me.side > -1 { me.side = -me.side; g.crossed += 1; }
}

fn door_knock(g, me, other) { if !playing(me, "open") { timeline(me, "open"); after(me, 4, "shut"); } }
fn door_shut(g, me) { timeline(me, "open", -1); }
