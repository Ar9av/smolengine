// Hold to climb, let go to dive.

fn plane_tick(g, me) {
  me.vx = me.speed;
  // A second to get ready.
  let dive = if tick() < 60 { 0 } else { -me.climb };
  me.vy = toward(me.vy, if held("up") == 1 { me.climb } else { dive }, 0.35);
  if me.y > 8.5 && me.vy > 0 { me.vy = 0.0; }
  g.far = me.x.to_int();
  g.tank -= 1.0 / 60;
  if g.tank <= 0 { crash(me, "out of fuel"); }
  if me.y < 0.3 { crash(me, "hit the ground"); }
  if g.far >= g.goal { sound("home"); win("The mail is there in time."); }
}

fn crash(me, why) { sound("crash"); burst(me); shake(0.5); lose(why); }

fn plane_touch(g, me, other) {
  if other.kind == "balloon" { burst(other); crash(me, "hit a balloon"); }
  if other.kind == "fuel" { g.tank = 10.0; sound("fuel"); burst(other); flash(me); remove(other); }
}

// The parts are where the plane will be at the end of this tick.
fn wing_tick(g, me) { follow(me, 0.1, me.high); }
fn prop_tick(g, me) { follow(me, 0.8, 0); squash(me, if tick() % 4 < 2 { 1.0 } else { 0.3 }); }
fn follow(me, x, y) {
  let p = nearest(me, "plane");
  if p != () { me.x = p.x + p.vx / 60 + x; me.y = p.y + p.vy / 60 + y; }
}
fn eye_tick(g, me) {
  let p = nearest(me, "plane");
  if p != () { me.x = p.x; me.y = 4.0 + (p.y - 4.0) * 0.3; }
}

fn balloon_start(g, me) { me.home = me.y; }
fn balloon_tick(g, me) { me.y = me.home + sin(tick() / 40.0 + me.x) * 0.25; }
