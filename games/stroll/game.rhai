// Greet three neighbors on the way home, and jump over the brook. The figure is assets/figure.glb, which figure.py makes.

fn walker_tick(g, me) {
  if me.busy > 0 { me.busy -= 1; me.vx = 0; me.vz = 0; return; }
  let x = held("right") - held("left");
  let z = held("down") - held("up");
  let speed = if held("run") == 1 { 4.5 } else { 1.7 };
  if x != 0 && z != 0 { speed *= 0.7; }
  me.vx = x * speed;
  me.vz = z * speed;
  // Model and engine agree that a figure looks toward +z.
  if x != 0 || z != 0 { me.turn = atan(x, z).to_degrees(); }
  if jump(me, "jump", 1.1) { sound("hop"); }
  if pressed("wave") && me.grounded { greet(g, me); }
}

fn greet(g, me) {
  act(me, "wave");
  sound("hello");
  me.busy = 80;
  let other = nearest(me, "neighbor");
  if distance(me, other) > 4 { return; }
  me.turn = atan(other.x - me.x, other.z - me.z).to_degrees();
  other.turn = atan(me.x - other.x, me.z - other.z).to_degrees();
  other.busy = 130;
  if !other.greeted { other.greeted = true; g.greeted += 1; }
  if g.greeted == 3 { g.hint = "Home is at the end of the path"; } else { g.hint = ""; }
}

fn neighbor_start(g, me) { gaze(me, nearest(me, "walker")); }

fn neighbor_tick(g, me) {
  if me.busy > 0 {
    me.busy -= 1;
    me.vx = 0;
    if me.busy == 100 { act(me, "wave"); sound("back"); }
    return;
  }
  if me.pace == 0 { return; }
  if me.x > me.to { me.turn = -90.0; }
  if me.x < me.from { me.turn = 90.0; }
  me.vx = if me.turn > 0 { me.pace } else { -me.pace };
}

fn brook_touch(g, me, other) {
  if other.kind != "walker" { return; }
  act(other, "fall", true);
  sound("splash");
  lose("The brook is cold at this time of day.");
}

fn door_touch(g, me, other) {
  if other.kind != "walker" { return; }
  if g.greeted < 3 { g.hint = "Somebody was not greeted yet"; return; }
  sound("home");
  win("Everybody said good evening.");
}
