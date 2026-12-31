// Carry the last light to the lamp before it burns down. Sparks from the cellar are what the lamp needs to catch.

fn courier_tick(g, me) {
  me.vx = toward(me.vx, (held("right") - held("left")) * me.speed, if me.grounded { 0.9 } else { 0.5 });
  if me.vx > 0.1 { me.turn = 90.0; }
  if me.vx < -0.1 { me.turn = -90.0; }
  if jump(me, "jump", me.jump) { sound("hop"); squash(me, 1.25); }
  if me.grounded && !me.stood { sound("land"); squash(me, 0.75); }
  me.stood = me.grounded;
  if me.safe > 0 { me.safe -= 1; }
  g.wax = toward(g.wax, 0, g.burn / 60);
  if g.wax <= 0 { sound("out"); shake(0.3); lose("the light went out"); }
  if me.y < -6 { sound("out"); shake(0.3); lose("fell"); }
}

// Sits on the courier's head, and shrinks as the wax burns down.
fn flame_tick(g, me) {
  let c = nearest(me, "courier");
  if c == () { return; }
  me.x = c.x + c.vx / 60;
  me.y = c.y + 0.85 + c.vy / 60;
  if tick() % 6 == 0 { squash(me, 0.4 + g.wax * (0.7 + random() * 0.4)); }
}

fn candle_touch(g, me, other) {
  if other.kind != "courier" { return; }
  g.wax = 1.0;
  sound("wax"); burst(me); remove(me);
}

fn spark_start(g, me) { me.home = me.y; }
fn spark_tick(g, me) { me.y = me.home + sin(tick() / 20.0) * 0.15; }
fn spark_touch(g, me, other) {
  if other.kind != "courier" { return; }
  g.sparks += 1;
  sound("spark"); burst(me); remove(me);
}

fn moth_tick(g, me) {
  if me.vx == 0 { me.vx = me.speed; }
  let side = if me.vx > 0 { 1 } else { -1 };
  if ray(me, side, 0, 0) != () || ray(me, side, -1.5, 0) == () { me.vx = -side * me.speed; }
}
fn courier_touch(g, me, other) {
  if other.kind != "moth" || me.safe > 0 { return; }
  me.safe = 60;
  g.wax = toward(g.wax, 0, 0.35);
  me.vy = leap(0.8);
  sound("hurt"); flash(me); shake(0.25);
}

fn lift_start(g, me) { me.low = me.y; }
fn lift_tick(g, me) {
  let to = if me.up { me.low } else { me.low + me.rise };
  if glide(me, me.x, to, me.z, 2.5) { me.up = !me.up; }
}

fn bell_touch(g, me, other) {
  if other.kind == "courier" && other.vy <= 0.5 {
    other.vy = leap(5.2);
    sound("boing"); squash(me, 0.4); squash(other, 1.4);
  }
}

fn door_touch(g, me, other) {
  if other.kind == "courier" && g.sparks >= g.need { sound("door"); level("roof"); }
}

fn lamp_touch(g, me, other) {
  if other.kind == "courier" { sound("lamp"); flash(me); burst(me); shake(0.2); win("The old lamp burns again."); }
}
