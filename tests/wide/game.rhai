fn car_tick(g, me) {
  drive(me, held("gas") - held("back"), held("left") - held("right"));
  g.near = distance(me, nearest(me, "pine"));
  if pressed("fire") {
    for t in blast(me, 20, 0) {
      if t.kind == "pine" {
        let fallen = create("log", t.x, t.y, t.z);
        fallen.vx = (t.x - me.x) * 0.5; fallen.vz = (t.z - me.z) * 0.5;
        remove(t);
        g.felled += 1;
      }
    }
  }
}

// Straight on, so that it crosses from one square of ground to the next.
fn walker_tick(g, me) { ahead(me, 6); }
