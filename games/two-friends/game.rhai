// For two players. The gate is open while somebody stands on a plate, so each has to let the other through.
// Over a network, the second player's keys become left2, right2 and jump2 by themselves.

fn ember_tick(g, me) { walk(me, held("right") - held("left")); if jump(me, "jump", 1.6) { hop(me); } }
fn moss_tick(g, me) { walk(me, held("right2") - held("left2")); if jump(me, "jump2", 1.6) { hop(me); } }

fn walk(me, way) { me.vx = toward(me.vx, way * 5, 0.8); }
fn hop(me) { sound("hop"); squash(me, 1.25); }

fn near(what, x) {
  if what == () { return false; }
  abs(what.x - x) < 0.9 && what.y < 1.2
}

fn eye_tick(g, me) {
  let a = nearest(me, "ember");
  let b = nearest(me, "moss");
  me.x = toward(me.x, (a.x + b.x) / 2, 0.1);

  let open = false;
  for p in all("plate") { if near(a, p.x) || near(b, p.x) { open = true; } }
  if open != g.open { g.open = open; sound(if open { "gate" } else { "shut" }); shake(0.1); }

  g.time -= 1.0 / 60;
  if g.time <= 0 { sound("late"); lose("the night is over"); }
  if a.x > 11 && b.x > 11 { sound("home"); for h in all("home") { burst(h); flash(h); } win("Both are home before the night is over."); }
}

fn gate_start(g, me) { me.low = me.y; }
fn gate_tick(g, me) {
  // It never comes down on somebody.
  let under = near(nearest(me, "ember"), me.x) || near(nearest(me, "moss"), me.x);
  let to = if g.open || under { me.low + 3 } else { me.low };
  me.vy = (to - me.y) * 6;
}
