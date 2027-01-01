// A car follows a road through a valley, over a river, past two copies of one village. tests/games.rs compares how it ends.
fn car_tick(g, me) {
  let way = [[-90, 10], [0, 0], [90, 25], [170, 10]];
  g.wet = max(g.wet, depth(me));
  let log = all("log")[0];
  g.afloat = log.y - height(log.x, log.z);
  if g.next == way.len() { drive(me, 0, 0); return; }
  let x = way[g.next][0] - me.x;
  let z = way[g.next][1] - me.z;
  let side = atan(x, z).to_degrees() - me.turn;
  while side > 180 { side -= 360; }
  while side < -180 { side += 360; }
  let speed = sqrt(me.vx * me.vx + me.vz * me.vz);
  drive(me, if speed > 10 { 0 } else { 0.5 }, max(-1.0, min(1.0, side / 30.0)));
  if x * x + z * z < 64 { g.next += 1; }
  // On the road the wheels hold it at one height.
  if tick() > 100 { g.highest = max(g.highest, me.y - height(me.x, me.z)); }
}
