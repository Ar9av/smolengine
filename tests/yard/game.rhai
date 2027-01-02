fn player_tick(g, me) {
  me.vx = (held("right") - held("left")) * 5;
  me.vz = (held("down") - held("up")) * 5;
  if me.vx != 0 || me.vz != 0 { me.turn = atan(me.vx, me.vz).to_degrees(); }
  if pressed("hammer") {
    let turn = me.turn.to_radians();
    let x = sin(turn);
    let z = cos(turn);
    // All that is in a box in front, and nothing behind.
    for it in overlaps(me, "box 1.4 1.6 1.4", me.x + x * 1.2, me.y, me.z + z * 1.2) {
      if it.kind == "crate" { it.vx = x * 7; it.vz = z * 7; it.vy = 4; }
    }
  }
}

fn gate_start(g, me) { join(me, nearest(me, "post"), "hinge y -60 60 soft 1.5", -8, me.y, 0); }

fn load_start(g, me) { join(me, nearest(me, "beam"), "rope 6 soft 3", 4, 8.8, 0); }

// The crane: a shorter rope lifts the load, unless a shape a little smaller than it would bump into something above.
fn load_tick(g, me) {
  if held("lift") == 1 && g.rope > 1.5 && sweep(me, 0, 0.3, 0, "box 1.3 1.3 1.3") == () { g.rope -= 0.03; }
  if held("lower") == 1 && g.rope < 9 { g.rope += 0.12; }
  limit(me, g.rope);
}

// Only a hard blow rings it. The load weighs 5.5, so it has to come down with more than 2.5 units a second.
fn bell_hit(g, me, other, speed) {
  let blow = blow(me, other, speed);
  if blow > g.heaviest { g.heaviest = (blow * 10).round() / 10; }
  if blow > 14 { g.rung += 1; flash(me); shake(0.2); }
}
