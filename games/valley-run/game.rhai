fn truck_start(g, me) { me.soot = create("soot", me.x, me.y, me.z); }

fn truck_tick(g, me) {
  drive(me, held("gas") - held("back"), held("left") - held("right"));
  let speed = sqrt(me.vx * me.vx + me.vz * me.vz);
  // Dust from the back wheels, more of it when it is fast.
  let back = me.turn * PI() / 180.0;
  me.soot.x = me.x - sin(back) * 2; me.soot.z = me.z - cos(back) * 2; me.soot.y = me.y - 0.6;
  me.soot.vx = me.vx * 0.8; me.soot.vz = me.vz * 0.8;
  me.soot.size = if speed > 3 { min(speed / 14.0, 1.0) } else { 0.0 };
  if depth(me) > 0.5 { lose("The truck sank"); }
  me.safe = toward(me.safe, 0, 1.0 / 60);
  // The gate holds until something heavy and fast comes.
  let gate = nearest(me, "gate");
  if gate != () && distance(me, gate) < 5 && speed > 8 && g.lit == 3 {
    for p in shatter(gate, "plank") { p.vz = me.vz * 0.8; p.vy = 3.0 + random() * 4; p.vx = random() * 6 - 3; }
    sound("crash"); shake(0.5);
  }
}

fn ring_touch(g, me, other) {
  if other.kind != "truck" { return; }
  let fire = nearest(me, "beacon");
  create("flame", fire.x, fire.y + 2, fire.z);
  g.lit += 1;
  g.hint = if g.lit < 3 { "Hounds bite a slow truck, and run from a fast one" } else { "Break through the gate of the old fort, fast" };
  sound("light"); burst(me); remove(me);
}

fn goal_touch(g, me, other) {
  if other.kind == "truck" && g.lit == 3 { sound("bell"); win("All beacons burn"); }
}

// Hounds sleep until they see the truck, then find their way to it. They give up when it is far, or when it hits them at speed.
fn hound_tick(g, me) {
  let truck = nearest(me, "truck");
  let far = distance(me, truck);
  if me.prey == () {
    if me.calm > 0 { me.calm -= 1; }
    else if far < 38 && sees(me, truck) { me.prey = truck; sound("howl"); }
    me.vx = 0; me.vz = 0;
    return;
  }
  route(me, truck, 11);
  if far > 70 { me.prey = (); }
}

fn hound_touch(g, me, other) {
  if other.kind != "truck" || me.calm > 0 || other.safe > 0 { return; }
  if sqrt(other.vx * other.vx + other.vz * other.vz) > 9 { me.calm = 600; me.prey = (); return; }
  g.hearts -= 1;
  other.safe = 2.0;
  me.calm = 180; me.prey = ();
  sound("bite"); shake(0.2); flash(other);
  if g.hearts == 0 { lose("The hounds got you"); }
}

fn post_start(g, me) {
  let sail = create("sail", me.x, me.y + 2.6, me.z + 1.3);
  join(sail, me, "hinge z");
  motor(sail, 40);
}

fn cabin_start(g, me) {
  let a = me.turn * PI() / 180.0;
  create("chimney", me.x + cos(a) * 1.8 + sin(a), me.y + 4.3, me.z - sin(a) * 1.8 + cos(a));
}
