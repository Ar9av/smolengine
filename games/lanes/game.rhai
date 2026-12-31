// Each press changes the lane. Vans cost speed, green pads give it.

fn car_tick(g, me) {
  let to = me.lane;
  if pressed("left") { to -= 1; }
  if pressed("right") { to += 1; }
  if to != me.lane && to >= -1 && to <= 1 { me.lane = to; sound("swap"); squash(me, 0.85); }
  me.vx = (me.lane * 2.6 - me.x) * 12;
  me.vz = toward(me.vz, -me.top, if me.vz < -me.top { 0.12 } else { 0.25 });
  g.speed = (-me.vz * 6).to_int();
  g.time -= 1.0 / 60;
  if g.time <= 0 { sound("crash"); shake(0.3); lose("out of time"); }
  if me.z < -340 { sound("flag"); flash(me); shake(0.2); win(`With ${g.time.to_int()} seconds to spare.`); }
}

fn car_touch(g, me, other) {
  if other.kind == "van" {
    me.vz = -4.0; g.hits += 1;
    sound("crash"); burst(other); flash(me); shake(0.5); remove(other);
    if g.hits == 3 { lose("three crashes"); }
  }
  if other.kind == "pad" { me.vz = -38.0; sound("boost"); burst(other); squash(me, 0.7); remove(other); }
}

fn cabin_tick(g, me) {
  let c = nearest(me, "car");
  if c != () { me.x = c.x + c.vx / 60; me.z = c.z + c.vz / 60 + 0.1; }
}

fn van_tick(g, me) { me.vz = -7.0; }
